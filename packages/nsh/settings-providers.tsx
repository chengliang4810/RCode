import { Clipboard, Picker, cleanup, effect, platform, Scroll, Text, untracked, View } from 'nsh';
import { colorScheme, token } from './appearance-colors';
import { Button, Input } from 'nsh/base';
import { Icon } from './Icon';
import { nativeDensity } from './appearance';
import { NativeModelLogo } from './chat-identity';
import { native } from './runtime';
import { editProviderConfig, exportProviderJSON, importProviderJSON, providerJSONLimit } from './settings-provider-config';
import { NativeProviderLogo, providerLogoIDs } from './provider-logo';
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
  const isCreating = () => !!props.create || !!props.onSetupConnected;
  const isDetailMode = () => !!props.entity;
  const isListMode = () => !props.entity && !isCreating();
  const state = settingsPageLifetime();
  const [s, setS] = createStore({
    configEditing: false, logo: '', revision: '', hasKey: false, clearKey: false, editReceipt: '',
    compactForm: !isDesktop(), revealKey: false, showURL: false,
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
  const creationID = `custom-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
  let creationAttempted = false;
  const initOp = state.operation();
  const removal = createProviderRemoval(initOp?.request ?? (async () => { throw new Error('Runtime changed'); }), { providerID: isDetailMode() ? (props.entity || '') : '', current: initOp?.current ?? (() => false) });
  state.observeOperation(op => { removal.replaceLane(op); if (op) void load(op); });
  const publishCatalog = useSettingsInvalidation({ key: ['settings-providers', state.identityKey], enabled: () => isListMode(), active: () => props.active === true, refreshOnActivate: true, busy: state.busy, current: state.current, onRefresh: () => { void load(); } });
  const currentProvider = () => isDetailMode() ? s.providers().find(i => i.id === props.entity) : undefined;
  const detailLocked = () => state.busy() || s.removalStarted(), creationLocked = () => !!s.editReceipt() || state.busy() || creationAttempted || !!s.savedProvider();
  const createLocked = () => !!s.editReceipt() || state.busy() || creationAttempted, modelLocked = () => state.busy() || !!s.pendingModel();
  const changeCreation = (work: () => void) => { if (state.current() && !creationLocked()) work(); };
  const run = (work: (op: SettingsOperation) => Promise<void>, op: SettingsOperation | null = state.operation()) => op?.current() ? state.perform(work, op) : Promise.resolve();
  cleanup(() => setS('apiKey', ''));
  effect(() => {
    if (props.active === false) setS('revealKey', false);
  });

  if (isDesktop() && props.onCollectionNavigation) {
    effect(() => {
      const blocked = s.configEditing() || !!state.busy() || s.removalStarted() || !!s.pendingModel() || !!s.pendingVisibility() || creationAttempted && !s.savedProvider();
      untracked(() => props.onCollectionNavigation?.({ blocked, back: props.onBack }));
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
  const load = (operation: SettingsOperation | null = state.operation()) => isDetailMode() && removal.started() ? run(loadRemoval, operation) : run(async op => {
    if (isCreating() && !creationAttempted) { state.ready.set(true); return; }
    const rows = await readSettingsCollection(op.request, 'providers');
    const prefs = isDetailMode() ? settingsObject(await op.request('/api/config/settings')) : {};
    if (!op.current()) return;
    adoptVisibility(prefs); setS('hiddenModels', prefs.hiddenModels === undefined ? [] : settingsRows(prefs.hiddenModels));
    adoptCreation(rows); adoptModel(rows); setS('providers', rows); state.ready.set(true);
    if (isDetailMode() && !rows.some(i => i.id === props.entity)) throw new Error(t('common.unavailable'));
    if (isDetailMode()) {
      await loadRemoval(op);
    } else if (isListMode() && op.current()) {
      void loadSourcesQuiet(op);
    }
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
  const providerModels = () => Object.entries(record(currentProvider()?.models));
  const addedCount = () => providerModels().filter(([id]) => isAdded(id)).length;
  const visibleModels = () => {
    const q = s.filter().trim().toLocaleLowerCase();
    const list = providerModels().filter(([id, v]) => !q || `${id} ${text(record(v).name)}`.toLocaleLowerCase().includes(q));
    return list.sort((a, b) => Number(!isAdded(a[0])) - Number(!isAdded(b[0])));
  };
  const visibleProviders = () => {
    const q = s.providerSearch().trim().toLowerCase();
    return s.providers().filter(p => (!q || `${text(p.name)} ${text(p.id)}`.toLowerCase().includes(q)));
  };
  const userProviders = () => visibleProviders().filter(p => !s.sources()[text(p.id)]?.project?.exists);
  const projectProviders = () => visibleProviders().filter(p => s.sources()[text(p.id)]?.project?.exists === true);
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
  const requestURL = () => endpoint()?.requestURL.split('?')[0] ?? '';
  const requestPath = () => requestURL().replace(/^https?:\/\/[^/]+/i, '') || '/';
  const modelActions = () => <View class="flex-row flex-wrap items-center justify-end gap-2">
    <SettingsActionButton compact primary icon="refresh" testID="settings-provider-sync" label={t('settings.providers.custom.fetchModels')} disabled={creationLocked() || !endpoint()?.modelsURL} onPress={() => { void fetchModels(); }} />
    <SettingsActionButton compact icon="add" testID="settings-provider-add-model" label={t('gitView.pr.actions.add')} accessibilityLabel={t('settings.providers.custom.addModel')} disabled={createLocked()} onPress={() => { if (state.current() && !createLocked()) setS({ editingID: null, editing: true, edit: newModel(), revealKey: false }); }} />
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
    if (s.pendingModel()) { const refreshed = await readSettingsCollection(op.request, 'providers'); if (op.current()) { adoptModel(refreshed); setS('providers', refreshed); } return; }
    const model = s.edit(); if (!model) return;
    const badNum = (v: string) => !!v && (!Number.isSafeInteger(Number(v)) || Number(v) < 1);
    if (!model.id.trim() || /\s/.test(model.id) || model.name.length > 1024 || badNum(model.context) || badNum(model.output) || (model.context && model.output && Number(model.output) > Number(model.context))) throw new Error(t('settings.providers.custom.invalidModel'));
    if (s.models().some(i => i.id === model.id && i.id !== s.editingID())) throw new Error(t('settings.providers.custom.invalidModels'));
    if (!inForm()) {
      const targetId = s.editingID() || model.id, orig = record(record(currentProvider()?.models)[targetId]);
      setS({ pendingModel: { draft: { ...model }, id: targetId }, modelSaved: true });
      let receipt: Row;
      try { receipt = await op.transaction('/api/config/providers/model', 'PUT', { providerId: props.entity, modelId: s.editingID(), name: model.name, tools: model.tools, vision: model.vision, inputModalities: modelInput(orig), context: model.context ? Number(model.context) : null, output: model.output ? Number(model.output) : null }); }
      catch (error) {
        const rej = record(error);
        // This route maps its pre-write INVALID_MODEL to this exact HTTP response.
        if (op.current() && rej.status === 400 && (rej.code === 'INVALID_MODEL' || rej.message === 'HTTP 400: Unable to save provider model')) { setS({ pendingModel: null, modelSaved: false }); throw new Error(t('settings.providers.custom.invalidModel')); }
        throw error;
      }
      if (!op.current()) return;
      if (receipt.providerId !== props.entity || receipt.modelId !== targetId) throw new Error(t('settings.providers.custom.refreshFailed'));
      setS('modelSaved', true); state.notice.set(t('settings.agents.page.toast.savedNextRequest'));
      const refreshed = await readSettingsCollection(op.request, 'providers');
      if (op.current()) { adoptModel(refreshed); setS('providers', refreshed); }
    } else setS({ models: s.editingID() ? s.models().map(i => i.id === s.editingID() ? model : i) : [...s.models(), model], editing: false, edit: null, editingID: null });
  }, operation);

  const beginEdit = () => run(async op => {
    const id = props.entity!;
    const result = settingsObject(await op.request('/api/config/providers/custom/read', 'POST', { providerId: id }));
    if (!op.current()) return;
    const draft = editProviderConfig(result, id);
    originals = new Map(draft.models.map(model => [model.id, model]));
    setS({ ...draft, configEditing: true, revealKey: false, clearKey: false, showURL: false });
  });
  const closeEdit = () => {
    originals.clear();
    setS({ configEditing: false, editReceipt: '', apiKey: '', revealKey: false, models: [], revision: '', hasKey: false, clearKey: false });
  };
  const verifyEdit = async (op: SettingsOperation) => {
    const rows = await readSettingsCollection(op.request, 'providers');
    if (!op.current()) return;
    const updated = rows.find(row => row.id === props.entity);
    if (!updated || updated.revision !== s.editReceipt()) throw new Error(t('settings.providers.custom.changed'));
    setS('providers', rows);
    closeEdit();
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
  const exportConfig = (file: boolean) => run(async op => {
    const id = props.entity!, revision = currentProvider()?.revision;
    const label = t(file ? 'settings.providers.custom.exportFile' : 'settings.providers.custom.copyJSON');
    if (!await confirmSettingsAction({ title: label, description: t('settings.providers.custom.keyWarning'), confirmLabel: label, current: op.current }) || !op.current()) return;
    try {
      const result = settingsObject(await op.request('/api/config/providers/custom/export', 'POST', { providerId: id, revision, includeKey: true }));
      if (!op.current()) return;
      const content = exportProviderJSON(result, id);
      if (file) {
        const saved = await native<{ saved?: boolean; cancelled?: boolean }>('desktop.saveFile', { filename: 'provider.json', content }, { timeout: 0 });
        if (saved?.cancelled) return;
        if (!saved?.saved) throw new Error();
      } else await Clipboard.writeText(content);
      if (op.current()) state.notice.set(t(file ? 'filesView.editor.saved' : 'settings.remoteInstances.clientAuth.actions.copied'));
    } catch { throw new Error(t('settings.providers.custom.exportFailed')); }
  });
  const configActions = () => <View class="flex-row items-center flex-wrap gap-2">
    <SettingsActionButton compact primary testID="settings-provider-config-edit" label={t('settings.providers.custom.editConfig')} disabled={detailLocked() || !!s.pendingModel() || !!s.pendingVisibility()} onPress={() => { void beginEdit(); }} />
    <If when={isDesktop()}><SettingsActionButton compact testID="settings-provider-export" label={t('settings.providers.custom.exportFile')} disabled={detailLocked()} onPress={() => { void exportConfig(true); }} /></If>
    <SettingsActionButton compact testID="settings-provider-copy" label={t('settings.providers.custom.copyJSON')} disabled={detailLocked()} onPress={() => { void exportConfig(false); }} />
  </View>;

  const saveProvider = (operation: SettingsOperation | null = state.operation()) => run(async op => {
    if (s.editReceipt()) return verifyEdit(op);
    if (s.savedProvider()) { props.onBack(); return; }
    if (creationAttempted) { const refreshed = await readSettingsCollection(op.request, 'providers'); if (op.current()) { adoptCreation(refreshed); setS('providers', refreshed); } return; }
    const resolved = endpoint(), list = s.models();
    if (!resolved || !s.providerName().trim()) throw new Error(t('settings.providers.custom.saveFailed'));
    if (!list.length) throw new Error(t('settings.providers.custom.modelsEmpty'));
    if (new Set(list.map(m => m.id.trim())).size !== list.length) throw new Error(t('settings.providers.custom.invalidModels'));
    const config = { logo: s.logo(), name: s.providerName().trim(), package: s.protocol(), settings: { baseURL: resolved.baseURL }, models: Object.fromEntries(list.map(m => [m.id.trim(), originals.get(m.id) === m ? { preserve: true } : modelConfig(m, originals.has(m.id))])) };
    if (s.configEditing()) {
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
      setS({ editReceipt: text(receipt.revision), apiKey: '', revealKey: false });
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
  }, operation);

  const fetchModels = () => creationAttempted || s.savedProvider() ? Promise.resolve() : state.perform(async op => {
    const resolved = endpoint(); if (!resolved?.modelsURL) throw new Error(t('settings.providers.custom.discoveryFailed'));
    const response = settingsObject(await op.request('/api/config/providers/custom/models', 'POST', { package: s.protocol(), baseURL: resolved.baseURL, ...(keepKey() ? { providerId: props.entity, revision: s.revision() } : { apiKey: s.apiKey() }) }));
    if (!op.current()) return;
    const existing = new Set(s.models().map(m => m.id));
    const models = settingsRows(response.models).flatMap(i => {
      const id = text(i.id).trim();
      if (!id || existing.has(id)) return [];
      existing.add(id);
      return [{ id, name: text(i.name) || id, tools: i.tools !== false, vision: i.vision === true, context: i.context ? String(i.context) : '', output: i.output ? String(i.output) : '' }];
    });
    setS('models', [...s.models(), ...models]);
  });

  const openModel = ([id, item]: [string, unknown]) => {
    if (!state.current() || state.busy() || removal.started() || s.pendingModel()) return;
    const row = record(item), limit = record(row.limit);
    setS({ editingID: id, editing: true, edit: { id, name: text(row.name), context: limit.context ? String(limit.context) : '', output: limit.output ? String(limit.output) : '', tools: modelTools(row), vision: modelInput(row).includes('image') } });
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
          accessibilityLabel={name()}
          onPress={() => props.onOpen({ page: 'providers', entity: id() })}
        >
          <View class="flex-row items-center min-w-0" style={{ ...nativeDensity().settings.row, ...nativeDensity().settings.rowColumns }}>
            <NativeProviderLogo providerID={text(prov().logo) || id()} size={28} />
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
          <Button
            testID={`settings-provider-edit-${id()}`}
            class="flex-1 min-w-0 items-start"
            style={{ gap: 3, opacity: added() ? 1 : 0.65 }}
            disabled={modelLocked() || s.removalStarted()}
            onPress={() => openModel(pair())}
          >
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
          </Button>
          <Button
            class="shrink-0 items-center justify-center rounded-full active:bg-accent disabled:opacity-40"
            style={{ width: 32, height: 32 }}
            hitSlop={4}
            accessibilityLabel={t('settings.providers.custom.editModel')}
            disabled={modelLocked() || s.removalStarted()}
            onPress={() => openModel(pair())}
          >
            <Icon name="edit" size={16} color={mp().secondaryLabel} />
          </Button>
          <Button
            testID={`settings-provider-toggle-${id()}`}
            class="shrink-0 items-center justify-center rounded-full active:opacity-70 disabled:opacity-40"
            style={{ width: 32, height: 32, backgroundColor: mp().inset }}
            hitSlop={6}
            disabled={detailLocked()}
            accessibilityLabel={t(added() ? 'settings.providers.custom.removeModel' : 'settings.providers.custom.addModel')}
            onPress={() => { void setAdded([id()], !added()); }}
          >
            <Icon name={added() ? 'subtract' : 'add'} size={16} color={added() ? mp().label : mp().accent} />
          </Button>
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
        onPress={() => props.onOpen({ page: 'providers', entity: id() })}
        style={{
          flexDirection: 'row',
          alignItems: 'center',
          gap: 10,
          paddingHorizontal: 8,
          paddingVertical: 7,
          minHeight: 42,
          borderRadius: 10,
          backgroundColor: selected() ? desktopGlassActiveFill() : 'transparent',
        }}
        hoverStyle={{ backgroundColor: selected() ? desktopGlassActiveFill() : desktopGlassHoverFill() }}
        activeStyle={DESKTOP_BUTTON_ACTIVE_STYLE}
      >
        <NativeProviderLogo providerID={text(prov().logo) || id()} size={20} />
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
            disabled={modelLocked() || s.removalStarted()}
            onPress={() => openModel(pair())}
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
            disabled={modelLocked() || s.removalStarted()}
            onPress={() => openModel(pair())}
            style={{ ...desktopIconButtonStyle('ghost', 'sm'), opacity: modelLocked() || s.removalStarted() ? 0.35 : 1 }}
            hoverStyle={desktopIconButtonHoverStyle('ghost')}
            activeStyle={DESKTOP_BUTTON_ACTIVE_STYLE}
          >
            <Icon name="edit" size={15} color={p().mutedForeground} />
          </Button>
          <Button
            testID={`settings-provider-toggle-${id()}`}
            accessibilityLabel={t(added() ? 'settings.providers.custom.removeModel' : 'settings.providers.custom.addModel')}
            disabled={detailLocked()}
            onPress={() => { void setAdded([id()], !added()); }}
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

  return <Scroll class="flex-1" contentStyle={settingsPageContent()} keyboardShouldPersistTaps="always">
    <If when={isListMode()}>
      <SettingsPageActions register={props.registerHeader}>
        <SettingsHeaderIconButton
          testID="settings-provider-add"
          placement={props.registerHeader ? 'navigation' : 'sheet'}
          accessibilityLabel={t('settings.providers.sidebar.actions.connectProviderAria')}
          onPress={() => props.onOpen({ page: 'providers', create: true })}
        >
          <Icon name="add" size={isDesktop() ? 15 : 20} color={isDesktop() ? p().foreground : undefined} />
        </SettingsHeaderIconButton>
      </SettingsPageActions>
    </If>
    <If when={inForm() && !s.editing()}>
      <SettingsPageActions register={props.registerHeader}><SettingsConfirmButton inNavigationBar={!!props.registerHeader} testID="settings-provider-save" label={t(s.editReceipt() ? 'common.actionRetry' : s.savedProvider() ? 'gitView.common.done' : 'sidebarFilesTree.menu.save')} disabled={state.busy()} onPress={() => { void saveProvider(); }} /></SettingsPageActions>
    </If>
    <If when={isDetailMode() && !s.configEditing() && !!currentProvider() && !s.editing() && !isDesktop()}>
      <SettingsPageActions register={props.registerHeader}>
        <SettingsHeaderIconButton
          testID="settings-provider-delete"
          placement={props.registerHeader ? 'navigation' : 'sheet'}
          accessibilityLabel={t(s.removalStarted() ? 'settings.voice.volcengine.retry' : 'mobile.instances.delete')}
          disabled={state.busy() || !s.removalSnapshot() || !!removalHint()}
          onPress={() => { void deleteProvider(); }}
        >
          <Icon name={s.removalStarted() ? 'refresh' : 'delete-bin'} size={20} color={s.removalStarted() ? undefined : token('destructive')} />
        </SettingsHeaderIconButton>
      </SettingsPageActions>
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
          <SettingsGroup label={t(projectProviders().length > 0 ? 'settings.providers.sidebar.section.userProviders' : 'settings.page.providers.title')}>
            <Each of={userProviders()} key={item => text(item.id)}>{(item, i) => renderMobileProviderRow(item, i)}</Each>
          </SettingsGroup>
        </If>
        <If when={projectProviders().length > 0}>
          <SettingsGroup label={t('settings.providers.sidebar.section.projectProviders')}>
            <Each of={projectProviders()} key={item => text(item.id)}>{(item, i) => renderMobileProviderRow(item, i)}</Each>
          </SettingsGroup>
        </If>
        <If when={!visibleProviders().length}>
          <SettingsGroup label={t(s.providers().length ? 'settings.page.providers.title' : 'settings.providers.sidebar.empty.title')}>
            <SettingsRow description={t(s.providers().length ? 'settings.providers.page.connect.noProvidersFound' : 'settings.providers.sidebar.empty.description')} />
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
                <Text style={{ fontSize: 11.5, fontWeight: '500', color: p().mutedForeground, paddingHorizontal: 8, paddingTop: 4, paddingBottom: 2 }}>
                  {t('settings.providers.sidebar.section.userProviders')}
                </Text>
                <Each of={userProviders()} key={item => text(item.id)}>{item => renderDesktopSidebarRow(item)}</Each>
              </View>
            </If>
            <If when={projectProviders().length > 0}>
              <View style={{ gap: 3 }}>
                <Text style={{ fontSize: 11.5, fontWeight: '500', color: p().mutedForeground, paddingHorizontal: 8, paddingTop: 6, paddingBottom: 2 }}>
                  {t('settings.providers.sidebar.section.projectProviders')}
                </Text>
                <Each of={projectProviders()} key={item => text(item.id)}>{item => renderDesktopSidebarRow(item)}</Each>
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

    {/* Custom provider creation */}
    <If when={inForm() && !s.editing()}>
      <View class="flex-row flex-wrap items-center justify-end gap-2">
        <If when={s.configEditing()}>
          <SettingsActionButton compact testID="settings-provider-cancel-edit" disabled={state.busy()} label={t('settings.common.actions.cancel')} onPress={() => { const reload = !!s.editReceipt(); closeEdit(); if (reload) void load(); }} />
        </If>
        <If when={!s.configEditing() && !s.savedProvider()}>
          <If when={platform.os !== 'android'}><SettingsActionButton compact testID="settings-provider-import" disabled={creationLocked()} label={t('settings.providers.custom.importFile')} onPress={() => { void importConfig(true); }} /></If>
          <SettingsActionButton compact testID="settings-provider-paste" disabled={creationLocked()} label={t('settings.providers.custom.pasteJSON')} onPress={() => { void importConfig(false); }} />
        </If>
      </View>
      <SettingsGroup label={t('settings.providers.custom.connection')}>
        <View testID="settings-provider-form" class="w-full min-w-0" style={{ padding: s.compactForm() ? 14 : 20, gap: 16 }}
          onLayout={event => {
            const width = event.bounds.size.width;
            const compact = !isDesktop() || width < 480;
            if (width > 0 && compact !== s.compactForm()) setS('compactForm', compact);
          }}>
          <SettingsFormField stacked={s.compactForm()} label={t('settings.providers.custom.name')}>
            <SettingsTextInput form testID="settings-provider-name" placeholder={t('settings.providers.custom.nameHint')} accessibilityLabel={t('settings.providers.custom.name')} value={s.providerName()} autoCapitalize="none" autoCorrect={false} disabled={creationLocked()} onChange={next => changeCreation(() => setS('providerName', next))} />
          </SettingsFormField>
          <SettingsFormField stacked={s.compactForm()} label={t('settings.providers.custom.icon')}>
            <View class="flex-row items-center gap-2">
              <NativeProviderLogo providerID={s.logo() || s.providerName() || 'custom'} size={24} />
              <View class="flex-1 min-w-0">
                <SettingsSelect form testID="settings-provider-icon" label={t('settings.providers.custom.icon')} value={s.logo() || 'auto'}
                  items={[{ title: t('settings.remoteInstances.page.field.auto'), value: 'auto' }, ...providerLogoIDs.map(value => ({ title: value, value }))]}
                  disabled={creationLocked()} onChange={next => changeCreation(() => setS('logo', next === 'auto' ? '' : next))} />
              </View>
            </View>
          </SettingsFormField>
          <SettingsFormField stacked={s.compactForm()} label={t('settings.providers.custom.protocol')}>
            <SettingsSelect form testID="settings-provider-protocol" label={t('settings.providers.custom.protocol')} value={s.protocol()} items={customProviderProtocols.map(i => ({ value: i.package, title: i.label }))} disabled={creationLocked()} onChange={next => changeCreation(() => setS('protocol', next))} />
          </SettingsFormField>
          <SettingsFormField stacked={s.compactForm()} label={t('settings.providers.custom.baseURL')}>
            <SettingsTextInput form testID="settings-provider-url" placeholder="https://example.com" accessibilityLabel={t('settings.providers.custom.baseURL')} value={s.baseURL()} autoCapitalize="none" autoCorrect={false} disabled={creationLocked()} onChange={next => changeCreation(() => setS('baseURL', next))} />
            <If when={!!endpoint()}>
              <Button testID="settings-provider-url-info" class="flex-row items-center min-w-0 active:opacity-70" style={{ gap: 6, minHeight: 32 }}
                accessibilityLabel={t('settings.providers.custom.urlRules')} accessibilityDescription={t('settings.providers.custom.urlExact', { url: requestPath() })} onPress={() => setS('showURL', !s.showURL())}>
                <Text class="shrink min-w-0" style={{ ...settingsType('helper'), color: mp().secondaryLabel, numberOfLines: 1, textOverflow: 'ellipsis' }}>{t('settings.providers.custom.urlExact', { url: requestPath() })}</Text>
                <Icon name="information" size={15} color={mp().secondaryLabel} />
              </Button>
              <If when={s.showURL()}>
                <Text testID="settings-provider-url-details" style={{ ...settingsType('helper'), color: mp().secondaryLabel }}>{t('settings.providers.custom.urlAuto', { url: requestURL() })}</Text>
              </If>
            </If>
          </SettingsFormField>
          <SettingsFormField stacked={s.compactForm()} label={t('settings.voice.page.field.apiKey')}>
            <View class="w-full justify-center">
              <SettingsTextInput form testID="settings-provider-key" placeholder={t(keepKey() ? 'settings.providers.custom.keepKey' : 'settings.providers.custom.keyHint')} accessibilityLabel={t('settings.voice.page.field.apiKey')} value={s.apiKey()} masked={!s.revealKey()} inputStyle={{ paddingRight: 42 }} autoCapitalize="none" autoCorrect={false} disabled={creationLocked()} onChange={next => changeCreation(() => setS({ apiKey: next, clearKey: false, revealKey: !!next && s.revealKey() }))} />
              <Button testID="settings-provider-toggle-key" accessibilityLabel={t('settings.providers.custom.toggleKey')} class="absolute right-0 items-center justify-center active:opacity-70 disabled:opacity-40" style={{ width: 38, height: 36 }}
                disabled={!s.apiKey()} onPress={() => setS('revealKey', !s.revealKey())}>
                <Icon name={s.revealKey() ? 'eye-off' : 'eye'} size={17} color={mp().secondaryLabel} />
              </Button>
            </View>
            <If when={s.hasKey() && !s.apiKey()}>
              <SettingsToggleRow testID="settings-provider-clear-key" label={t('settings.providers.custom.clearKey')} checked={s.clearKey()} disabled={creationLocked()} onChange={next => changeCreation(() => setS('clearKey', next))} />
            </If>
          </SettingsFormField>
        </View>
      </SettingsGroup>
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

    {/* Provider detail view */}
    <If when={isDetailMode() && !s.configEditing() && !!currentProvider() && !s.editing() && !isDesktop()}>
      {/* Provider Identity Header */}
      <View testID="settings-provider-identity" class="flex-row items-center min-w-0" style={{ gap: 12, paddingHorizontal: 4 }}>
        <NativeProviderLogo providerID={text(currentProvider()?.logo) || props.entity!} size={38} />
        <View class="flex-1 min-w-0" style={{ gap: 2 }}>
          <Text style={{ fontSize: 18, fontWeight: '600', lineHeight: 24, color: mp().label, numberOfLines: 1, textOverflow: 'ellipsis' }}>
            {text(currentProvider()?.name) || props.entity}
          </Text>
          <Text style={{ fontSize: 12, lineHeight: 16, color: mp().secondaryLabel, fontFamily: 'monospace', numberOfLines: 1, textOverflow: 'ellipsis' }}>
            {props.entity}
          </Text>
        </View>
      </View>

      <If when={!!removalHint()}><Text testID="settings-provider-delete-hint" style={{ ...settingsType('helper'), color: mp().secondaryLabel, paddingHorizontal: 16 }}>{removalHint()}</Text></If>
      {configActions()}

      {/* Models Section */}
      <SettingsGroup
        label={t('settings.providers.custom.modelsCount', { count: addedCount() })}
        actions={
          <View class="flex-row items-center justify-end" style={{ gap: 6 }}>
            <SettingsActionButton compact testID="settings-provider-add-all" label={t('settings.providers.custom.addAllModels')} disabled={detailLocked() || providerModels().every(([id]) => isAdded(id))} onPress={() => { void setAdded(providerModels().map(([id]) => id), true); }} />
            <SettingsActionButton compact testID="settings-provider-remove-all" label={t('settings.providers.models.removeAll')} disabled={detailLocked() || !providerModels().some(([id]) => isAdded(id))} onPress={() => { void setAdded(providerModels().map(([id]) => id), false); }} />
          </View>
        }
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
        <Each of={visibleModels().slice(0, MAX_VISIBLE_MODELS)} key={pair => pair[0]}>{(pair, index) => renderMobileModelRow(pair, index)}</Each>
        <If when={!visibleModels().length}><SettingsRow separated description={t('settings.providers.page.models.noModelsMatchFilter')} /></If>
        <If when={!!s.removedModel() && !isAdded(s.removedModel())}><SettingsRow separated description={t('settings.providers.models.removed', { name: s.removedModel() })}><SettingsActionButton compact label={t('settings.providers.models.undo')} disabled={detailLocked()} onPress={() => { void setAdded([s.removedModel()], true); }} /></SettingsRow></If>
      </SettingsGroup>
      <If when={visibleModels().length > MAX_VISIBLE_MODELS}>
        <Text style={{ ...settingsType('helper'), color: mp().secondaryLabel, paddingHorizontal: 16 }}>
          {t('settings.providers.models.limit', { count: visibleModels().length })}
        </Text>
      </If>
      <If when={s.modelSaved()}><SettingsActionButton compact label={t('settings.voice.volcengine.retry')} onPress={() => { void load(); }} /></If>
      <If when={s.removalMetadataFailed() || s.removalSnapshot()?.environment === true}><SettingsActionButton compact testID="settings-provider-delete-metadata-retry" label={t('settings.voice.volcengine.retry')} disabled={state.busy()} onPress={() => { void state.perform(loadRemoval); }} /></If>
    </If>
    <If when={isDetailMode() && !s.configEditing() && !!currentProvider() && !s.editing() && isDesktop()}>
      <View style={{ gap: 20 }}>
          {/* Provider Identity Header (aligned with Electron ProvidersPage) */}
          <View class="flex-row items-center min-w-0" style={{ gap: 12 }}>
            <NativeProviderLogo providerID={text(currentProvider()?.logo) || props.entity!} size={38} />
            <View class="flex-1 min-w-0" style={{ gap: 2 }}>
              <Text style={{ fontSize: 17, fontWeight: '600', color: p().foreground, numberOfLines: 1, textOverflow: 'ellipsis' }}>
                {text(currentProvider()?.name) || props.entity}
              </Text>
              <Text style={{ fontSize: 12, color: p().mutedForeground, fontFamily: 'monospace', numberOfLines: 1, textOverflow: 'ellipsis' }}>
                {props.entity}
              </Text>
            </View>
            <Button
              testID="settings-provider-delete"
              accessibilityLabel={t(s.removalStarted() ? 'settings.voice.volcengine.retry' : 'mobile.instances.delete')}
              disabled={state.busy() || !s.removalSnapshot() || !!removalHint()}
              onPress={() => { void deleteProvider(); }}
              style={{
                ...desktopIconButtonStyle('ghost', 'md'),
                opacity: state.busy() || !s.removalSnapshot() || !!removalHint() ? 0.35 : 1,
              }}
              hoverStyle={state.busy() || !s.removalSnapshot() || !!removalHint() ? undefined : desktopIconButtonHoverStyle('ghost')}
              activeStyle={DESKTOP_BUTTON_ACTIVE_STYLE}
            >
              <Icon name={s.removalStarted() ? 'refresh' : 'delete-bin'} size={16} color={s.removalStarted() ? p().foreground : p().mutedForeground} />
            </Button>
          </View>

          {configActions()}

          {/* Models Section with inline toolbar */}
          <SettingsGroup
            label={t('settings.providers.custom.modelsCount', { count: addedCount() })}
            actions={
              <View class="flex-row items-center justify-end" style={{ gap: 6 }}>
                <View class="flex-row items-center" style={{ width: 148, height: 28, borderRadius: 7, borderWidth: 0.5, borderColor: desktopGlassDividerColor(), backgroundColor: desktopGlassInsetFill(), paddingHorizontal: 8, gap: 6 }}>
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
            }
          >
            <Each of={visibleModels().slice(0, MAX_VISIBLE_MODELS)} key={pair => pair[0]}>{(pair, index) => renderDesktopModelRow(pair, index)}</Each>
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

    <Sheet testID="settings-provider-model-sheet" open={s.editing()} closeOnSwipe={!state.busy()} closeOnEscape={!state.busy()} closeOnBackdropPress={!state.busy()} onOpenChange={e => { if (!e.open && !state.busy()) setS({ editing: false, edit: null }); }} popupStyle={settingsCanvasStyle()} detents={[.85, 1]}>
      <SettingsEditorSheetHeader title={t('settings.providers.custom.editModel')} onClose={() => { if (!state.busy()) setS({ editing: false, edit: null }); }} closeDisabled={state.busy()} actions={<SettingsConfirmButton testID="settings-provider-model-save" label={t('sidebarFilesTree.menu.save')} disabled={state.busy()} onPress={() => { void saveModel(); }} />} />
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
      </Scroll>
    </Sheet>
  </Scroll>;
}
