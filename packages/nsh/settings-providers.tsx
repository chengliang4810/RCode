import { createProviderDiscovery } from './settings-provider-discovery';
import { modelOrder, moveVisibleIDs, orderedByID, pickerSettings, providerPreferencesValid } from './provider-order';
import { createProjectsSessionDrag, sessionDragHandlers, type ProjectsSessionDragProjection, type ProjectsSessionGeometry } from './projects-order-touch';
import type { ScrollRef, ViewRef, JSX } from 'nsh';
import { Clipboard, Picker, cleanup, effect, platform, Scroll, Text, untracked, View, windowSize } from 'nsh';
import { colorScheme, token } from './appearance-colors';
import { AlertDialog, Button, Input, Popover } from 'nsh/base';
import { NativeActionMenuButton } from './native-action-menu';
import { NativeSwitch } from './native-switch';
import { createProviderIconPicker } from './settings-provider-icons';
import { Icon } from './Icon';
import { nativeDensity } from './appearance';
import { NativeModelLogo } from './chat-identity';
import { saveProviderFile } from './settings-provider-file';
import { editProviderConfig, exportProviderJSON, importProviderJSON, providerJSONLimit } from './settings-provider-config';
import { NativeProviderLogo } from './provider-logo';
import { NativeSheet as Sheet } from './native-sheet';
import { effectiveLocale, t } from './i18n';
import { record, text, type Row } from './model';
import type { SettingsCallbacks, SettingsRoute } from './settings';
import { confirmSettingsAction, createStore, createTimeout, SettingsActionButton, SettingsConfirmButton, SettingsEditorSheetHeader, SettingsFeedback, SettingsGroup, SettingsHeaderIconButton, SettingsInputRow, SettingsPageActions, SettingsRow, SettingsFormField, SettingsSelect, SettingsTextInput, SettingsToggleRow, settingsCanvasStyle, settingsPageContent, settingsPageLifetime, settingsPalette, settingsSearchSurfaceStyle, settingsType, useSettingsInvalidation, type SettingsOperation } from './settings-controls';
import { readSettingsCollection, settingsObject, settingsProviderModelsPatch, settingsRows } from './settings-protocol';
import { customProviderProtocols, resolveCustomProviderURL } from './shared/contracts/custom-provider-protocol';
import { createProviderRemoval, providerRemovalBlock, ProviderRemovalError, type ProviderRemovalSnapshot } from './settings-provider-removal';
import {
  DESKTOP_BUTTON_ACTIVE_STYLE,
  desktopButtonHoverStyle,
  desktopButtonStyle,
  desktopGlassActiveFill,
  desktopGlassDividerColor,
  desktopGlassHoverFill,
  desktopGlassInsetFill,
  desktopIconButtonHoverStyle,
  desktopIconButtonStyle,
  desktopPalette,
} from './desktop-theme';

import { editModel, modelConfig, suggestModel, type ModelDraft } from './settings-model-draft';

type ProviderSourceEntry = {
  auth?: { exists?: boolean; type?: string };
  user?: { exists?: boolean; path?: string | null };
  project?: { exists?: boolean; path?: string | null };
  custom?: { exists?: boolean; path?: string | null };
  files?: Array<{ scope?: string; path?: string }>;
  origin?: string;
};
const MAX_VISIBLE_MODELS = 100;

const newModel = (): ModelDraft => ({ id: '', name: '', context: '', output: '', tools: true, vision: false });
const tokenFormatCache = new Map<string, Intl.NumberFormat>();
const formatTokens = (v: unknown, localized: boolean): string => {
  if (typeof v !== 'number' || !Number.isFinite(v)) return '';
  if (v === 0) return '0';
  let loc = 'en-US';
  if (localized) {
    try { loc = effectiveLocale() || 'en-US'; } catch { loc = 'en-US'; }
  }
  let fmt = tokenFormatCache.get(loc);
  if (!fmt) {
    fmt = new Intl.NumberFormat(loc, { notation: 'compact', compactDisplay: 'short', maximumFractionDigits: 1, minimumFractionDigits: 0 });
    tokenFormatCache.set(loc, fmt);
  }
  const formatted = fmt.format(v);
  return formatted.endsWith('.0') ? formatted.slice(0, -2) : formatted;
};
const modelCaps = (v: unknown) => record(record(v).capabilities);
const modelInput = (v: unknown) => { const i = modelCaps(v).input; return Array.isArray(i) ? i.filter((x): x is string => typeof x === 'string') : Object.keys(record(i)).filter(k => record(i)[k] === true); };
const modelTools = (v: unknown) => { const c = modelCaps(v); return c.toolcall === true || (c.toolcall === undefined && c.tools === true); };

function parseSourcesMap(raw: unknown): Record<string, ProviderSourceEntry> {
  const obj = record(raw);
  const out: Record<string, ProviderSourceEntry> = {};
  for (const [key, val] of Object.entries(obj)) {
    const entry = record(val);
    if (entry.origin !== undefined || Array.isArray(entry.files) || entry.auth !== undefined || entry.user !== undefined || entry.project !== undefined) {
      out[key] = entry as ProviderSourceEntry;
    }
  }
  return out;
}

export function SettingsProviders(props: SettingsCallbacks & SettingsRoute & { directory?: string; active?: boolean; selectedEntity?: string; onSetupConnected?: () => void }) {
  const isDesktop = () => { try { return platform?.desktop === true; } catch { return false; } };
  const isCreating = () => isDesktop() && (!!props.create || !!props.onSetupConnected);
  const isDetailMode = () => !!props.entity;
  const isListMode = () => !props.entity && !isCreating();
  const state = settingsPageLifetime();
  const [s, setS] = createStore({
    originalURL: '', originalProtocol: '', modelRevision: '', modelConflict: false, configEditing: false, dirty: false, savingFields: false, logo: '', revision: '', hasKey: false, clearKey: false, editReceipt: '',
    compactForm: !isDesktop(), revealKey: false, showURL: false,
    preferences: {} as Row, dragging: false, dragY: 0, drag: null as ProjectsSessionDragProjection | null,
    providers: [] as Row[], providerName: '', baseURL: '', apiKey: '', protocol: customProviderProtocols[0].package,
    models: [] as ModelDraft[], editing: false, edit: null as ModelDraft | null, editingID: null as string | null,
    savedProvider: '', modelSaved: false, hiddenModels: [] as Row[], filter: '', providerSearch: '', removedModel: '',
    pendingModel: null as { draft: ModelDraft; id: string } | null, pendingVisibility: null as { modelIDs: string[]; added: boolean } | null,
    removalSnapshot: null as ProviderRemovalSnapshot | null, removalMetadataFailed: false, removalStarted: false,
    sources: {} as Record<string, ProviderSourceEntry>, sourcesLoaded: false, sourcesFailed: false,
    searchFocused: false,
  });
  const inForm = () => isCreating() || s.configEditing();
  const keepKey = () => s.configEditing() && s.hasKey() && !s.clearKey() && !s.apiKey().trim();
  let originals = new Map<string, ModelDraft>();
  const logoID = (row: Row | undefined, id: string) => text(row?.logo) || (id?.startsWith('custom-') && text(row?.name)) || id;
  const newProviderID = () => `custom-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
  const creationID = newProviderID();
  const providerAction = (next: () => void) => props.onProviderAction ? props.onProviderAction(next) : next();
  const openProvider = (route: SettingsRoute) => providerAction(() => props.onOpen(route));
  const addEmptyProvider = () => providerAction(() => {
    void run(async op => {
      const names = new Set(s.providers().map(row => text(row.name)));
      const base = t('settings.providers.custom.newProvider');
      let name = base;
      for (let n = 2; names.has(name); n++) name = base + ' ' + n;
      const providerId = newProviderID();
      const config = { name, package: customProviderProtocols[0].package, settings: { baseURL: '' }, models: {} };
      const result = await op.transaction('/api/config/providers/custom', 'POST', { providerId, config });
      if (!op.current()) return;
      if (result.providerId !== providerId) throw new Error(t('settings.providers.custom.refreshFailed'));
      setS('providerSearch', '');
      props.onOpen({ page: 'providers', entity: providerId });
      publishCatalog();
    });
  });
  let creationAttempted = false;
  const initOp = state.operation();
  const removal = createProviderRemoval(initOp?.request ?? (async () => { throw new Error('Runtime changed'); }), { providerID: isDetailMode() ? (props.entity || '') : '', current: initOp?.current ?? (() => false) });
  let afterSave: (() => void) | undefined;
  state.observeOperation(op => {
    discovery.close();
    removal.replaceLane(op);
    afterSave = undefined;
    if (isDetailMode()) {
      originals.clear();
      setS({ configEditing: false, savingFields: false, dirty: false, apiKey: '', revealKey: false, editReceipt: '', revision: '', editing: false, edit: null, providers: [], models: [] });
    }
    if (op) void load(op);
  });
  const publishCatalog = useSettingsInvalidation({ key: ['settings-providers', state.identityKey], enabled: () => isListMode(), active: () => props.active === true, refreshOnActivate: true, busy: state.busy, current: state.current, onRefresh: () => { void load(); } });
  const currentProvider = () => isDetailMode() ? s.providers().find(i => i.id === props.entity) : undefined;
  const detailLocked = () => state.busy() || s.dirty() || s.removalStarted();
  const creationLocked = () => createLocked() || !!s.savedProvider();
  const createLocked = () => !!s.editReceipt() || state.busy() || s.removalStarted() || creationAttempted, modelLocked = () => state.busy() || s.modelConflict() || !!s.pendingModel();
  let editVersion = 0, submittedVersion = 0;
  let saveRequested = false;
  const textLocked = () => creationLocked() && !s.savingFields();
  const changeField = (work: () => void, immediate = false) => {
    if (!state.current() || (immediate ? creationLocked() : textLocked())) return;
    work();
    if (!s.configEditing()) return;
    editVersion++;
    setS('dirty', true);
    if (immediate) autoSave();
  };
  function autoSave() {
    if (!s.dirty() || needsKeyChoice()) return;
    if (s.savingFields()) {
      saveRequested = true;
      return;
    }
    if (state.busy()) return;
    void run(async op => {
      setS('savingFields', true);
      try {
        do {
          saveRequested = false;
          await writeProvider(op);
        } while (op.current() && s.dirty() && saveRequested && !needsKeyChoice());
      } finally {
        if (op.current()) setS('savingFields', false);
      }
    });
  }
  const run = (work: (op: SettingsOperation) => Promise<void>, op: SettingsOperation | null = state.operation()) => op?.current() ? state.perform(work, op) : Promise.resolve();
  cleanup(() => setS('apiKey', ''));
  effect(() => {
    if (props.active === false) setS('revealKey', false);
  });

  function leaveProvider(next: () => void) {
    if (!state.current() || s.editing() || s.removalStarted() || s.pendingModel() || s.pendingVisibility()) return;
    if (!s.dirty() && !state.busy()) return next();
    if (needsKeyChoice()) return;
    afterSave = next;
    autoSave();
  }
  if (isCreating() && props.onCollectionNavigation) {
    effect(() => {
      const blocked = s.editing() || state.busy() || creationAttempted && !s.savedProvider();
      untracked(() => props.onCollectionNavigation?.({ blocked, back: props.onBack }));
    });
  }
  if (isDetailMode() && props.onCollectionNavigation) {
    effect(() => {
      const busy = state.busy();
      const blocked = s.dirty() || s.editing() || busy || s.removalStarted() || !!s.pendingModel() || !!s.pendingVisibility();
      untracked(() => {
        props.onCollectionNavigation?.({
          blocked, back: () => leaveProvider(props.onBack),
          leaveProvider,
        });
        if (!busy && afterSave) {
          const next = afterSave;
          afterSave = undefined;
          if (state.current() && !blocked && !state.error()) next();
        }
      });
    });
  }

  async function loadSourcesQuiet(op: SettingsOperation) {
    try {
      const raw = await op.request('/api/config/providers/sources');
      if (!op.current()) return;
      setS({ sources: parseSourcesMap(raw), sourcesLoaded: true, sourcesFailed: false });
    } catch {
      if (op.current()) setS({ sourcesLoaded: true, sourcesFailed: true });
    }
  }

  async function loadRemoval(op: SettingsOperation | null = state.operation()) {
    if (!op?.current() || !isDetailMode()) return;
    try {
      const snapshot = await removal.inspect();
      if (!op.current()) return;
      const nextSources = snapshot.source && props.entity
        ? { ...s.sources(), [props.entity]: snapshot.source as ProviderSourceEntry }
        : s.sources();
      setS({
        removalSnapshot: snapshot,
        removalMetadataFailed: false,
        sources: nextSources,
        sourcesLoaded: true,
        sourcesFailed: false,
      });
    }
    catch {
      if (op.current()) setS({ removalMetadataFailed: true, sourcesLoaded: true, sourcesFailed: true });
    }
  }
  const load = (operation: SettingsOperation | null = state.operation(), discard = false) => isDetailMode() && removal.started() ? run(loadRemoval, operation) : run(async op => {
    if (isCreating() && !creationAttempted) { state.ready.set(true); return; }
    const rows = await readSettingsCollection(op.request, 'providers');
    const prefs = settingsObject(await op.request('/api/config/settings'));
    if (!providerPreferencesValid(prefs)) throw new Error(t('settings.providers.custom.refreshFailed'));
    if (!op.current()) return;
    setS('preferences', pickerSettings(prefs));
    adoptVisibility(prefs); setS('hiddenModels', prefs.hiddenModels === undefined ? [] : settingsRows(prefs.hiddenModels));
    adoptCreation(rows); adoptModel(rows); setS('providers', rows); state.ready.set(true);
    if (isDetailMode() && !rows.some(i => i.id === props.entity)) throw new Error(t('common.unavailable'));
    if (isListMode()) void loadSourcesQuiet(op);
    if (isDetailMode() && isDesktop()) {
      await loadRemoval(op);
      if (op.current() && (discard || !s.dirty())) await readConfig(op);
    }
    if (discard && op.current()) publishCatalog();
  }, operation);
  void load();

  const removalHint = () => s.removalMetadataFailed() ? t('settings.providers.page.toast.providerSourcesLoadFailed')
    : !s.removalSnapshot() ? '' : s.removalSnapshot()?.environment ? t('settings.providers.delete.environmentHint')
    : !s.removalStarted() && providerRemovalBlock(s.removalSnapshot()!) ? t('settings.providers.delete.runtimeHint') : '';

  const deleteProvider = (operation: SettingsOperation | null = state.operation()) => run(async op => {
    try {
      if (!removal.started()) {
        const consent = await removal.inspect();
        if (!op.current()) return;
        setS({ removalSnapshot: consent, removalMetadataFailed: false });
        const block = providerRemovalBlock(consent);
        if (block) throw new ProviderRemovalError(block);
        if (!(await confirmSettingsAction({ title: t('mobile.instances.delete'), description: t('settings.providers.delete.description'), confirmLabel: t('settings.common.actions.delete'), confirmId: 'remove', current: op.current })) || !op.current()) return;
        await removal.remove(consent);
      } else await removal.remove();
      if (op.current()) { publishCatalog(); props.onBack(); }
    } catch (error) {
      if (!op.current()) return;
      setS('removalStarted', removal.started());
      const reason = error instanceof ProviderRemovalError ? error.reason : null;
      if (reason === 'environment' && s.removalSnapshot()) setS('removalSnapshot', { ...s.removalSnapshot()!, environment: true });
      if (reason === 'metadata') setS('removalMetadataFailed', true);
      throw new Error(t(reason === 'environment' ? 'settings.providers.delete.environmentHint' : reason === 'unavailable' ? 'settings.providers.delete.unavailable' : 'settings.providers.delete.failed'));
    }
  }, operation);

  const isAdded = (id: string) => !s.hiddenModels().some(i => i.providerID === props.entity && i.modelID === id);
  const providerModels = (prefs = s.preferences()) => {
    const models = Object.entries(record(currentProvider()?.models));
    const order = modelOrder(prefs, props.entity!);
    if (Array.isArray(order) && order.length) return orderedByID(models, order, pair => pair[0]);
    const hidden = new Set(s.hiddenModels().filter(ref => ref.providerID === props.entity).map(ref => ref.modelID));
    return models.sort(([a], [b]) => Number(hidden.has(a)) - Number(hidden.has(b)));
  };
  const orderedProviders = (prefs = s.preferences()) => orderedByID(s.providers(), prefs.providerOrder, row => text(row.id));
  const addedCount = () => providerModels().filter(([id]) => isAdded(id)).length;
  const visibleModels = () => {
    const q = s.filter().trim().toLocaleLowerCase();
    return providerModels().filter(([id, v]) => !q || `${id} ${text(record(v).name)}`.toLocaleLowerCase().includes(q));
  };
  const visibleProviders = () => {
    const q = s.providerSearch().trim().toLowerCase();
    return orderedProviders().filter(p => (!q || `${text(p.name)} ${text(p.id)}`.toLowerCase().includes(q)));
  };
  const userProviders = () => visibleProviders().filter(p => !s.sources()[text(p.id)]?.project?.exists);
  const projectProviders = () => visibleProviders().filter(p => s.sources()[text(p.id)]?.project?.exists === true);
  const pickerEnabled = (id = props.entity!) => !(s.preferences().hiddenProviders as string[] | undefined)?.includes(id);
  function updatePicker(patch: (fresh: Row) => Row | undefined) {
    if (detailLocked()) return;
    void run(async op => {
      const fresh = settingsObject(await op.request('/api/config/settings'));
      if (!op.current()) return;
      if (!providerPreferencesValid(fresh)) throw new Error(t('settings.providers.custom.refreshFailed'));
      const changes = patch(fresh);
      if (!changes) {
        setS('preferences', pickerSettings(fresh));
        return;
      }
      const saved = await op.transaction('/api/config/settings', 'PUT', changes);
      if (!op.current()) return;
      if (!providerPreferencesValid(saved) || Object.keys(changes).some(key => {
        const value = (row: Row) => key === 'providerModelOrder' ? modelOrder(row, props.entity!) : row[key];
        return JSON.stringify(value(saved)) !== JSON.stringify(value(changes));
      })) {
        throw new Error(t('settings.providers.custom.refreshFailed'));
      }
      setS('preferences', pickerSettings({ ...fresh, ...saved }));
      if (isDetailMode()) publishCatalog();
    });
  }
  function togglePicker(enabled: boolean) {
    updatePicker(fresh => {
      const ids = new Set((fresh.hiddenProviders ?? []) as string[]);
      if (enabled) ids.delete(props.entity!);
      else ids.add(props.entity!);
      return { hiddenProviders: [...ids] };
    });
  }

  let listView: ScrollRef | null = null, offset = 0, maxOffset = 0;
  const geometry: ProjectsSessionGeometry = new Map();
  const dragIDs = () => isListMode()
    ? [...userProviders(), ...projectProviders()].map(row => text(row.id))
    : visibleModels().slice(0, MAX_VISIBLE_MODELS).map(([id]) => id);
  const drag = createProjectsSessionDrag({
    ids: dragIDs, geometry,
    insertBetween: (from, to) => !isListMode() || !!s.sources()[from]?.project?.exists === !!s.sources()[to]?.project?.exists,
    current: () => state.current() && props.active !== false && !detailLocked() && !s.editing(),
    generation: () => state.operation()?.generation ?? -1,
    scroll: {
      async viewport() {
        const m = await listView?.measure();
        return m ? { top: m.pagePosition.y, height: m.bounds.size.height } : null;
      },
      offset: () => offset, max: () => maxOffset,
      scrollTo: y => listView?.scrollTo({ y, animated: false }),
      claim() {
        setS('dragging', true);
        return () => setS('dragging', false);
      },
    },
    changed(value) {
      const previous = untracked(s.drag);
      if (previous?.over !== value?.over || previous?.edge !== value?.edge) setS('drag', value);
      setS('dragY', value?.translationY ?? 0);
    },
    commit(from, to, visible) {
      updatePicker(fresh => {
        if (isListMode()) {
          const project = (id: string) => !!s.sources()[id]?.project?.exists;
          if (project(from) !== project(to)) return;
          const group = visible.filter(id => project(id) === project(from));
          const order = moveVisibleIDs(orderedProviders(fresh).map(row => text(row.id)), group, from, to);
          return order ? { providerOrder: order } : undefined;
        }
        const order = moveVisibleIDs(providerModels(fresh).map(([id]) => id), visible, from, to);
        return order ? { providerModelOrder: { ...record(fresh.providerModelOrder), [props.entity!]: order } } : undefined;
      });
    },
  });
  cleanup(() => { drag.dispose(); geometry.clear(); });
  const sortable = (id: string, label: () => string, row: JSX.Element) => {
    let node: ViewRef | null = null;
    const lifted = () => s.drag()?.id === id;
    const edge = () => s.drag()?.over === id ? s.drag()?.edge : undefined;
    return <View testID={`settings-provider-drag-${id}`} class="min-w-0"
      {...sessionDragHandlers(drag, id)}
      ref={v => {
        if (v) { node = v; geometry.set(id, v); }
        else if (node && geometry.get(id) === node) { geometry.delete(id); node = null; }
      }}
      style={{ zIndex: lifted() ? 2 : edge() ? 1 : 0, cursor: lifted() ? 'grabbing' : 'grab' }}>
      <View style={{ opacity: lifted() ? 0.4 : 1 }}>{row}</View>
      <If when={!!edge()}>
        <View class="absolute left-0 right-0" style={{ pointerEvents: 'none', height: 2, backgroundColor: token('ring'),
          ...(edge() === 'top' ? { top: 0 } : { bottom: 0 }) }} />
      </If>
      <If when={lifted()}>
        <View class="absolute inset-0 justify-center items-start px-2" style={{ pointerEvents: 'none', transform: [{ translateY: s.dragY() }] }}>
          <Text style={{ ...settingsType('label'), numberOfLines: 1, textOverflow: 'ellipsis', maxWidth: '100%',
            backgroundColor: token('secondary'), color: mp().label, paddingHorizontal: 10, paddingVertical: 5, borderRadius: 7 }}>{label()}</Text>
        </View>
      </If>
    </View>;
  };
  const modelLimitsText = (val: unknown, localized: boolean) => {
    const limit = record(record(val).limit);
    const ctx = formatTokens(limit.context, localized);
    const out = formatTokens(limit.output, localized);
    return [
      ctx && `${ctx} ${t('settings.providers.page.models.tokenBadge.context')}`,
      out && `${out} ${t('settings.providers.page.models.tokenBadge.output')}`,
    ].filter(Boolean).join(' · ');
  };

  function adoptCreation(rows: Row[]) {
    if (!creationAttempted || s.savedProvider()) return;
    if (!rows.some(r => r.id === creationID)) throw new Error(t('settings.providers.custom.refreshFailed'));
    setS({ savedProvider: creationID, apiKey: '', revealKey: false }); publishCatalog(); state.notice.set(t('settings.agents.page.toast.savedNextRequest'));
  }
  function adoptModel(rows: Row[]) {
    const pending = s.pendingModel(); if (!pending) return;
    const row = record(record(rows.find(i => i.id === props.entity)?.models)[pending.id]), limit = record(row.limit), d = pending.draft;
    if (!(row.name === (d.name.trim() || pending.id) && modelTools(row) === d.tools && modelInput(row).includes('image') === d.vision && (limit.context ?? null) === (d.context ? Number(d.context) : null) && (limit.output ?? null) === (d.output ? Number(d.output) : null))) throw new Error(t('settings.providers.custom.refreshFailed'));
    setS({ pendingModel: null, editing: false, edit: null, modelSaved: false }); publishCatalog();
  }
  function adoptVisibility(val: Row) {
    const pending = s.pendingVisibility(); if (!pending) return;
    const hidden = val.hiddenModels === undefined ? [] : settingsRows(val.hiddenModels);
    if (!pending.modelIDs.every(id => !hidden.some(i => i.providerID === props.entity && i.modelID === id) === pending.added)) throw new Error(t('settings.providers.custom.refreshFailed'));
    setS({ hiddenModels: hidden, removedModel: pending.added || pending.modelIDs.length !== 1 ? '' : pending.modelIDs[0] || '', pendingVisibility: null });
  }

  const setAdded = (modelIDs: string[], added: boolean, operation: SettingsOperation | null = state.operation()) => removal.started() ? Promise.resolve() : run(async op => {
    const fresh = await op.request('/api/config/settings');
    if (!op.current()) return;
    if (s.pendingVisibility()) { adoptVisibility(settingsObject(fresh)); return; }
    const patch = settingsProviderModelsPatch(fresh, props.entity || '', modelIDs, added);
    setS('pendingVisibility', { modelIDs: [...modelIDs], added });
    const result = await op.transaction('/api/config/settings', 'PUT', patch);
    if (!op.current()) return;
    if (!Array.isArray(result.hiddenModels)) throw new Error(t('settings.providers.custom.refreshFailed'));
    adoptVisibility(result);
  }, operation);

  const endpoint = () => resolveCustomProviderURL(s.baseURL(), s.protocol());
  const needsKeyChoice = () => !(isDesktop() && state.operation()?.scope?.hostID === 'local') && keepKey() && (s.originalURL() !== endpoint()?.baseURL || s.originalProtocol() !== s.protocol());
  const modelActions = () => <View class="flex-row flex-wrap items-center justify-end gap-2">
    <SettingsActionButton compact primary icon="refresh" testID="settings-provider-sync" label={t('settings.providers.custom.fetchModels')} disabled={creationLocked() || needsKeyChoice() || !endpoint()?.modelsURL || (s.dirty() && !!state.error())} onPress={() => { if (!creationLocked()) void discovery.open(); }} />
    <SettingsActionButton compact icon="add" testID="settings-provider-add-model" label={t('settings.providers.custom.addModel')} accessibilityLabel={t('settings.providers.custom.addModel')} disabled={createLocked() || s.dirty()} onPress={() => { if (state.current() && !createLocked() && !s.dirty()) setS({ editingID: null, editing: true, edit: newModel(), revealKey: false }); }} />
  </View>;
  const lookupTimer = createTimeout();
  let lookupVersion = 0;
  const editValue = <K extends keyof ModelDraft>(key: K, next: ModelDraft[K]) => {
    const draft = s.edit();
    if (!state.current() || state.busy() || s.pendingModel() || !draft) return;
    const model = editModel(draft, key, next);
    setS('edit', model);
    if (key !== 'id' || !inForm()) return;
    const version = ++lookupVersion;
    const op = state.operation(), baseURL = endpoint()?.baseURL ?? '', catalogModelId = model.id;
    lookupTimer.clear();
    if (!op || !catalogModelId || /[\s#]/.test(catalogModelId)) return;
    lookupTimer.schedule(async () => {
      if (!op.current() || s.edit()?.id !== catalogModelId) return;
      try {
        const response = settingsObject(await op.request('/api/config/providers/custom/models', 'POST', { catalogModelId, baseURL }));
        const row = record(response.model), current = s.edit();
        if (op.current() && version === lookupVersion && current?.id === catalogModelId && row.id === catalogModelId && (endpoint()?.baseURL ?? '') === baseURL) {
          setS('edit', suggestModel(current, row));
        }
      } catch {
        // Saving resolves omitted fields against the host catalog independently.
      }
    }, 250);
  };
  const saveModel = (operation: SettingsOperation | null = state.operation()) => removal.started() ? Promise.resolve() : run(async op => {
    if (s.modelConflict()) throw new Error(t('settings.providers.custom.changed'));
    if (s.pendingModel()) { const refreshed = await readSettingsCollection(op.request, 'providers'); if (op.current()) { adoptModel(refreshed); setS('providers', refreshed); } return; }
    const model = s.edit(); if (!model) return;
    const badNum = (v: string) => !!v && (!Number.isSafeInteger(Number(v)) || Number(v) < 1);
    if (!model.id.trim() || /\s/.test(model.id) || model.name.length > 1024 || badNum(model.context) || badNum(model.output) || (model.context && model.output && Number(model.output) > Number(model.context))) throw new Error(t('settings.providers.custom.invalidModel'));
    if (s.models().some(i => i.id === model.id && i.id !== s.editingID())) throw new Error(t('settings.providers.custom.invalidModels'));
    if (!inForm()) {
      const targetId = s.editingID() || model.id, orig = record(record(currentProvider()?.models)[targetId]);
      setS({ pendingModel: { draft: { ...model }, id: targetId }, modelSaved: true });
      let receipt: Row;
      try { receipt = await op.transaction('/api/config/providers/model', 'PUT', { providerId: props.entity, revision: s.modelRevision(), modelId: s.editingID(), name: model.name, tools: model.tools, vision: model.vision, inputModalities: modelInput(orig), context: model.context ? Number(model.context) : null, output: model.output ? Number(model.output) : null }); }
      catch (error) {
        const rej = record(error);
        if (op.current() && rej.status === 409) {
          setS({ pendingModel: null, modelSaved: false, modelConflict: true });
          throw new Error(t('settings.providers.custom.changed'));
        }
        // This route maps its pre-write INVALID_MODEL to this exact HTTP response.
        if (op.current() && rej.status === 400 && (rej.code === 'INVALID_MODEL' || rej.message === 'HTTP 400: Unable to save provider model')) { setS({ pendingModel: null, modelSaved: false }); throw new Error(t('settings.providers.custom.invalidModel')); }
        throw error;
      }
      if (!op.current()) return;
      if (receipt.providerId !== props.entity || receipt.modelId !== targetId) throw new Error(t('settings.providers.custom.refreshFailed'));
      setS('modelSaved', true); state.notice.set(t('settings.agents.page.toast.savedNextRequest'));
      const refreshed = await readSettingsCollection(op.request, 'providers');
      if (op.current()) { adoptModel(refreshed); setS('providers', refreshed); }
    } else {
      setS({ models: s.editingID() ? s.models().map(i => i.id === s.editingID() ? model : i) : [...s.models(), model], editing: false, edit: null, editingID: null });
      if (s.configEditing()) {
        setS('dirty', true);
        await writeProvider(op);
      }
    }
  }, operation);

  async function readConfig(op: SettingsOperation) {
    const id = props.entity!;
    const result = settingsObject(await op.request('/api/config/providers/custom/read', 'POST', { providerId: id }));
    if (!op.current()) return;
    const draft = editProviderConfig(result, id);
    originals = new Map(draft.models.map(model => [model.id, model]));
    setS({ ...draft, originalURL: resolveCustomProviderURL(draft.baseURL, draft.protocol)?.baseURL ?? draft.baseURL, originalProtocol: draft.protocol, configEditing: true, dirty: false, editReceipt: '', revealKey: false, clearKey: false, showURL: false });
  }
  const verifyEdit = async (op: SettingsOperation) => {
    const rows = await readSettingsCollection(op.request, 'providers');
    if (!op.current()) return;
    const updated = rows.find(row => row.id === props.entity);
    if (!updated || updated.revision !== s.editReceipt()) throw new Error(t('settings.providers.custom.changed'));
    setS('providers', rows);
    originals = new Map(s.models().map(model => [model.id, model]));
    setS({ revision: s.editReceipt(), editReceipt: '', dirty: editVersion !== submittedVersion });
    publishCatalog();
    state.notice.set(t('settings.agents.page.toast.savedNextRequest'));
    await loadRemoval(op);
  };
  const importConfig = (file: boolean) => run(async op => {
    try {
      let source: string;
      if (file) {
        const [picked] = await Picker.pickFiles({ maxSize: providerJSONLimit, filters: [{ name: 'JSON', extensions: ['json'] }] });
        if (!picked || !op.current()) return;
        if (!picked.file || picked.size > providerJSONLimit) throw new Error();
        source = new TextDecoder().decode(await picked.file.arrayBuffer());
      } else source = await Clipboard.readText();
      if (!op.current()) return;
      const draft = importProviderJSON(source);
      if ((s.providerName() || s.baseURL() || s.apiKey() || s.models().length) &&
        !await confirmSettingsAction({ title: t('settings.providers.custom.replaceDraft'), confirmLabel: t('settings.common.actions.import'), current: op.current })) return;
      if (op.current()) setS({ ...draft, revealKey: false, showURL: false });
    } catch { throw new Error(t('settings.providers.custom.importFailed')); }
  });
  const exportConfig = () => run(async op => {
    const id = props.entity!, revision = currentProvider()?.revision;
    const { action } = await AlertDialog.show({
      title: t('settings.providers.custom.exportProvider'),
      description: t('settings.providers.custom.keyWarning'),
      actions: [
        { id: 'file', label: t('settings.providers.custom.exportFile') },
        { id: 'copy', label: t('settings.providers.custom.copyJSON') },
        { id: 'cancel', label: t('settings.common.actions.cancel'), role: 'cancel' },
      ],
    });
    if (!op.current() || (action !== 'file' && action !== 'copy')) return;
    const file = action === 'file';
    try {
      const result = settingsObject(await op.request('/api/config/providers/custom/export', 'POST', { providerId: id, revision, includeKey: true }));
      if (!op.current()) return;
      const content = exportProviderJSON(result, id);
      if (file) {
        if (await saveProviderFile(content) === 'cancelled') return;
      } else await Clipboard.writeText(content);
      if (op.current()) state.notice.set(t(file ? 'filesView.editor.saved' : 'settings.remoteInstances.clientAuth.actions.copied'));
    } catch { throw new Error(t('settings.providers.custom.exportFailed')); }
  });
  const nameInput = () => <SettingsTextInput form testID="settings-provider-name" placeholder={t('settings.providers.custom.nameHint')} accessibilityLabel={t('settings.providers.custom.name')} value={s.providerName()} autoCapitalize="none" autoCorrect={false} disabled={textLocked()} onBlur={autoSave} onChange={next => changeField(() => setS('providerName', next))} />;
  const icons = createProviderIconPicker({
    value: s.logo, name: s.providerName, disabled: creationLocked,
    select: id => changeField(() => setS('logo', id), true),
  });
  const providerHeader = () => <View class="flex-row items-center min-w-0" style={{ gap: s.compactForm() ? 5 : 10 }}>
    <If when={s.configEditing()} else={<NativeProviderLogo providerID={logoID(currentProvider(), props.entity!)} size={22} />}>
      {icons.trigger()}
    </If>
    <View class="flex-1 min-w-0">
      <If when={s.configEditing()} else={<Text style={{ ...settingsType('label'), color: p().foreground }}>{text(currentProvider()?.name) || props.entity}</Text>}>
        {nameInput()}
      </If>
    </View>
    <If when={s.configEditing()}>
      <NativeSwitch testID="settings-provider-enabled" accessibilityLabel={t('settings.providers.custom.showInPicker')} tooltip={t('settings.providers.custom.showInPicker')}
        checked={pickerEnabled()} disabled={detailLocked()} onChange={e => togglePicker(e.checked)}
        trackClass="w-11 rounded-full p-0.5 disabled:opacity-40" trackStyle={{ backgroundColor: pickerEnabled() ? token('ring') : token('secondary') }}
        thumbClass="size-5 rounded-full bg-background checked:translate-x-5" />
    </If>
    <NativeActionMenuButton testID="settings-provider-more" title={text(currentProvider()?.name) || props.entity!}
      accessibilityLabel={t('mobile.projects.menu.label')} style={desktopIconButtonStyle('ghost', 'md')}
      hoverStyle={desktopIconButtonHoverStyle('ghost')} disabled={state.busy() || s.dirty()}
      items={[
        { id: 'delete', label: t(s.removalStarted() ? 'settings.voice.volcengine.retry' : 'settings.providers.custom.deleteProvider'), role: 'destructive', disabled: !s.removalSnapshot() || !!removalHint() },
        { id: 'export', label: t('settings.providers.custom.exportProvider'), disabled: detailLocked() },
      ]}
      onSelect={id => {
        if (id === 'delete') void deleteProvider();
        if (id === 'export') void exportConfig();
      }}>
      <Icon name="more" size={16} color={p().foreground} />
    </NativeActionMenuButton>
  </View>;

  async function writeProvider(op: SettingsOperation) {
    if (s.editReceipt()) return verifyEdit(op);
    if (s.savedProvider()) { props.onBack(); return; }
    if (creationAttempted) { const refreshed = await readSettingsCollection(op.request, 'providers'); if (op.current()) { adoptCreation(refreshed); setS('providers', refreshed); } return; }
    if (needsKeyChoice()) throw new Error(t('settings.providers.custom.keyChanged'));
    const resolved = endpoint(), list = s.models();
    if ((!resolved && (s.baseURL().trim() || props.onSetupConnected)) || !s.providerName().trim()) throw new Error(t('settings.providers.custom.saveFailed'));
    if (props.onSetupConnected && !list.length) throw new Error(t('settings.providers.custom.modelsEmpty'));
    if (new Set(list.map(m => m.id.trim())).size !== list.length) throw new Error(t('settings.providers.custom.invalidModels'));
    const config = { logo: s.logo(), name: s.providerName().trim(), package: s.protocol(), settings: { baseURL: resolved?.baseURL ?? '' }, models: Object.fromEntries(list.map(m => [m.id.trim(), originals.get(m.id) === m ? { preserve: true } : modelConfig(m, originals.has(m.id))])) };
    if (s.configEditing()) {
      submittedVersion = editVersion;
      const key = s.apiKey(), hasKey = keepKey() || !!key.trim();
      let receipt: Row;
      try {
        receipt = await op.transaction('/api/config/providers/custom', 'PUT', {
          providerId: props.entity, revision: s.revision(), config, ...(keepKey() ? {} : { apiKey: s.apiKey().trim() }),
        });
      } catch (error) {
        if (record(error).status === 409) throw new Error(t('settings.providers.custom.changed'));
        throw error;
      }
      if (!op.current()) return;
      if (receipt.providerId !== props.entity || !text(receipt.revision)) throw new Error(t('settings.providers.custom.refreshFailed'));
      setS({ editReceipt: text(receipt.revision), hasKey, originalURL: config.settings.baseURL, originalProtocol: config.package, clearKey: false, revealKey: false });
      if (s.apiKey() === key) setS('apiKey', '');
      return verifyEdit(op);
    }
    creationAttempted = true;
    let result: Row;
    try { result = await op.transaction('/api/config/providers/custom', 'POST', { providerId: creationID, config, ...(s.apiKey().trim() ? { apiKey: s.apiKey().trim() } : {}) }); }
    catch (error) { if (op.current() && (error instanceof Error && error.message === 'scope_required' || (error && typeof error === 'object' && 'status' in error && error.status === 400))) creationAttempted = false; throw error; }
    if (!op.current()) return;
    if (result.providerId !== creationID) throw new Error(t('settings.providers.custom.refreshFailed'));
    setS({ savedProvider: creationID, apiKey: '', revealKey: false }); publishCatalog();
    if (props.onSetupConnected) { props.onSetupConnected(); return; }
    if (!s.savedProvider()) throw new Error(t('settings.providers.custom.refreshFailed'));
    state.notice.set(t('settings.agents.page.toast.savedNextRequest'));
  }

  const discovery = createProviderDiscovery({
    models: s.models,
    async request() {
      const op = state.operation(), resolved = endpoint();
      if (!op?.current() || !resolved?.modelsURL || needsKeyChoice()) throw new Error(t('settings.providers.custom.discoveryFailed'));
      const response = settingsObject(await op.request('/api/config/providers/custom/models', 'POST', {
        package: s.protocol(), baseURL: resolved.baseURL,
        ...(keepKey() ? { providerId: props.entity, revision: s.revision() } : { apiKey: s.apiKey() }),
      }));
      if (!op.current() || response.failed === true || response.partial === true || response.complete === false) throw new Error(t('settings.providers.custom.discoveryFailed'));
      return settingsRows(response.models);
    },
    apply(models) {
      if (!state.current() || creationLocked()) return;
      setS('models', models);
      if (s.configEditing()) {
        setS('dirty', true);
        autoSave();
      }
    },
  });

  effect(() => {
    if (props.active === false && discovery.visible()) discovery.close();
  });

  const closeModel = () => {
    if (state.busy()) return;
    const refresh = s.modelConflict();
    setS({ editing: false, edit: null, modelConflict: false });
    if (refresh) void load();
  };
  const openModel = ([id, item]: [string, unknown]) => {
    if (!state.current() || detailLocked() || s.pendingModel()) return;
    const draft = s.models().find(model => model.id === id);
    if (s.configEditing() && draft) {
      setS({ editingID: id, editing: true, edit: { ...draft }, revealKey: false });
      return;
    }
    const row = record(item), limit = record(row.limit);
    setS({ modelRevision: text(currentProvider()?.revision), editingID: id, editing: true, edit: { id, name: text(row.name), context: limit.context ? String(limit.context) : '', output: limit.output ? String(limit.output) : '', tools: modelTools(row), vision: modelInput(row).includes('image') } });
  };

  const p = () => desktopPalette();
  const mp = () => settingsPalette();
  const isDark = () => { try { return typeof colorScheme === 'function' ? colorScheme() === 'dark' : false; } catch { return false; } };

  const renderMobileProviderRow = (prov: () => Row, index: () => number) => {
    const id = () => text(prov().id);
    const name = () => text(prov().name) || id();
    const count = () => Object.keys(record(prov().models)).length;
    const subtitle = () => customProviderProtocols.find(i => i.package === prov().package)?.label || id();
    return (
      <SettingsRow layout="flush" separated={index() > 0} dividerInset={nativeDensity().settings.navigationDividerInset}>
        <Button
          testID={`settings-provider-item-${id()}`}
          class="w-full active:bg-accent"
          style={{ opacity: pickerEnabled(id()) ? 1 : 0.55 }}
          accessibilityLabel={name()}
          onPress={() => { if (!drag.consumeClick(id())) openProvider({ page: 'providers', entity: id() }); }}
        >
          <View class="flex-row items-center min-w-0" style={{ ...nativeDensity().settings.row, ...nativeDensity().settings.rowColumns }}>
            <NativeProviderLogo providerID={logoID(prov(), id())} size={28} />
            <View class="flex-1 min-w-0" style={{ gap: nativeDensity().settings.rowCopy.gap }}>
              <Text style={{ ...settingsType('label'), color: mp().label, numberOfLines: 1, textOverflow: 'ellipsis' }}>
                {name()}
              </Text>
              <Text style={{ ...settingsType('helper'), color: mp().secondaryLabel, numberOfLines: 1, textOverflow: 'ellipsis' }}>
                {subtitle()}
              </Text>
            </View>
            <Text class="shrink-0" style={{ ...settingsType('helper'), color: mp().value, fontVariant: ['tabular-nums'] }}>
              {String(count())}
            </Text>
            <Icon name="arrow-right-s" size={16} color={mp().chevron} />
          </View>
        </Button>
      </SettingsRow>
    );
  };

  const renderMobileModelRow = (pair: () => [string, unknown], index: () => number) => {
    const id = () => pair()[0];
    const value = () => pair()[1];
    const added = () => isAdded(id());
    const displayName = () => text(record(value()).name) || id();
    const limits = () => modelLimitsText(value(), false);
    const caps = () => modelCaps(value());
    const hasTools = () => modelTools(value());
    const hasReasoning = () => caps().reasoning === true;
    const hasImage = () => modelInput(value()).includes('image');
    const hasAnyCap = () => hasTools() || hasReasoning() || hasImage();
    return (
      <SettingsRow separated={index() >= 0} layout="flush" dividerInset={nativeDensity().settings.navigationDividerInset}>
        <View class="flex-row items-center min-w-0" style={{ ...nativeDensity().settings.row, ...nativeDensity().settings.rowColumns }}>
          <NativeModelLogo modelID={id()} providerID={props.entity} size={24} />
          <View testID={`settings-provider-model-${id()}`} class="flex-1 min-w-0 items-start" style={{ gap: 3, opacity: added() ? 1 : 0.65 }}>
            <Text style={{ ...settingsType('label'), fontWeight: '500', color: mp().label, numberOfLines: 1, textOverflow: 'ellipsis' }}>
              {displayName()}
            </Text>
            <If when={displayName() !== id()}>
              <Text style={{ fontSize: 11.5, lineHeight: 15, fontFamily: 'monospace', color: mp().secondaryLabel, numberOfLines: 1, textOverflow: 'ellipsis' }}>
                {id()}
              </Text>
            </If>
            <If when={!!limits() || hasAnyCap()}>
              <View class="flex-row flex-wrap items-center" style={{ gap: 6 }}>
                <If when={!!limits()}>
                  <Text style={{ ...settingsType('helper'), color: mp().secondaryLabel, numberOfLines: 1 }}>
                    {limits()}
                  </Text>
                </If>
                <If when={hasAnyCap()}>
                  <View class="flex-row items-center shrink-0" style={{ gap: 4 }}>
                    <If when={hasTools()}>
                      <View
                        accessible
                        accessibilityLabel={t('settings.providers.page.models.capability.toolCalling')}
                        style={{ paddingHorizontal: 6, paddingVertical: 3, borderRadius: 999, backgroundColor: mp().inset, alignItems: 'center', justifyContent: 'center' }}
                      >
                        <Icon name="tools" size={12} color={mp().secondaryLabel} />
                      </View>
                    </If>
                    <If when={hasReasoning()}>
                      <View
                        accessible
                        accessibilityLabel={t('settings.providers.page.models.capability.reasoning')}
                        style={{ paddingHorizontal: 6, paddingVertical: 3, borderRadius: 999, backgroundColor: mp().inset, alignItems: 'center', justifyContent: 'center' }}
                      >
                        <Icon name="brain-ai-3" size={12} color={mp().secondaryLabel} />
                      </View>
                    </If>
                    <If when={hasImage()}>
                      <View
                        accessible
                        accessibilityLabel={t('settings.providers.page.models.capability.imageInput')}
                        style={{ paddingHorizontal: 6, paddingVertical: 3, borderRadius: 999, backgroundColor: mp().inset, alignItems: 'center', justifyContent: 'center' }}
                      >
                        <Icon name="file-image" size={12} color={mp().secondaryLabel} />
                      </View>
                    </If>
                  </View>
                </If>
              </View>
            </If>
          </View>
        </View>
      </SettingsRow>
    );
  };

  const renderDesktopSidebarRow = (prov: () => Row) => {
    const id = () => text(prov().id);
    const name = () => text(prov().name) || id();
    const count = () => Object.keys(record(prov().models)).length;
    const selected = () => props.selectedEntity === id();
    const subtitle = () => customProviderProtocols.find(i => i.package === prov().package)?.label || id();
    return (
      <Button
        testID={`settings-provider-item-${id()}`}
        onPress={() => { if (!drag.consumeClick(id())) openProvider({ page: 'providers', entity: id() }); }}
        style={{
          flexDirection: 'row',
          alignItems: 'center',
          gap: 10,
          paddingHorizontal: 8,
          paddingVertical: 7,
          minHeight: 42,
          borderRadius: 10,
          opacity: pickerEnabled(id()) ? 1 : 0.55,
          backgroundColor: selected() ? desktopGlassActiveFill() : 'transparent',
        }}
        hoverStyle={{ backgroundColor: selected() ? desktopGlassActiveFill() : desktopGlassHoverFill() }}
        activeStyle={DESKTOP_BUTTON_ACTIVE_STYLE}
      >
        <NativeProviderLogo providerID={logoID(prov(), id())} size={20} />
        <View class="flex-1 min-w-0" style={{ gap: 1 }}>
          <Text style={{ fontSize: 13, fontWeight: selected() ? '500' : '400', lineHeight: 18, color: p().foreground, numberOfLines: 1, textOverflow: 'ellipsis' }}>
            {name()}
          </Text>
          <Text style={{ fontSize: 11, lineHeight: 15, color: p().mutedForeground, numberOfLines: 1, textOverflow: 'ellipsis' }}>
            {subtitle()}
          </Text>
        </View>
        <Text style={{ fontSize: 11, lineHeight: 16, color: p().mutedForeground, opacity: 0.65, fontVariant: ['tabular-nums'], flexShrink: 0 }}>
          {String(count())}
        </Text>
      </Button>
    );
  };

  const renderDesktopModelRow = (pair: () => [string, unknown], index: () => number) => {
    const id = () => pair()[0];
    const value = () => pair()[1];
    const added = () => isAdded(id());
    const limits = () => modelLimitsText(value(), true);
    const caps = () => modelCaps(value());
    const hasTools = () => modelTools(value());
    const hasReasoning = () => caps().reasoning === true;
    const hasImage = () => modelInput(value()).includes('image');
    const pillBg = () => p().dark ? 'rgba(255, 255, 255, 0.06)' : 'rgba(15, 23, 42, 0.05)';
    return (
      <SettingsRow layout="flush" separated={index() > 0} dividerInset={0}>
        <View
          class="flex-row items-center min-w-0"
          style={{ minHeight: 42, paddingHorizontal: 14, paddingVertical: 7, gap: 10 }}
          hoverStyle={{ backgroundColor: desktopGlassHoverFill() }}
        >
          <NativeModelLogo modelID={id()} providerID={props.entity} size={20} />
          <Button
            testID={`settings-provider-edit-${id()}`}
            class="flex-1 min-w-0 flex-row items-baseline"
            style={{ gap: 8, justifyContent: 'flex-start', opacity: added() ? 1 : 0.65 }}
            disabled={modelLocked() || s.dirty() || s.removalStarted()}
            onPress={() => { if (!drag.consumeClick(id())) openModel(pair()); }}
          >
            <Text style={{ fontSize: 13.5, fontWeight: '500', lineHeight: 19, color: p().foreground, numberOfLines: 1, textOverflow: 'ellipsis', flexShrink: 1 }}>
              {text(record(value()).name) || id()}
            </Text>
            <If when={!!limits()}>
              <Text style={{ fontSize: 11, lineHeight: 16, color: p().mutedForeground, numberOfLines: 1, flexShrink: 0 }}>
                {limits()}
              </Text>
            </If>
          </Button>
          <View class="flex-row items-center shrink-0" style={{ gap: 5 }}>
            <If when={hasTools()}>
              <View
                accessible
                accessibilityLabel={t('settings.providers.page.models.capability.toolCalling')}
                style={{ paddingHorizontal: 7, paddingVertical: 4, borderRadius: 999, backgroundColor: pillBg(), alignItems: 'center', justifyContent: 'center' }}
              >
                <Icon name="tools" size={13} color={p().mutedForeground} />
              </View>
            </If>
            <If when={hasReasoning()}>
              <View
                accessible
                accessibilityLabel={t('settings.providers.page.models.capability.reasoning')}
                style={{ paddingHorizontal: 7, paddingVertical: 4, borderRadius: 999, backgroundColor: pillBg(), alignItems: 'center', justifyContent: 'center' }}
              >
                <Icon name="brain-ai-3" size={13} color={p().mutedForeground} />
              </View>
            </If>
            <If when={hasImage()}>
              <View
                accessible
                accessibilityLabel={t('settings.providers.page.models.capability.imageInput')}
                style={{ paddingHorizontal: 7, paddingVertical: 4, borderRadius: 999, backgroundColor: pillBg(), alignItems: 'center', justifyContent: 'center' }}
              >
                <Icon name="file-image" size={13} color={p().mutedForeground} />
              </View>
            </If>
          </View>
          <Button
            accessibilityLabel={t('settings.providers.custom.editModel')}
            disabled={modelLocked() || s.dirty() || s.removalStarted()}
            onPress={() => { if (!drag.consumeClick(id())) openModel(pair()); }}
            style={{ ...desktopIconButtonStyle('ghost', 'sm'), opacity: modelLocked() || s.dirty() || s.removalStarted() ? 0.35 : 1 }}
            hoverStyle={desktopIconButtonHoverStyle('ghost')}
            activeStyle={DESKTOP_BUTTON_ACTIVE_STYLE}
          >
            <Icon name="edit" size={15} color={p().mutedForeground} />
          </Button>
          <Button
            testID={`settings-provider-toggle-${id()}`}
            accessibilityLabel={t(added() ? 'settings.providers.custom.removeModel' : 'settings.providers.custom.addModel')}
            disabled={detailLocked()}
            onPress={() => { if (!drag.consumeClick(id())) void setAdded([id()], !added()); }}
            style={{ ...desktopIconButtonStyle('ghost', 'sm'), opacity: detailLocked() ? 0.35 : 1 }}
            hoverStyle={desktopIconButtonHoverStyle('ghost')}
            activeStyle={DESKTOP_BUTTON_ACTIVE_STYLE}
          >
            <Icon name={added() ? 'subtract' : 'add'} size={15} color={p().mutedForeground} />
          </Button>
        </View>
      </SettingsRow>
    );
  };

  return <Scroll class="flex-1" contentStyle={settingsPageContent()} keyboardShouldPersistTaps="always"
    ref={v => { listView = v; }} scrollable={!s.dragging()}
    onScrollDragStart={() => { if (!untracked(s.dragging)) drag.cancel(); }}
    onScroll={e => { offset = Math.max(0, e.offset.y); maxOffset = Math.max(0, e.contentSize.height - e.size.height); }}>
    <If when={isListMode() && isDesktop()}>
      <SettingsPageActions register={props.registerHeader}>
        <View class="flex-row items-center gap-2">
          <SettingsHeaderIconButton
            testID="settings-provider-import-entry"
            placement={props.registerHeader ? 'navigation' : 'sheet'}
            accessibilityLabel={t('settings.providers.custom.importFile')}
            onPress={() => openProvider({ page: 'providers', create: true })}
          >
            <Icon name="upload" size={15} color={p().foreground} />
          </SettingsHeaderIconButton>
          <SettingsHeaderIconButton
            testID="settings-provider-add"
            placement={props.registerHeader ? 'navigation' : 'sheet'}
            accessibilityLabel={t('settings.providers.sidebar.actions.connectProviderAria')}
            disabled={state.busy() || !state.ready()} onPress={addEmptyProvider}
          >
            <Icon name="add" size={15} color={p().foreground} />
          </SettingsHeaderIconButton>
        </View>
      </SettingsPageActions>
    </If>
    <If when={isCreating() && !s.editing()}>
      <SettingsPageActions register={props.registerHeader}><SettingsConfirmButton inNavigationBar={!!props.registerHeader} testID="settings-provider-save" label={t(s.savedProvider() ? 'gitView.common.done' : 'sidebarFilesTree.menu.save')} disabled={state.busy() || needsKeyChoice()} onPress={() => { void run(writeProvider); }} /></SettingsPageActions>
    </If>
      <If when={isDesktop() && !!state.error() && (!state.ready() || !!props.onSetupConnected)} else={<SettingsFeedback state={state} />}>
        <View role="alert" style={{ gap: 6, alignItems: 'flex-start' }}>
          <Text style={{ fontSize: 12, color: p().error }}>{state.error()}</Text>
          <If when={!state.ready()}><SettingsActionButton compact label={t('settings.providers.retry')} disabled={state.busy()} onPress={() => { void load(); }} /></If>
        </View>
      </If>

    {/* List view (left master column on desktop, main list on mobile) */}
    <If when={isListMode() && !isDesktop()}>
      <If when={s.providers().length > 0}>
        <View class="flex-row items-center" style={settingsSearchSurfaceStyle(s.searchFocused())}>
          <Icon name="search" size={16} color={mp().value} />
          <Input
            testID="settings-provider-search"
            class="flex-1 min-w-0 bg-transparent text-foreground android:placeholder:text-foreground/70"
            style={{ ...settingsType('label'), height: 44, paddingHorizontal: 0, paddingVertical: 0, borderWidth: 0, color: mp().label, placeholderColor: platform.os === 'android' ? undefined : mp().value }}
            value={s.providerSearch()}
            placeholder={t('settings.providers.page.connect.searchProvidersPlaceholder')}
            accessibilityLabel={t('settings.providers.page.connect.searchProvidersPlaceholder')}
            autoCapitalize="none"
            autoCorrect={false}
            returnKeyType="search"
            onFocus={() => setS('searchFocused', true)}
            onBlur={() => setS('searchFocused', false)}
            onChange={e => setS('providerSearch', e.value)}
          />
          <If when={s.providerSearch().length > 0}>
            <Button
              testID="settings-provider-search-clear"
              class="items-center justify-center rounded-full"
              style={{ width: 22, height: 22, backgroundColor: isDark() ? 'rgba(118, 118, 128, 0.28)' : 'rgba(120, 120, 128, 0.14)' }}
              hitSlop={8}
              accessibilityLabel={t('settings.view.search.clear')}
              onPress={() => setS('providerSearch', '')}
            >
              <Icon name="close" size={12} color={mp().secondaryLabel} />
            </Button>
          </If>
        </View>
      </If>
      <If when={state.ready()}>
        <If when={userProviders().length > 0}>
          <SettingsGroup>
            <Each of={userProviders()} key={item => text(item.id)}>{(item, i) => sortable(text(item().id), () => text(item().name) || text(item().id), renderMobileProviderRow(item, i))}</Each>
          </SettingsGroup>
        </If>
        <If when={projectProviders().length > 0}>
          <SettingsGroup label={t('settings.providers.sidebar.section.projectProviders')}>
            <Each of={projectProviders()} key={item => text(item.id)}>{(item, i) => sortable(text(item().id), () => text(item().name) || text(item().id), renderMobileProviderRow(item, i))}</Each>
          </SettingsGroup>
        </If>
        <If when={!visibleProviders().length}>
          <SettingsGroup label={t(s.providers().length ? 'settings.page.providers.title' : 'settings.providers.sidebar.empty.title')}>
            <SettingsRow description={t(s.providers().length ? 'settings.providers.page.connect.noProvidersFound' : 'settings.providers.custom.manageOnDesktop')} />
          </SettingsGroup>
        </If>
      </If>
    </If>
    <If when={isListMode() && isDesktop()}>
      <View style={{ gap: 10 }}>
          <If when={s.providers().length > 0}>
            <View class="flex-row items-center" style={{ height: 32, borderRadius: 8, borderWidth: 0.5, borderColor: desktopGlassDividerColor(), backgroundColor: desktopGlassInsetFill(), paddingHorizontal: 8, gap: 6 }}>
              <Icon name="search" size={14} color={p().mutedForeground} />
              <Input
                testID="settings-provider-search"
                accessibilityLabel={t('settings.providers.page.connect.searchProvidersPlaceholder')}
                placeholder={t('settings.providers.page.connect.searchProvidersPlaceholder')}
                value={s.providerSearch()}
                onChange={e => setS('providerSearch', e.value)}
                style={{ flex: 1, fontSize: 13, color: p().foreground }}
              />
              <If when={s.providerSearch().length > 0}>
                <Button
                  accessibilityLabel={t('settings.view.search.clear')}
                  onPress={() => setS('providerSearch', '')}
                  style={{ ...desktopIconButtonStyle('ghost', 'sm'), width: 20, height: 20, borderRadius: 6 }}
                  hoverStyle={desktopIconButtonHoverStyle('ghost')}
                >
                  <Icon name="close" size={12} color={p().mutedForeground} />
                </Button>
              </If>
            </View>
          </If>
          <If when={state.ready()}>
            <If when={s.providers().length === 0}>
              <View style={{ paddingVertical: 28, paddingHorizontal: 12, alignItems: 'center', gap: 6 }}>
                <Icon name="stack" size={28} color={p().mutedForeground} opacity={0.5} />
                <Text style={{ fontSize: 13, fontWeight: '500', color: p().mutedForeground, textAlign: 'center' }}>{t('settings.providers.sidebar.empty.title')}</Text>
                <Text style={{ fontSize: 11.5, color: p().mutedForeground, opacity: 0.75, textAlign: 'center' }}>{t('settings.providers.sidebar.empty.description')}</Text>
              </View>
            </If>
            <If when={userProviders().length > 0}>
              <View style={{ gap: 3 }}>
                <Each of={userProviders()} key={item => text(item.id)}>{item => sortable(text(item().id), () => text(item().name) || text(item().id), renderDesktopSidebarRow(item))}</Each>
              </View>
            </If>
            <If when={projectProviders().length > 0}>
              <View style={{ gap: 3 }}>
                <Text style={{ fontSize: 11.5, fontWeight: '500', color: p().mutedForeground, paddingHorizontal: 8, paddingTop: 6, paddingBottom: 2 }}>
                  {t('settings.providers.sidebar.section.projectProviders')}
                </Text>
                <Each of={projectProviders()} key={item => text(item.id)}>{item => sortable(text(item().id), () => text(item().name) || text(item().id), renderDesktopSidebarRow(item))}</Each>
              </View>
            </If>
            <If when={s.providers().length > 0 && s.providerSearch().trim().length > 0 && !visibleProviders().length}>
              <Text style={{ fontSize: 12, color: p().mutedForeground, paddingHorizontal: 8, paddingVertical: 8 }}>
                {t('settings.providers.page.connect.noProvidersFound')}
              </Text>
            </If>
          </If>
      </View>
    </If>

    <If when={isDesktop() && isDetailMode() && !!currentProvider() && !s.configEditing() && !s.editing()}>
      {providerHeader()}
    </If>

    {/* Shared connection form */}
    <If when={inForm() && !s.editing()}>
      <If when={s.configEditing() && s.dirty() && !state.busy() && (!!state.error() || needsKeyChoice() || !!s.editReceipt())}>
        <View class="flex-row flex-wrap items-center justify-end gap-2">
          <If when={!needsKeyChoice() && (!!state.error() || !!s.editReceipt())}>
            <SettingsActionButton compact testID="settings-provider-retry" label={t('common.actionRetry')} onPress={autoSave} />
          </If>
          <SettingsActionButton compact testID="settings-provider-cancel-edit" label={t('settings.common.actions.cancel')} onPress={() => { void load(state.operation(), true); }} />
        </View>
      </If>
      <If when={!s.configEditing() && !s.savedProvider()}>
        <View class="flex-row flex-wrap items-center justify-end gap-2">
          <If when={platform.os !== 'android'}><SettingsActionButton compact testID="settings-provider-import" disabled={creationLocked()} label={t('settings.providers.custom.importFile')} onPress={() => { void importConfig(true); }} /></If>
          <SettingsActionButton compact testID="settings-provider-paste" disabled={creationLocked()} label={t('settings.providers.custom.pasteJSON')} onPress={() => { void importConfig(false); }} />
        </View>
      </If>
      <SettingsGroup>
        <View testID="settings-provider-form" class="w-full min-w-0" style={{ padding: s.compactForm() ? 12 : 16, gap: 12 }}
          onLayout={event => {
            const width = event.bounds.size.width;
            const compact = !isDesktop() || width < 480;
            if (width > 0 && compact !== s.compactForm()) setS('compactForm', compact);
          }}>
          <If when={s.configEditing()}>{providerHeader()}</If>
          <If when={isCreating()}>
            <SettingsFormField stacked label={t('settings.providers.custom.name')}>
              {nameInput()}
            </SettingsFormField>
          </If>
          <If when={isCreating()}>
            <SettingsFormField stacked label={t('settings.providers.custom.icon')}>
              {icons.trigger(true)}
            </SettingsFormField>
          </If>
          <View class="min-w-0" style={{ gap: 6 }}>
            <View class="flex-row items-center gap-1">
              <Text style={{ ...settingsType('label'), color: mp().label }}>{t('settings.providers.custom.baseURL')}</Text>
              <Popover placement="top" align="start" margin={12} offset={6}
                open={s.showURL()} onOpenChange={e => setS('showURL', e.open)}
                popupClass="rounded-xl border border-border bg-card shadow-md p-3"
                popupStyle={{ width: Math.min(320, Math.max(1, windowSize().width - 24)) }}
                trigger={<View testID="settings-provider-url-info" role="button" focusable
                  class="size-6 items-center justify-center rounded-full hover:bg-accent active:opacity-70"
                  accessibilityLabel={t('settings.providers.custom.urlRules')} accessibilityDescription={t('settings.providers.custom.urlHelp')}
                  accessibilityState={{ expanded: s.showURL() }} tooltip={s.showURL() ? undefined : t('settings.providers.custom.urlHelp')}>
                  <Icon name="question" size={15} color={mp().secondaryLabel} />
                </View>}>
                <Text testID="settings-provider-url-details" style={{ ...settingsType('helper'), color: mp().label }}>{t('settings.providers.custom.urlHelp')}</Text>
              </Popover>
            </View>
            <SettingsTextInput form testID="settings-provider-url" placeholder="https://example.com" accessibilityLabel={t('settings.providers.custom.baseURL')} value={s.baseURL()} autoCapitalize="none" autoCorrect={false} disabled={textLocked()} onBlur={autoSave} onChange={next => changeField(() => setS('baseURL', next))} />
          </View>
          <SettingsFormField stacked label={t('settings.providers.custom.protocol')}>
            <SettingsSelect form align="start" popupStyle={{ width: 400, maxWidth: Math.max(1, windowSize().width - 16) }} testID="settings-provider-protocol" label={t('settings.providers.custom.protocol')} value={s.protocol()}
              items={customProviderProtocols.map(i => ({ value: i.package, title: `${i.label} (/${i.version}${i.path})` }))}
              renderItem={entry => <View class="flex-row items-center gap-2 flex-1 min-w-0">
                <View class="opacity-0 group-selected:opacity-100 shrink-0"><Icon name="check" size={14} color={mp().label} /></View>
                <Text class="flex-1 min-w-0" style={{ ...settingsType('label'), color: mp().label }}>{entry.title}</Text>
              </View>}
              disabled={creationLocked()} onChange={next => changeField(() => setS('protocol', next), true)} />
          </SettingsFormField>
          <SettingsFormField stacked label={t('settings.voice.page.field.apiKey')}>
            <View class="w-full justify-center">
              <SettingsTextInput form testID="settings-provider-key" placeholder={t(keepKey() && !needsKeyChoice() ? 'settings.providers.custom.keepKey' : 'settings.providers.custom.keyHint')} accessibilityLabel={t('settings.voice.page.field.apiKey')} value={s.apiKey()} masked={!s.revealKey()} inputStyle={{ paddingRight: 42 }} autoCapitalize="none" autoCorrect={false} disabled={textLocked()} onBlur={autoSave} onChange={next => changeField(() => setS({ apiKey: next, clearKey: false, revealKey: !!next && s.revealKey() }))} />
              <Button testID="settings-provider-toggle-key" accessibilityLabel={t('settings.providers.custom.toggleKey')} class="absolute right-0 items-center justify-center active:opacity-70 disabled:opacity-40" style={{ width: 38, height: 36 }}
                disabled={!s.apiKey()} onPress={() => setS('revealKey', !s.revealKey())}>
                <Icon name={s.revealKey() ? 'eye-off' : 'eye'} size={17} color={mp().secondaryLabel} />
              </Button>
            </View>
            <If when={needsKeyChoice()}><Text style={{ ...settingsType('helper'), color: mp().secondaryLabel }}>{t('settings.providers.custom.keyChanged')}</Text></If>
            <If when={s.hasKey() && !s.apiKey().trim()}>
              <SettingsToggleRow testID="settings-provider-clear-key" label={t('settings.providers.custom.clearKey')} checked={s.clearKey()} disabled={creationLocked()} onChange={next => changeField(() => setS('clearKey', next), true)} />
            </If>
          </SettingsFormField>
        </View>
      </SettingsGroup>
      <If when={isCreating()}>
        <SettingsGroup label={t('chat.unifiedControls.model.title')} count={s.models().length} actions={s.compactForm() ? undefined : modelActions()}>
          <If when={s.compactForm()}>
            <SettingsRow layout="stacked">{modelActions()}</SettingsRow>
          </If>
          <Each of={s.models()} key={m => m.id}>{(m, i) => <SettingsRow separated={s.compactForm() || i() > 0} layout="flush" dividerInset={isDesktop() ? 0 : nativeDensity().settings.navigationDividerInset}>
            <View class="flex-row items-center min-w-0" style={{ ...nativeDensity().settings.row, ...nativeDensity().settings.rowColumns }}>
              <NativeModelLogo modelID={m().id} size={22} />
              <Button testID={`settings-provider-draft-${m().id}`} class="flex-1 min-w-0 items-start" style={{ gap: nativeDensity().settings.rowCopy.gap }} disabled={createLocked()} onPress={() => { if (state.current() && !createLocked()) setS({ editingID: m().id, editing: true, edit: { ...m() } }); }}>
                <Text style={{ ...settingsType('label'), color: mp().label, numberOfLines: 1, textOverflow: 'ellipsis' }}>{m().name || m().id}</Text>
                <If when={!!m().name}><Text style={{ ...settingsType('helper'), color: mp().secondaryLabel, fontFamily: 'monospace', numberOfLines: 1, textOverflow: 'ellipsis' }}>{m().id}</Text></If>
              </Button>
              <Button class="size-8 shrink-0 rounded-full items-center justify-center active:opacity-70 disabled:opacity-40"
                style={{ backgroundColor: mp().inset }} accessibilityLabel={t('settings.providers.custom.removeModel')}
                disabled={createLocked()} onPress={() => { if (state.current() && !createLocked()) setS('models', s.models().filter(item => item.id !== m().id)); }}>
                <Icon name="subtract" size={16} color={mp().label} />
              </Button>
            </View>
          </SettingsRow>}</Each>
          <If when={!s.models().length}>
            <View class="items-center" style={{ padding: 24, gap: 5 }}>
              <Text style={{ ...settingsType('label'), color: mp().label, textAlign: 'center' }}>{t('settings.providers.custom.noModels')}</Text>
              <Text style={{ ...settingsType('helper'), color: mp().secondaryLabel, textAlign: 'center' }}>{t(s.baseURL().endsWith('#') ? 'settings.providers.custom.modelsEmpty' : 'settings.providers.custom.syncHint')}</Text>
            </View>
          </If>
        </SettingsGroup>
      </If>
    </If>
    <If when={isDesktop() && isDetailMode() && !s.configEditing() && !!state.error() && !state.busy()}>
      <SettingsActionButton compact label={t('common.actionRetry')} onPress={() => { void load(); }} />
    </If>

    {/* Provider detail view */}
    <If when={isDetailMode() && !!currentProvider() && !s.editing() && !isDesktop()}>
      <View testID="settings-provider-identity" class="flex-row items-center min-w-0" style={{ gap: 12, paddingHorizontal: 4 }}>
        <NativeProviderLogo providerID={logoID(currentProvider(), props.entity!)} size={38} />
        <View class="flex-1 min-w-0" style={{ gap: 2 }}>
          <Text style={{ fontSize: 18, fontWeight: '600', lineHeight: 24, color: mp().label, numberOfLines: 1, textOverflow: 'ellipsis' }}>
            {text(currentProvider()?.name) || props.entity}
          </Text>
          <Text style={{ fontSize: 12, lineHeight: 16, color: mp().secondaryLabel, fontFamily: 'monospace', numberOfLines: 1, textOverflow: 'ellipsis' }}>
            {props.entity}
          </Text>
        </View>
      </View>

      <SettingsGroup label={t('settings.providers.custom.connection')}>
        <SettingsToggleRow testID="settings-provider-enabled" label={t('settings.providers.custom.showInPicker')} checked={pickerEnabled()} disabled={detailLocked()} onChange={togglePicker} />
      </SettingsGroup>
      {/* Models Section */}
      <SettingsGroup
        label={t('settings.providers.custom.modelsCount', { count: providerModels().length })}
      >
        <SettingsRow layout="flush">
          <View class="flex-row items-center min-w-0" style={{ paddingHorizontal: 14, paddingVertical: 6, gap: 8 }}>
            <Icon name="search" size={15} color={mp().value} />
            <View class="flex-1 min-w-0">
              <SettingsTextInput fullWidth testID="settings-provider-filter" accessibilityLabel={t('settings.providers.page.models.filterPlaceholder')} placeholder={t('settings.providers.page.models.filterPlaceholder')} bordered={false} inputStyle={{ textAlign: 'left', paddingHorizontal: 0 }} value={s.filter()} onChange={next => setS('filter', next)} />
            </View>
            <If when={s.filter().length > 0}>
              <Button
                class="items-center justify-center rounded-full"
                style={{ width: 22, height: 22, backgroundColor: isDark() ? 'rgba(118, 118, 128, 0.28)' : 'rgba(120, 120, 128, 0.14)' }}
                hitSlop={8}
                accessibilityLabel={t('settings.view.search.clear')}
                onPress={() => setS('filter', '')}
              >
                <Icon name="close" size={12} color={mp().secondaryLabel} />
              </Button>
            </If>
          </View>
        </SettingsRow>
        <Each of={visibleModels().slice(0, MAX_VISIBLE_MODELS)} key={pair => pair[0]}>{(pair, index) => sortable(pair()[0], () => text(record(pair()[1]).name) || pair()[0], renderMobileModelRow(pair, index))}</Each>
        <If when={!visibleModels().length}><SettingsRow separated description={t('settings.providers.page.models.noModelsMatchFilter')} /></If>
      </SettingsGroup>
      <If when={visibleModels().length > MAX_VISIBLE_MODELS}>
        <Text style={{ ...settingsType('helper'), color: mp().secondaryLabel, paddingHorizontal: 16 }}>
          {t('settings.providers.models.limit', { count: visibleModels().length })}
        </Text>
      </If>
    </If>
    <If when={isDetailMode() && !!currentProvider() && !s.editing() && isDesktop()}>
      <View style={{ gap: 12 }}>
          <SettingsGroup
            label={t('settings.providers.custom.modelsCount', { count: addedCount() })}
            actions={s.configEditing() && !s.compactForm() ? modelActions() : undefined}
          >
            <If when={s.configEditing() && s.compactForm()}>
              <SettingsRow layout="stacked">{modelActions()}</SettingsRow>
            </If>
            <View class="flex-row flex-wrap items-center" style={{ paddingHorizontal: 12, paddingVertical: 8, gap: 6 }}>
                <View class="flex-row items-center flex-1" style={{ minWidth: 112, height: 28, borderRadius: 7, borderWidth: 0.5, borderColor: desktopGlassDividerColor(), backgroundColor: desktopGlassInsetFill(), paddingHorizontal: 8, gap: 6 }}>
                  <Icon name="search" size={13} color={p().mutedForeground} />
                  <Input
                    testID="settings-provider-filter"
                    accessibilityLabel={t('settings.providers.page.models.filterPlaceholder')}
                    placeholder={t('settings.providers.page.models.filterPlaceholder')}
                    value={s.filter()}
                    onChange={e => setS('filter', e.value)}
                    style={{ flex: 1, fontSize: 12, color: p().foreground }}
                  />
                </View>
                <Button
                  testID="settings-provider-add-all"
                  disabled={detailLocked() || providerModels().every(([id]) => isAdded(id))}
                  onPress={() => { void setAdded(providerModels().map(([id]) => id), true); }}
                  style={{
                    ...desktopButtonStyle('ghost', 'sm'),
                    opacity: detailLocked() || providerModels().every(([id]) => isAdded(id)) ? 0.38 : 1,
                  }}
                  hoverStyle={detailLocked() || providerModels().every(([id]) => isAdded(id)) ? undefined : desktopButtonHoverStyle('ghost')}
                  activeStyle={DESKTOP_BUTTON_ACTIVE_STYLE}
                >
                  <Text style={{ fontSize: 12.5, fontWeight: '500', color: p().foreground }}>{t('settings.providers.custom.addAllModels')}</Text>
                </Button>
                <Button
                  testID="settings-provider-remove-all"
                  disabled={detailLocked() || !providerModels().some(([id]) => isAdded(id))}
                  onPress={() => { void setAdded(providerModels().map(([id]) => id), false); }}
                  style={{
                    ...desktopButtonStyle('ghost', 'sm'),
                    opacity: detailLocked() || !providerModels().some(([id]) => isAdded(id)) ? 0.38 : 1,
                  }}
                  hoverStyle={detailLocked() || !providerModels().some(([id]) => isAdded(id)) ? undefined : desktopButtonHoverStyle('ghost')}
                  activeStyle={DESKTOP_BUTTON_ACTIVE_STYLE}
                >
                  <Text style={{ fontSize: 12.5, fontWeight: '500', color: p().foreground }}>{t('settings.providers.models.removeAll')}</Text>
                </Button>
            </View>
            <Each of={visibleModels().slice(0, MAX_VISIBLE_MODELS)} key={pair => pair[0]}>{(pair, index) => sortable(pair()[0], () => text(record(pair()[1]).name) || pair()[0], renderDesktopModelRow(pair, index))}</Each>
            <If when={!visibleModels().length}><SettingsRow description={t('settings.providers.page.models.noModelsMatchFilter')} /></If>
          </SettingsGroup>

          <If when={visibleModels().length > MAX_VISIBLE_MODELS}>
            <Text style={{ fontSize: 12, color: p().mutedForeground, paddingHorizontal: 4 }}>
              {t('settings.providers.models.limit', { count: visibleModels().length })}
            </Text>
          </If>
          <If when={!!s.removedModel() && !isAdded(s.removedModel())}>
            <View class="flex-row items-center justify-between" style={{ paddingHorizontal: 4, gap: 12 }}>
              <Text style={{ fontSize: 12, color: p().mutedForeground }}>{t('settings.providers.models.removed', { name: s.removedModel() })}</Text>
              <SettingsActionButton compact label={t('settings.providers.models.undo')} disabled={detailLocked()} onPress={() => { void setAdded([s.removedModel()], true); }} />
            </View>
          </If>
          <If when={s.modelSaved()}>
            <SettingsActionButton compact label={t('settings.voice.volcengine.retry')} onPress={() => { void load(); }} />
          </If>
      <If when={!s.removalMetadataFailed() && !!removalHint()}><Text testID="settings-provider-delete-hint" style={{ ...settingsType('helper'), color: p().mutedForeground, paddingHorizontal: 16 }}>{removalHint()}</Text></If>
          <If when={s.removalMetadataFailed()}>
            <SettingsGroup>
              <SettingsRow description={t('settings.providers.page.toast.providerSourcesLoadFailed')}>
                <SettingsActionButton compact testID="settings-provider-delete-metadata-retry" label={t('settings.voice.volcengine.retry')} disabled={state.busy()} onPress={() => { void state.perform(loadRemoval); }} />
              </SettingsRow>
            </SettingsGroup>
          </If>
      </View>
    </If>

    {icons.render()}
    {discovery.render()}
    <Sheet testID="settings-provider-model-sheet" open={s.editing()} closeOnSwipe={!state.busy()} closeOnEscape={!state.busy()} closeOnBackdropPress={!state.busy()} onOpenChange={e => { if (!e.open) closeModel(); }} popupStyle={settingsCanvasStyle()} detents={[.85, 1]}>
      <SettingsEditorSheetHeader title={t('settings.providers.custom.editModel')} onClose={closeModel} closeDisabled={state.busy()} actions={<SettingsConfirmButton testID="settings-provider-model-save" label={t('sidebarFilesTree.menu.save')} disabled={state.busy() || s.modelConflict()} onPress={() => { void saveModel(); }} />} />
      <Scroll class="flex-1" contentStyle={settingsPageContent()} keyboardShouldPersistTaps="handled">
        <SettingsFeedback state={state} />
        <SettingsGroup>
          <SettingsInputRow testID="settings-provider-model-id" label={t('settings.providers.custom.modelId')} accessibilityLabel={t('settings.providers.custom.modelId')} value={s.edit()?.id || ''} disabled={!inForm() || state.busy()} onChange={next => editValue('id', next)} />
          <SettingsInputRow testID="settings-model-name" label={t('settings.providers.custom.modelName')} accessibilityLabel={t('settings.providers.custom.modelName')} value={s.edit()?.name || ''} disabled={modelLocked()} separated onChange={next => editValue('name', next)} />
          <SettingsInputRow label={t('settings.providers.custom.context')} value={s.edit()?.context || ''} disabled={modelLocked()} separated onChange={next => editValue('context', next)} />
          <SettingsInputRow label={t('settings.providers.custom.output')} value={s.edit()?.output || ''} disabled={modelLocked()} separated onChange={next => editValue('output', next)} />
          <SettingsToggleRow label={t('settings.providers.custom.tools')} checked={s.edit()?.tools === true} disabled={modelLocked()} separated onChange={next => editValue('tools', next)} />
          <SettingsToggleRow label={t('settings.providers.custom.vision')} checked={s.edit()?.vision === true} disabled={modelLocked()} separated onChange={next => editValue('vision', next)} />
        </SettingsGroup>
        <If when={s.configEditing() && !!s.editingID()}>
          <SettingsActionButton compact label={t('settings.providers.custom.removeModel')} disabled={state.busy()} onPress={() => {
            setS({ models: s.models().filter(item => item.id !== s.editingID()), editing: false, edit: null, editingID: null, dirty: true });
            autoSave();
          }} />
        </If>
      </Scroll>
    </Sheet>
  </Scroll>;
}
