import { effortLabel } from './effort-label';
import { mobilePressClass } from './mobile-press-motion';
import { cleanup, computed, effect, lifecycle, platform, reduceMotion, Text, token, untracked, View, type JSX } from 'nsh';
import { Button } from 'nsh/base';
import { chatPressFeedback } from './chat-haptics';
import { NativeSheet as Sheet } from './native-sheet';
import { androidFloatingSurface } from './glass-surface';
import { getProviderModelDisplayName } from './shared/lib/modelDisplay';
import { ChatModels } from './chat-models';
import { wireModelOf, type ModelRef } from './chat-models-helpers';
import { createModelPickerSheet } from './model-picker-presentation';
import { NativeModelLogo } from './chat-identity';
import { t } from './i18n';
import { createRuntimeEvent, createScopeLane, createStore } from './kit';
import { query, sessionPath } from './runtime';
import { eventSessionID, record, text, unwrap, type ChatTarget, type Row } from './model';
import { app, captureHostOperation } from './state';
import { nativeCatalogCache } from './catalog-cache';
import { catalogHydrationRevision, persistSessionSelection, stableCatalogScope } from './catalog-persistence';
import { createNewSessionCatalog } from './new-session-selection';
import { openModelVariantMemory } from './model-variant-memory';
import { Icon } from './Icon';
import { nativeDensity } from './appearance';
import { nativeControlScale } from './native-density';

export function NativeComposerSelectionControls(props: {
  modelID: string;
  model: ModelRef; modelLabel: string; modelLoading: boolean; modelDisabled: boolean; active?: boolean;
  onOpen: (mode: 'model') => void; children?: JSX.Element;
}) {
  const android = platform.os === 'android', controlH = (android ? 26 : 44) * nativeControlScale, logo = android ? 16 : 18;
  const vSlop = { top: 5, bottom: 5 }, effort = computed(() => effortLabel(props.model.variant));
  return <View class="flex-row items-center android:min-h-9" style={{ flexShrink: 1, minWidth: 0, gap: nativeDensity().chat.actions.gap }}>
    <Button testID={props.modelID} class={`flex-row items-center gap-1 rounded-lg ${mobilePressClass('control')}`} style={{ height: controlH, maxWidth: 192, flexShrink: 1, minWidth: 0 }} hitSlop={android ? vSlop : { left: 3, right: 3 }} disabled={props.modelDisabled} accessibilityLabel={props.modelLoading ? t('common.loading') : `${props.modelLabel}${effort() ? ` ${effort()}` : ''}`} onPress={() => props.onOpen('model')}>
      <If when={props.modelLoading} else={<NativeModelLogo modelID={props.model.modelID} providerID={props.model.providerID} size={logo * nativeControlScale} />}><View class={props.active !== false && lifecycle() === 'active' && !reduceMotion() ? 'animate-spin' : undefined}><Icon name="loader-4" color={token('muted-foreground')} size={16} /></View></If>
      <Text class={props.modelLoading ? 'text-muted-foreground' : 'text-foreground'} style={{ fontSize: android ? 11 : 12, lineHeight: 16, fontWeight: '500', maxWidth: 144, minWidth: 0, flexShrink: 1, numberOfLines: 1 }}>{props.modelLabel}</Text>
      <If when={!!effort() && !props.modelLoading}><Text class="text-muted-foreground" style={{ fontSize: 11, lineHeight: 14, fontWeight: '300', maxWidth: '40%', flexShrink: 1, minWidth: 0, numberOfLines: 1, textOverflow: 'ellipsis' }}>{effort()}</Text></If>
    </Button>
    {props.children}
  </View>;
}

export function NativeComposerSelection(props: {
  target: ChatTarget; active: boolean; open: 'model' | null; onOpenChange: (v: 'model' | null) => void; onClosed?: () => void;
  /** The closed selector is leaving; follow-up work can overlap its exit. */
  onDismissing?: () => void; onSelection?: (authority: Row) => void; onModelWrite?: (pending: Promise<boolean> | undefined) => void; onOpenProviders?: () => void;
}) {
  const operations = createScopeLane({ active: () => props.active }), scope = { ...props.target };
  const [state, setState] = createStore({
    selected: {} as Row, catalog: null as ReturnType<typeof createNewSessionCatalog> | null,
    optimisticModel: null as Row | null, selectionLoading: true, ready: false,
    // A committed swipe closes the intent early; its content stays until the sheet is gone.
    leaving: null as 'model' | null,
  });
  const sheet = createModelPickerSheet(() => props.onOpenChange(null), platform.os === 'android');
  let catalogScope: string | undefined, selectionKey: string | undefined, modelWrite: Promise<boolean> | undefined, preferencesWrites = Promise.resolve();
  let openProvidersAfterClose = false, alive = true, serial = 0, page = 0, needsAuthoritySync = false;
  const shown = () => props.active ? props.open ?? state.leaving() : null;
  effect(() => { if (!sheet.native && props.open === null) sheet.reset(); });
  const current = (ticket = page) => alive && operations.current() && ticket === page && props.target.kind === scope.kind && props.target.id === scope.id && props.target.directory === scope.directory;

  function applyAuthority(authority: Row) {
    setState('selected', authority);
    if (selectionKey) {
      const m = record(authority.model), snapshot = { id: scope.id, model: { providerID: text(m.providerID), id: text(m.id), variant: text(m.variant) } };
      nativeCatalogCache.write(selectionKey, snapshot); persistSessionSelection(catalogScope, selectionKey, snapshot);
    }
    props.onSelection?.(authority);
  }

  async function load(): Promise<boolean> {
    if (!operations.current() || state.optimisticModel()) return false;
    const lane = operations.capture(), attempt = ++serial, ticket = page, valid = () => alive && lane.current() && ticket === page;
    if (!state.ready()) setState('selectionLoading', true);
    try {
      const authority = record(unwrap(await lane.request(`/api/session/${encodeURIComponent(scope.id)}?${query(scope.directory)}`)));
      if (!valid() || attempt !== serial) return false;
      if (authority.id !== props.target.id) throw new Error(t('native.feedback.operation'));
      applyAuthority(authority); setState('ready', true); return true;
    } catch { return false; }
    finally { if (valid() && attempt === serial) setState('selectionLoading', false); }
  }

  function hydrateCache(reset: boolean) {
    if (!catalogScope) return;
    state.catalog()?.syncFromCache?.();
    const cached = selectionKey ? nativeCatalogCache.peek<Row>(selectionKey) : undefined;
    if (reset) {
      setState({ optimisticModel: null, selected: cached ?? {}, ready: !!cached });
      props.onModelWrite?.(undefined); if (cached) props.onSelection?.(cached);
    } else {
      if (cached && !state.ready()) { setState({ selected: cached, ready: true, selectionLoading: false }); props.onSelection?.(cached); }
    }
  }
  effect(() => { catalogHydrationRevision(); untracked(() => hydrateCache(false)); });

  effect(() => {
    const active = props.active && operations.current();
    untracked(() => {
      if (!active && state.optimisticModel()) needsAuthoritySync = true;
      page++; serial++; state.catalog()?.dispose();
      if (!active) { props.onOpenChange(null); return; }
      const lane = operations.capture();
      const nextScope = stableCatalogScope(app.connection()) ?? JSON.stringify(lane.scope ?? [app.connection()?.id, lane.generation]);
      if (nextScope !== catalogScope) { needsAuthoritySync = false; modelWrite = undefined; preferencesWrites = Promise.resolve(); catalogScope = nextScope; selectionKey = JSON.stringify([catalogScope, scope.directory, 'session-selection', scope.id]); hydrateCache(true); }
      setState('selectionLoading', !state.ready());
      const modelCatalog = createNewSessionCatalog(scope.directory, lane.current, lane.request, catalogScope);
      setState('catalog', modelCatalog);
      // Only fetch cold metadata automatically; warm/persisted catalogs refresh via SWR when the user opens the sheet.
      if (!modelCatalog.providersReady()) void modelCatalog.load('model');
      if (!state.ready() || needsAuthoritySync) { needsAuthoritySync = false; void load(); }
    });
  });

  createRuntimeEvent({
    key: 'any', debounceMs: 120, active: () => current(),
    match: e => (!e.directory || e.directory === props.target.directory) && ((e.type === 'reconnected' && !(state.ready() && state.catalog()?.providersReady())) || (/^session\.(updated|model\.)/.test(e.type) && eventSessionID(e) === props.target.id)),
  }, events => {
    if (!current()) return;
    if (events.some(e => e.type === 'reconnected')) { if (!state.catalog()?.providersReady()) void state.catalog()?.load('model'); if (!state.ready()) void load(); }
    if (events.some(e => e.type !== 'reconnected')) void load();
  });
  cleanup(() => { alive = false; page++; serial++; state.catalog()?.dispose(); });

  const visibleSelection = () => state.optimisticModel() ? { ...state.selected(), model: state.optimisticModel() } : state.selected();
  const model = () => record(visibleSelection().model), modelID = () => text(model().id), providerID = () => text(model().providerID);
  const modelLoading = () => state.selectionLoading() || state.catalog()?.busy() !== false;

  const open = (mode: 'model') => { if (!current()) return; if (sheet.native) sheet.reset(); chatPressFeedback(); if (!state.ready() && !state.selectionLoading()) void load(); props.onOpenChange(mode); };
  function chooseModel(ref: ModelRef) {
    const modelCatalog = state.catalog(), hostOp = captureHostOperation();
    if (!current() || !state.ready() || !modelCatalog || !hostOp.current()) return;
    const next = wireModelOf(ref);
    serial++; setState({ optimisticModel: next });
    // The write starts at once; only the latest one is awaited by send and may settle the display.
    const write = hostOp.request(`${sessionPath(scope.id, 'model')}?${query(scope.directory)}`, 'POST', { model: next }).then(() => true, () => false);
    modelWrite = write; props.onModelWrite?.(write); props.onOpenChange(null);
    void write.then(ok => {
      if (!alive || modelWrite !== write) return;
      modelWrite = undefined;
      if (ok && hostOp.current()) {
        applyAuthority({ ...state.selected(), model: next });
        const memory = openModelVariantMemory(hostOp.scope ? { hostID: hostOp.scope.hostID, directory: scope.directory, sessionID: scope.id } : null);
        preferencesWrites = preferencesWrites.then(async () => { if (hostOp.current()) await Promise.all([memory.save(ref, hostOp.current), modelCatalog.persistPreference('recent', ref, hostOp.current, hostOp.request)]); }).catch(() => {});
      }
      // A failed switch falls back to the Host's selection without a notice.
      setState('optimisticModel', null); props.onModelWrite?.(undefined);
      if (current()) void load();
    });
  }
  return <NativeComposerSelectionControls modelID="chat-selection" onOpen={open}
    model={{ providerID: providerID(), modelID: modelID(), variant: text(model().variant) }} modelLabel={getProviderModelDisplayName(state.catalog()?.providers().find(p => p.id === providerID()), modelID()) || t('chat.modelControls.selectModel')}
    modelLoading={modelLoading()} modelDisabled={modelLoading()} active={props.active}>
    <Sheet detent={sheet.detent()} onDetentChange={sheet.onDetentChange} detents={[.72, .98]} open={props.open !== null && props.active} closeOnSwipe onOpenChange={e => { if (!e.open) props.onOpenChange(null); }}
      onDismissing={e => { if (e.interactive && props.open !== null) { setState('leaving', props.open); props.onOpenChange(null); } if (props.open === null) props.onDismissing?.(); }}
      onClose={() => { setState('leaving', null); if (props.open !== null) return; if (sheet.native) sheet.reset(); const openProviders = openProvidersAfterClose; openProvidersAfterClose = false; props.onClosed?.(); if (openProviders && current()) props.onOpenProviders?.(); }}
      popupClass="bg-background rounded-t-3xl" popupStyle={sheet.native ? androidFloatingSurface(token('background')) : { height: sheet.height() }} backdropClass="bg-background/50">
      <If when={shown() !== null}>
        <ChatModels target={props.target} embedded sheet={sheet} sessionSelection={{ value: visibleSelection, ready: state.ready, loading: state.selectionLoading, reload: load, choose: chooseModel, catalogScope }} onOpenProviders={props.onOpenProviders ? () => { if (!current()) return; openProvidersAfterClose = true; props.onOpenChange(null); } : undefined} onDone={() => { props.onOpenChange(null); void load(); }} />
      </If>
    </Sheet>
  </NativeComposerSelectionControls>;
}
