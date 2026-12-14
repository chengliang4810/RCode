import { cleanup, computed, Scroll, effect, host, lifecycle, signal, untracked, View, Text, type Accessor } from 'nsh';
import { Button, Terminal, type TerminalRef } from 'nsh/base';
import { Icon } from './Icon';
import { token } from './appearance-colors';
import { t } from './i18n';
import { createTerminalInputQueue } from './terminal-input';
import { runtimeScopeFrom, sameRuntimeScope } from './runtime-scope';
import { createTerminalWorkspace, terminalKeySequence, type TerminalModifier, type TerminalScope, type TerminalSnapshot, type TerminalWorkspace } from './terminal-core';
import type { TerminalPalette } from './terminal-renderer';
import type { TerminalAction } from './terminal-actions';
import { createTerminalPresentation } from './terminal-presentation';
import { discoverTerminalAction, terminalAutoDiscoverID } from './terminal-discovery';

/** Async native metadata recovery is completed before a page is allowed to create a PTY. */
export async function createNativeTerminalWorkspace(input: TerminalScope, openPreview: (scope: TerminalScope, directory: string, url: string, mode: 'preview' | 'external') => Promise<void>) {
  const scope = runtimeScopeFrom(input);
  if (!scope) throw new Error('scope_required');
  const cap = await host.call('terminal.capabilities', { expectedHost: scope });
  if (cap && typeof cap === 'object' && 'nativeTerminal' in cap && cap.nativeTerminal === false) throw new Error('terminal_unavailable');
  if (!cap || typeof cap !== 'object' || !('scope' in cap) || cap.scope !== 'native-opaque' || !('wsVersion' in cap) || cap.wsVersion !== 2 || !('durableMetadata' in cap) || cap.durableMetadata !== true) throw new Error('terminal_unavailable');
  const catalog = await host.call('terminal.catalog.read', { expectedHost: scope }), snapshot = signal<TerminalSnapshot>({ directory: '', tabs: [], invalidated: false });
  const controller = createTerminalWorkspace({
    scope, catalog, call: (n, b) => host.call(n, b), subscribe: l => host.on('terminal.event', l), changed: v => snapshot.set(v),
    persist: async v => { if (await host.call('terminal.catalog.write', { expectedHost: scope, catalog: v }) !== true) throw new Error('catalog_write_failed'); },
    probePreview: async url => await host.call('terminal.probe', { expectedHost: scope, url }) === true,
    openPreview: (dir, url, mode) => openPreview(scope, dir, url, mode),
  });
  const discover = async (directory: string, actions: readonly TerminalAction[]) => {
    if (!('actionDiscovery' in cap) || cap.actionDiscovery !== true) throw new Error('action_discovery_unavailable');
    return discoverTerminalAction({
      directory, actions, name: t('projectActions.actions.autoDiscover'),
      read: async file => { const r = await host.call('terminal.discovery.file', { expectedHost: scope, directory, file }); if (r !== null && typeof r !== 'string') throw new Error('invalid_discovery_file'); return r; },
      freePort: async () => { const r = await host.call('terminal.discovery.port', { expectedHost: scope }); if (r !== null && typeof r !== 'number') throw new Error('invalid_discovery_port'); return r; },
    });
  };
  return { controller, snapshot, discover };
}


const keys = [['esc', 'terminalView.quickKeys.escape'], ['tab', 'terminalView.quickKeys.tabAria'], ['arrow-up', 'terminalView.quickKeys.arrowUpAria'], ['arrow-left', 'terminalView.quickKeys.arrowLeftAria'], ['arrow-down', 'terminalView.quickKeys.arrowDownAria'], ['arrow-right', 'terminalView.quickKeys.arrowRightAria'], ['enter', 'terminalView.quickKeys.enterAria']] as const;

export function NativeTerminalPage(props: {
  workspace: { controller: TerminalWorkspace; snapshot: Accessor<TerminalSnapshot>; discover: (directory: string, actions: readonly TerminalAction[]) => Promise<TerminalAction | null> };
  scope: TerminalScope; directory: string; active: boolean; palette: TerminalPalette; fontFamily: string; fontSize: number; actions?: readonly TerminalAction[]; onClose: () => void;
}) {
  const { controller, snapshot } = props.workspace, scope = runtimeScopeFrom(props.scope);
  if (!scope) throw new Error('scope_required');
  const active = computed(() => props.active && lifecycle() === 'active' && sameRuntimeScope(scope, props.scope));
  const tab = () => snapshot().tabs.find(v => v.id === snapshot().activeId);
  const activeId = computed(() => active() && !snapshot().invalidated && snapshot().directory === props.directory ? snapshot().activeId : undefined);
  const liveId = computed(() => tab()?.phase === 'live' ? activeId() : undefined);
  const modifier = signal<TerminalModifier>(null), error = signal('');
  const queue = createTerminalInputQueue(controller.inputOutcome, () => !!liveId());
  let keyboard: TerminalRef | null = null;
  let generation = 0, discovering = false, disposed = false;
  effect(() => {
    const enabled = active(), directory = props.directory, actual = props.scope;
    untracked(() => {
      generation++;
      discovering = false;
      error.set('');
      controller.setActive(enabled && controller.setDirectory(directory), actual);
    });
  });
  effect(() => { liveId(); queue.reset(); modifier.set(null); });
  cleanup(() => { disposed = true; generation++; queue.reset(); controller.setActive(false); });

  function viewport(id: string) {
    const surface = signal<TerminalRef | null>(null);
    const presentation = createTerminalPresentation();
    const revision = signal(0);
    let timer: ReturnType<typeof setTimeout> | undefined;
    effect(() => {
      revision();
      const ref = surface(), current = tab();
      if (!ref || activeId() !== id || !current || timer !== undefined) return;
      const batch = presentation.next(id, current.chunks, !!liveId());
      if (!batch?.chunks.length) return;
      ref.write(batch.chunks.map(v => v.data).join(''));
      const cursor = batch.chunks.at(-1)!.id;
      presentation.acknowledge({ key: id, cursor, serial: batch.serial });
      if (cursor !== current.chunks.at(-1)?.id) timer = setTimeout(() => {
        timer = undefined;
        revision.set(revision() + 1);
      }, 0);
    });
    cleanup(() => { if (timer !== undefined) clearTimeout(timer); if (keyboard === surface()) keyboard = null; });
    return <Terminal class="flex-1" ref={ref => { keyboard = ref; surface.set(ref); }}
      fontFamily={props.fontFamily} fontSize={props.fontSize} lineHeight={Math.round(props.fontSize * 1.5)}
      style={{ backgroundColor: props.palette.background }} cursorStyle={{ backgroundColor: props.palette.cursor }}
      accessibilityLabel={t('terminalView.viewport.inputAria')} scrollback={10000}
      onData={({ data }) => { if (id === activeId()) send(data, modifier()); }}
      onResize={({ cols, rows }) => { if (id === activeId()) controller.resize({ cols, rows }); }} />;
  }

  function send(data: string, mode: TerminalModifier) {
    if (!liveId()) return;
    modifier.set(null);
    error.set(queue.push(data, mode) ? '' : 'input_backpressure');
  }
  async function discover() {
    if (discovering || !activeId()) return;
    const token = generation, directory = props.directory;
    discovering = true;
    error.set('');
    try {
      const found = await props.workspace.discover(directory, props.actions ?? []);
      if (disposed || token !== generation || !activeId() || directory !== props.directory) return;
      if (found) controller.runAction(found);
      else error.set('no_dev_server');
    } catch {
      if (!disposed && token === generation) error.set('action_discovery_failed');
    } finally {
      if (token === generation) discovering = false;
    }
  }
  const message = computed(() => error() || tab()?.error || (snapshot().persistenceError ? 'catalog_write_failed' : ''));
  return <View testID="terminal-native-route" class="flex-1 bg-background">
    <View class="flex-row items-center px-2 py-1">
      <Scroll horizontal keyboardShouldPersistTaps="always" scrollbar={false} class="flex-1" contentClass="flex-row items-center gap-1">
        <Each of={snapshot().tabs} key={item => item.id}>{(item, index) =>
          <View class="flex-row items-center">
            <Button selected={item().id === activeId()} onPress={() => controller.selectTab(item().id)}>
              <Text class="text-foreground">{item().label || t('layout.mainTab.terminal') + ' ' + (index() + 1)}</Text>
            </Button>
            <Button accessibilityLabel={t('terminalView.tabs.closeTabTitle')} onPress={() => void controller.closeTab(item().id)}><Icon name="close" size={16} color={token('muted-foreground')} /></Button>
          </View>}
        </Each>
        <Button accessibilityLabel={t('terminalView.tabs.newTabTitle')} onPress={() => controller.createTab()}><Icon name="add" size={16} /></Button>
        <If when={!!tab()?.previewUrl}><Button onPress={() => void controller.openPreview(tab()!.id)}><Text class="text-foreground">{t('terminalView.preview.open')}</Text></Button></If>
        <If when={!!message()}><Button onPress={() => { error.set(''); controller.retry(); void controller.flushPersistence(); }}><Text class="text-foreground">{t('terminalView.actions.retry')}</Text></Button></If>
        <If when={tab()?.phase === 'failed' || tab()?.phase === 'exited'}><Button onPress={() => void controller.restart()}><Text class="text-foreground">{t('terminalView.actions.hardRestart')}</Text></Button></If>
      </Scroll>
      <Button onPress={props.onClose}><Text class="text-foreground">{t('gitView.common.done')}</Text></Button>
    </View>
    <If when={!!message()}><Text class="text-destructive px-3">{t('terminalView.error.connectionFailed', { message: message() })}</Text></If>
    <Each of={activeId() ? [activeId()!] : []} key={id => id}>{id => viewport(id())}</Each>
    <View class="py-1">
      <Scroll horizontal keyboardShouldPersistTaps="always" scrollbar={false} contentClass="flex-row items-center gap-1 px-2">
        <Button selected={modifier() === 'ctrl'} onPress={() => modifier.set(modifier() === 'ctrl' ? null : 'ctrl')}><Text class="text-foreground">{t('terminalView.quickKeys.controlLabel')}</Text></Button>
        <Button selected={modifier() === 'cmd'} onPress={() => modifier.set(modifier() === 'cmd' ? null : 'cmd')}><Text class="text-foreground">⌘</Text></Button>
        <Each of={keys} key={pair => pair[0]}>{pair =>
          <Button onPress={() => { if (pair()[0] === 'enter') keyboard?.clearInput(); send(terminalKeySequence(pair()[0], modifier()), null); }}>
            <Text class="text-foreground">{t(pair()[1])}</Text>
          </Button>}
        </Each>
        <Button testID={terminalAutoDiscoverID} onPress={() => void discover()}><Text class="text-foreground">{t('projectActions.actions.autoDiscover')}</Text></Button>
        <Each of={props.actions ?? []} key={action => action.id}>{action =>
          <Button onPress={() => controller.runAction(action())}><Text class="text-foreground">{action().name}</Text></Button>}
        </Each>
        <If when={!!tab()?.actionStatus}><Button onPress={() => void controller.stopAction(tab()!.id)}><Text class="text-foreground">{t('projectActions.actions.stopNamedAria', { name: tab()?.label ?? t('layout.mainTab.terminal') })}</Text></Button></If>
      </Scroll>
    </View>
  </View>;
}

