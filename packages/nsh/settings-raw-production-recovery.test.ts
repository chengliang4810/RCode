import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';
import ts from 'typescript';
import { expect, it, vi } from 'vitest';
import * as scopeCore from './runtime-scope';
import * as protocol from './settings-protocol';
import * as aboutCore from './settings-about-core';
import * as diagnostics from './settings-about-diagnostics';
import * as model from './model';
import { nativeLayoutDensity } from './native-density';

const root = path.dirname(fileURLToPath(import.meta.url));
const flush = async () => { for (let index = 0; index < 150; index++) await Promise.resolve(); };
type Node = { props: Record<string, unknown>; children: unknown[] };

/** Actual page/lifetime/raw binder/state factory with inert JSX and strict synthetic
 * Native ports. No NSH engine, network, Keychain, UIKit or real OAuth is invoked. */
function fixture() {
  let observer: (() => void) | null = null;
  const pending = new Set<() => void>();
  const sources: Array<() => unknown> = [];
  const signal = <T>(initial: T) => {
    let value = initial; const subscribers = new Set<() => void>();
    const source = Object.assign(() => { if (observer) subscribers.add(observer); return value; }, {
      set(next: T) { if (Object.is(next, value)) return; value = next; for (const run of subscribers) { if (pending.has(run)) continue; pending.add(run); queueMicrotask(() => { pending.delete(run); run(); }); } },
    });
    sources.push(source); return source;
  };
  const effect = (work: () => void) => {
    let dispose: (() => void) | undefined;
    const run = () => { dispose?.(); const previous = observer; observer = run; try { dispose = work() as unknown as (() => void) | undefined; } finally { observer = previous; } };
    run();
  };
  const untracked = <T>(work: () => T) => { const previous = observer; observer = null; try { return work(); } finally { observer = previous; } };
  const cleanup: Array<() => void> = [];
  const foreground = signal(true), ready = signal(true), generation = signal(1), active = signal(true);
  const connection = signal({ id: 'synthetic-A', url: 'https://synthetic.invalid', authorizationID: 'synthetic-auth' });
  const scope = signal<scopeCore.RuntimeScope | null>({ hostID: 'synthetic-A', lease: 'synthetic-lease' });
  const calls: Array<{ name: string; input: Record<string, unknown> }> = [];
  let response: ((path: string, method: string) => Promise<unknown>) | null = null;
  let diagnosticEnabled = false, appendWait: Promise<unknown> | null = null;
  const native = async (name: string, input: Record<string, unknown> = {}): Promise<unknown> => {
    calls.push({ name, input });
    if (name === 'runtime.request') {
      expect(Object.keys(input).sort()).toEqual(['expectedHost', 'method', 'path', ...(input.body === undefined ? [] : ['body'])].sort());
      expect(input.expectedHost).toEqual(scope());
      if (response) return response(String(input.path), String(input.method));
      const body = input.path === '/api/system/info' ? { gcodeVersion: '2.3.0' }
        : (() => { throw new Error('Unexpected request ' + input.path); })();
      return { status: 200, body };
    }
    if (name === 'native.clientMetadata') return { schemaVersion: 1, version: '2.3.0', build: '1', updates: { status: 'unsupported' } };
    if (name === 'native.diagnostics.status') return { schemaVersion: 2, mode: 'event-recorder', enabled: diagnosticEnabled, recordingLease: diagnosticEnabled ? 'synthetic-recorder' : null };
    if (name === 'native.diagnostics.setEnabled') {
      expect(Object.keys(input)).toEqual(['enabled']); expect(typeof input.enabled).toBe('boolean'); diagnosticEnabled = input.enabled as boolean;
      return { schemaVersion: 2, mode: 'event-recorder', enabled: diagnosticEnabled, recordingLease: diagnosticEnabled ? 'synthetic-recorder' : null };
    }
    if (name === 'native.diagnostics.append') {
      expect(Object.keys(input).sort()).toEqual(['hostID', 'lease', 'events', 'dropped'].sort());
      expect(input.hostID).toBe('synthetic-A'); expect(input.lease).toBe('synthetic-recorder');
      return appendWait ? await appendWait : { accepted: true };
    }
    if (name === 'native.diagnostics.export') return { outcome: 'shared', eventCount: 1 };
    throw new Error('Unexpected Native ' + name);
  };
  const openUrl = vi.fn(async () => ({ opened: true }));
  const answer = vi.fn(async (): Promise<{ action: string }> => ({ action: 'cancel' }));
  const modules: Record<string, unknown> = {
    './appearance': { nativeDensity: () => nativeLayoutDensity(), nativeChatTextStyle: () => ({ fontFamily: '', fontSize: 13 }), nativeAppearance: { current: () => null } },
    './desktop-theme': { DESKTOP_BUTTON_ACTIVE_STYLE: {}, desktopButtonHoverStyle: () => ({}), desktopButtonStyle: () => ({}), desktopColorWithAlpha: (c: string) => c, desktopGlassDividerColor: () => '#0000001a', desktopGlassSegmentThumbStyle: () => ({}), desktopGlassSegmentTrackStyle: () => ({}), desktopIconButtonHoverStyle: () => ({}), desktopIconButtonStyle: () => ({}), desktopPalette: () => ({ dark: false, foreground: '#000', muted: '#666', error: '#f00', success: '#0f0', primary: '#00f', accent: '#eee', background: '#fff' }) },
    nsh: { signal, effect, untracked, platform: { os: 'ios', desktop: false }, colorScheme: () => 'light', token: () => '#000000ff', computed: <T>(work: (previous: T | undefined) => T) => { let previous: T | undefined; return () => (previous = work(previous)); }, safeArea: () => ({ top: 0, right: 0, bottom: 0, left: 0 }), reduceMotion: () => false, cleanup: (work: () => void) => cleanup.push(work), lifecycle: () => foreground() ? 'active' : 'inactive', host: { available: () => true, call: native }, openUrl, Scroll: 'Scroll', Text: 'Text', View: 'View', Image: 'Image' },
    'nsh/base': { ...Object.fromEntries(['Button', 'Input', 'Select', 'Switch', 'Progress'].map(key => [key, key])), AlertDialog: { show: answer } },
    './confirm-dialog': { showNativeConfirm: answer },
    './native-select': { NativeSelect: 'NativeSelect' },
    './native-sheet': { NativeSheet: 'NativeSheet' },
    './native-switch': { NativeSwitch: 'Switch' },
    './i18n': { t: (key: string) => key }, './Icon': { Icon: 'Icon' }, './branding': { GCodeMark: 'GCodeMark' }, './settings-protocol': protocol,
    './navigation-actions': { navigationIconActionClass: () => '' }, './error-notice': { NativeToast: 'NativeToast' },
    './navigation-inset': { androidNavigationHeaderTopInset: () => 0 },
    './runtime-scope': scopeCore, './model': model,
    './settings-about-core': aboutCore, './settings-about-diagnostics': diagnostics,
    './settings-target': { SettingsTarget: 'SettingsTarget' }, './settings-search-core': { createSettingsTargetNavigation: () => ({ reveal() {}, onScroll() {} }) },
    // The client-update flow has its own tests; these pages only need its inert idle surface.
    'nsh/updater': { runningPackage: () => null, shellInfo: () => null },
    './settings-about-update-view': { AboutAction: 'AboutAction' },
    './settings-client-update': { createSettingsClientUpdate: () => ({ phase: () => 'idle', status: () => '', offer: () => null, actionLabel: () => 'check', showUnsupported: () => false,
      channel: () => null, busy: () => false, changeChannel: async () => {}, pressUpdate: async () => {}, dialog: () => null }) },
  };
  function evaluate<T>(filename: string): T {
    const exports = {};
    const output = ts.transpileModule(readFileSync(path.join(root, filename), 'utf8'), { fileName: filename,
      compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2023, jsx: ts.JsxEmit.React, jsxFactory: 'jsx', jsxFragmentFactory: 'Fragment' } }).outputText;
    vm.runInNewContext(output, { exports, jsx: (_type: unknown, props: Node['props'], ...children: unknown[]) => ({ props: props ?? {}, children }), If: 'If', Each: 'Each', Fragment: 'Fragment',
      setTimeout, clearTimeout, require: (id: string) => { if (!(id in modules)) throw new Error('Unexpected module ' + id); return modules[id]; } });
    return exports as T;
  }
  const runtime = evaluate<typeof import('./runtime')>('runtime.ts'); modules['./runtime'] = runtime;
  const syntax = ts.createSourceFile('state.ts', readFileSync(path.join(root, 'state.ts'), 'utf8'), ts.ScriptTarget.ES2023, true);
  const declaration = syntax.statements.find(node => ts.isFunctionDeclaration(node) && node.name?.text === 'captureHostOperation');
  if (!declaration) throw new Error('Missing production captureHostOperation');
  const exports: { captureHostOperation?: typeof import('./state').captureHostOperation } = {};
  const context = vm.createContext({ exports, ...scopeCore, bindRequest: runtime.bindRequest, runtimeReady: ready, switching: false,
    lifecycle: () => foreground() ? 'active' : 'inactive', app: { connection, runtimeScope: scope } });
  Object.defineProperty(context, 'generation', { get: generation });
  vm.runInContext(ts.transpileModule(declaration.getText(syntax), { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2023 } }).outputText, context);
  modules['./state'] = { captureHostOperation: exports.captureHostOperation, captureHostRequest: () => runtime.bindRequest(scope()), epoch: generation, app: { connection, runtimeScope: scope } };
  const loadKit = (mods: Record<string, unknown>) => {
    const nshMod = { batch: (fn: () => void) => fn(), computed: (fn: (prev?: unknown) => unknown) => { let v: unknown; return () => (v = fn(v)); }, host: { on: () => () => {} }, Storage: { getItem: async () => null, setItem: async () => {}, removeItem: async () => {} }, ...(mods.nsh as object) };
    const kitMods: Record<string, unknown> = { nsh: nshMod, '../confirm-dialog': mods['./confirm-dialog'] ?? { showNativeConfirm: async () => ({ action: 'cancel' }) }, '../state': mods['./state'], '../settings-protocol': mods['./settings-protocol'], '../model': mods['./model'] ?? {}, '../runtime-scope': mods['./runtime-scope'] ?? {}, '../runtime': mods['./runtime'] ?? { observeRemoteEvents: () => () => {} } };
    const run = (rel: string) => {
      const out = ts.transpileModule(readFileSync(path.join(root, 'kit', rel), 'utf8'), { fileName: rel, compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2023 } }).outputText;
      const exp: Record<string, unknown> = {};
      vm.runInNewContext(out, { exports: exp, setTimeout, clearTimeout, setInterval, clearInterval, AbortController, require: (id: string) => { if (id in kitMods) return kitMods[id]; throw new Error('Unexpected kit dep: ' + id); } });
      return exp;
    };
    for (const name of ['store', 'scope', 'primitives', 'query', 'form']) kitMods[`./${name}`] = run(`${name}.ts`);
    return run('index.ts');
  };
  modules['./kit'] = loadKit(modules);
  modules['./appearance-colors'] = modules.nsh;
  modules['./glass-surface'] = { hasMacGlass: () => false };
  modules['./settings-controls'] = evaluate('settings-controls.tsx');
  const props = { get active() { return active(); } };
  const tree = evaluate<typeof import('./settings-about')>('settings-about.tsx').SettingsAbout(props);
  const nodes = (value: unknown): Node[] => {
    if (Array.isArray(value)) return value.flatMap(nodes);
    if (!value || typeof value !== 'object' || !('props' in value)) return [];
    const node = value as Node;
    return [node, ...nodes(node.props.actions), ...nodes(node.props.footer), ...node.children.flatMap(nodes)];
  };
  return { calls, scope, generation, connection, foreground, ready, active, native,
    setAppendWait: (next: Promise<unknown>) => { appendWait = next; },
    setResponse: (next: typeof response) => { response = next; },
    press(id: string) {
      const node = nodes(tree).find(item => item.props.testID === id); if (!node) throw new Error('Missing action ' + id); ((node.props.onPress ?? node.props.onScrollDragEnd) as (event: { offset: { y: number } }) => void)({ offset: { y: -75 } }); },
    change(id: string, value: boolean) { const node = nodes(tree).find(item => item.props.testID === id); if (!node) throw new Error('Missing control ' + id); (node.props.onChange as (value: boolean) => void)(value); },
    state: () => sources.map(source => source()).find(value => value && typeof value === 'object' && 'diagnostics' in value),
    suspend() { foreground.set(false); ready.set(false); generation.set(generation() + 1); scope.set(null); },
    resume() { foreground.set(true); ready.set(true); scope.set({ hostID: 'synthetic-A', lease: 'synthetic-lease' }); },
    dispose() { cleanup.forEach(work => work()); },
  };
}

it(`about: actual mounted page resumes only after confirmed snapshot, including repeated lease; A-B-A remains retired`, async () => {
  const f = fixture(); await flush(); const state = f.state(); expect(state).toBeTruthy();
  f.calls.length = 0; f.suspend(); await flush(); f.foreground.set(true); await flush(); expect(f.calls.filter(call => call.name === 'runtime.request')).toHaveLength(0);
  f.resume(); await flush(); expect(f.calls.some(call => call.name === 'runtime.request')).toBe(true);
  expect(f.calls.filter(call => call.name === 'runtime.request').every(call => call.input.method === 'GET')).toBe(true);
  // About also re-reads device-local client metadata and diagnostics; only Host requests are lane-scoped.
  const hostRequests = () => f.calls.filter(call => call.name === 'runtime.request').length;
  const reads = hostRequests();
  f.connection.set({ id: 'synthetic-B', url: 'https://other.invalid', authorizationID: 'synthetic-B-auth' }); await flush();
  f.connection.set({ id: 'synthetic-A', url: 'https://synthetic.invalid', authorizationID: 'synthetic-auth' }); f.generation.set(f.generation() + 1); await flush();
  f.press('about-scroll'); await flush();
  expect(hostRequests()).toBe(reads); f.dispose();
});

it('actual page old raw response cannot adopt data or release the foreground read flight', async () => {
  const f = fixture(); await flush();
  let oldResolve!: (value: unknown) => void, nextResolve!: (value: unknown) => void;
  f.setResponse(() => new Promise(resolve => { oldResolve = resolve; })); f.press('about-scroll'); await flush();
  f.suspend(); await flush(); f.setResponse(() => new Promise(resolve => { nextResolve = resolve; })); f.resume(); await flush();
  oldResolve({ status: 200, body: { gcodeVersion: '1.0.0' } }); await flush();
  expect(f.state()).toMatchObject({ host: { refreshing: true, value: { version: '2.3.0' } } });
  nextResolve({ status: 200, body: { gcodeVersion: '2.3.0' } }); await flush();
  expect(f.state()).toMatchObject({ host: { refreshing: false, value: { version: '2.3.0' } } }); f.dispose();
});

it('cover and return with the same Host operation still retire the old controller flight', async () => {
  const f = fixture(); await flush();
  let finish!: (value: unknown) => void;
  f.setResponse(() => new Promise(resolve => { finish = resolve; })); f.press('about-scroll'); await flush();
  f.active.set(false); await flush(); f.setResponse(null); f.active.set(true); await flush();
  const adopted = f.state(); finish({ status: 200, body: { gcodeVersion: '1.0.0' } }); await flush();
  expect(f.state()).toBe(adopted); expect(f.state()).toMatchObject({ host: { refreshing: false, value: { version: '2.3.0' } } }); f.dispose();
});

it('About export waiting on actual root flush cannot dispatch Native export after lane replacement', async () => {
  const f = fixture(); await flush();
  const scope = () => f.scope() ? { hostID: f.scope()!.hostID, generation: f.generation() } : null;
  const root = diagnostics.createAboutDiagnosticsRoot({ call: f.native, scope });
  try {
    await root.refresh(); f.change('about-diagnostics-toggle', true); await flush();
    expect(f.state()).toMatchObject({ diagnostics: { value: { enabled: true } } });
    let finish!: (value: unknown) => void;
    f.setAppendWait(new Promise(resolve => { finish = resolve; }));
    root.onEvent({ key: 'global', type: 'session.status', body: { sessionID: 'synthetic-session' } }, scope()!);
    const flushing = root.flush(); await flush();
    expect(f.calls.filter(call => call.name === 'native.diagnostics.append')).toHaveLength(1);
    f.press('about-export'); await flush(); expect(f.state()).toMatchObject({ exporting: true });
    f.suspend(); await flush(); f.resume(); await flush(); const adopted = f.state();
    expect(adopted).toMatchObject({ exporting: false }); finish({ accepted: true }); await flushing; await flush();
    expect(f.calls.filter(call => call.name === 'native.diagnostics.export')).toEqual([]);
    expect(f.state()).toBe(adopted);
  } finally { root.dispose(); f.dispose(); }
});
