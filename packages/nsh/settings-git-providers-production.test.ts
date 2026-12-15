import * as providerOrder from './provider-order';
import * as touch from './projects-order-touch';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';
import ts from 'typescript';
import { expect, it } from 'vitest';
import * as protocol from './settings-protocol';
import * as model from './model';
import * as custom from './shared/contracts/custom-provider-protocol';
import * as removal from './settings-provider-removal';
import * as providerConfig from './settings-provider-config';
import * as modelDraft from './settings-model-draft';
import { nativeLayoutDensity } from './native-density';
import { getDefaultTheme } from './shared/lib/theme/themes';

const root = path.dirname(fileURLToPath(import.meta.url));
const flush = async () => { for (let i = 0; i < 100; i++) await Promise.resolve(); };
type Node = { type: string | ((props: Record<string, any>) => Node); props: Record<string, any>; children: any[] };
// Inert native boundary; evaluate production JSX attributes lazily as NSH does.
function fixture(options?: { desktop?: boolean; local?: boolean }) {
  let observer: (() => void) | null = null;
  const pending = new Set<() => void>();
  function signal<T>(initial: T) {
    let value = initial; const subscribers = new Set<() => void>();
    return Object.assign(() => { if (observer) subscribers.add(observer); return value; }, { set(next: T) {
      if (Object.is(next, value)) return; value = next;
      for (const run of subscribers) if (!pending.has(run)) { pending.add(run); queueMicrotask(() => { pending.delete(run); run(); }); }
    } });
  }
  const effect = (work: () => void) => { const run = () => { const prior = observer; observer = run; try { work(); } finally { observer = prior; } }; run(); };
  const untracked = <T>(work: () => T) => { const prior = observer; observer = null; try { return work(); } finally { observer = prior; } };
  const active = signal(true), generation = signal(1), foreground = signal(true);
  const connection = signal({ id: 'synthetic', url: 'https://synthetic.invalid', authorizationID: 'synthetic' });
  let providers: model.Row[] = [], preferences: model.Row = {};
  const calls: Array<{ path: string; method: string; body: any }> = [];
  let respond: ((path: string, method: string, body: any) => Promise<unknown>) | null = null;
  const request = async (path: string, method = 'GET', body?: unknown): Promise<unknown> => {
    calls.push({ path, method, body });
    if (respond) { const result = await respond(path, method, body); if (result !== undefined) return result; }
    if (path === '/api/config/settings') { if (method === 'PUT') preferences = { ...preferences, ...body as object }; return preferences; }
    if (path.startsWith('/api/config/catalog/providers')) return { schemaVersion: 1, providers };
    if (path === '/api/config/providers/sources' && method === 'GET') return Object.fromEntries(providers.map(row => [
      row.id, { origin: 'user', auth: { exists: false, type: null }, user: { exists: true, path: 'models.json' },
        files: [{ scope: 'user', path: 'models.json' }] },
    ]));
    if (path === '/api/config/providers/custom') { const b = body as any; providers = [...providers, { ...b.config, id: b.providerId || 'generated' }]; return { providerId: b.providerId || 'generated' }; }
    throw new Error('Unexpected synthetic route: ' + path);
  };
  const captureHostOperation = () => { const captured = generation(); return { generation: captured, scope: { hostID: options?.local ? 'local' : 'synthetic', lease: String(captured) }, current: () => captured === generation() && foreground(), request }; };
  const modules: Record<string, unknown> = {
    './appearance': { nativeDensity: () => nativeLayoutDensity(), nativeAppearance: { current: () => null } },
    './shared/lib/theme/themes': { getDefaultTheme },
    nsh: { signal, effect, untracked, windowSize: () => ({ width: 900, height: 700 }), cleanup() {}, Keyboard: { dismiss() {} }, colorScheme: () => 'light', token: () => 'synthetic-color', lifecycle: () => foreground() ? 'active' : 'inactive', platform: { os: options?.desktop ? 'macos' : 'ios', desktop: options?.desktop === true }, List: 'List', Scroll: 'Scroll', Text: 'Text', View: 'View' },
    'nsh/base': { Button: 'Button', Popover: (props: Node['props']) => [
      { ...props.trigger, props: { ...props.trigger.props, onPress: () => props.onOpenChange({ open: !props.open }) } },
      ...(props.open ? props.children : []),
    ], Input: 'Input', Switch: 'Switch', AlertDialog: { show: async () => ({ action: 'delete' }) } },
    './confirm-dialog': { showNativeConfirm: async () => ({ action: 'delete' }) },
    './native-action-menu': { NativeActionMenuButton: 'Menu' },
    './native-select': { NativeSelect: 'Select' }, './native-switch': { NativeSwitch: 'Switch' }, './native-sheet': { NativeSheet: 'Sheet' },
    './i18n': { t: (key: string) => key, effectiveLocale: () => 'en' }, './model': model, './settings-protocol': protocol,
    './state': { captureHostOperation, captureHostRequest: () => request, epoch: generation, app: { connection, runtimeScope: () => null } },
    './Icon': { Icon: 'Icon' },
    './navigation-actions': { navigationIconActionClass: () => '' }, './error-notice': { NativeToast: 'NativeToast' },
    './navigation-inset': { androidNavigationHeaderTopInset: () => 0 },
    './settings-search-core': { createSettingsTargetNavigation: () => ({ onScroll() {}, reveal() {} }) },
    './shared/contracts/custom-provider-protocol': custom, './settings-provider-removal': removal,
    './provider-order': providerOrder, './projects-order-touch': touch,
    './settings-model-draft': modelDraft, './settings-provider-config': providerConfig, './settings-provider-file': { saveProviderFile: async () => 'cancelled' },
    './provider-logo': { NativeProviderLogo: 'NativeProviderLogo', providerLogoIDs: ['openai', 'deepseek'] },
    './chat-identity': { NativeModelLogo: 'NativeModelLogo' },
    './desktop-theme': {
      DESKTOP_BUTTON_ACTIVE_STYLE: {}, desktopButtonHoverStyle: () => ({}), desktopButtonStyle: () => ({}),
      desktopColorWithAlpha: (c: string) => c, desktopGlassActiveFill: () => 'transparent',
      desktopGlassDividerColor: () => 'transparent', desktopGlassHoverFill: () => 'transparent',
      desktopGlassInsetFill: () => 'transparent', desktopGlassSegmentThumbStyle: () => ({}),
      desktopGlassSegmentTrackStyle: () => ({}), desktopIconButtonHoverStyle: () => ({}),
      desktopIconButtonStyle: () => ({}), desktopPalette: () => ({ dark: false, foreground: '#000', mutedForeground: '#666', border: '#ccc', error: '#f00', success: '#0a0' }),
    },
  };
  function evaluate(filename: string): any {
    const output = ts.transpileModule(readFileSync(path.join(root, filename), 'utf8'), { fileName: filename,
      compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2023, jsx: ts.JsxEmit.React, jsxFactory: 'jsx', jsxFragmentFactory: 'Fragment' },
      transformers: { after: [context => source => {
        const visit: ts.Visitor = node => {
          if (ts.isCallExpression(node) && ts.isIdentifier(node.expression) && node.expression.text === 'jsx') {
            const args = node.arguments.map(arg => ts.visitNode(arg, visit) as ts.Expression);
            if (args[1] && ts.isObjectLiteralExpression(args[1])) args[1] = ts.factory.updateObjectLiteralExpression(args[1], args[1].properties.map(prop => ts.isPropertyAssignment(prop)
              ? ts.factory.createGetAccessorDeclaration(undefined, prop.name, [], undefined, ts.factory.createBlock([ts.factory.createReturnStatement(prop.initializer)])) : prop));
            return ts.factory.updateCallExpression(node, node.expression, node.typeArguments, args);
          }
          return ts.visitEachChild(node, visit, context);
        }; return ts.visitNode(source, visit) as ts.SourceFile;
      }] },
    }).outputText;
    const exports = {};
    vm.runInNewContext(output, { exports, jsx: (type: Node['type'], props: Node['props'], ...children: any[]) => ({ type, props: props || {}, children }), If: 'If', Each: 'Each', Fragment: 'Fragment', require: (id: string) => { if (!(id in modules)) throw new Error('Unexpected import ' + id); return modules[id]; } });
    return exports;
  }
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
  const controls = evaluate('settings-controls.tsx');
  for (const name of ['SettingsInput', 'SettingsChoice', 'SettingsToggle', 'SettingsGroup', 'SettingsFeedback', 'SettingsActionHeader', 'SettingsField', 'SettingsRow', 'SettingsFormField', 'SettingsSelect', 'SettingsTextInput', 'SettingsToggleRow', 'SettingsSwitch']) controls[name] = name;
  controls.SettingsInputRow = (props: Node['props']) => ({ type: 'SettingsRow', props, children: [{ type: 'SettingsTextInput', props: Object.create(props, { accessibilityLabel: { get: () => props.accessibilityLabel ?? props.label } }), children: [] }] });
  controls.SettingsSelectRow = (props: Node['props']) => ({ type: 'SettingsRow', props, children: [{ type: 'SettingsSelect', props: Object.create(props, { label: { get: () => props.selectLabel ?? props.label } }), children: [] }] });
  modules['./settings-controls'] = controls;
  modules['./settings-provider-icons'] = evaluate('settings-provider-icons.tsx');
  modules['./settings-provider-discovery'] = evaluate('settings-provider-discovery.tsx');
  const Page = evaluate('settings-providers.tsx').SettingsProviders;
  const pages: Node[] = [], backs: string[] = [], opened: model.Row[] = [];
  const open = (route: model.Row = {}) => {
    const tree = Page({ ...route, get active() { return active(); }, onBack: () => backs.push('back'), onOpen(route: model.Row) { opened.push(route); } });
    pages.push(tree);
    return tree;
  };
  function nodes(value: any): Node[] {
    if (Array.isArray(value)) return value.flatMap(nodes);
    if (!value || typeof value !== 'object' || !('props' in value)) return [];
    if (value.type === 'If' && !value.props.when) return nodes(value.props.else);
    if (value.type === 'List') return value.props.each.flatMap((item: unknown) => nodes(value.children[0](() => item)));
    if (value.type === 'Each') return value.props.of.flatMap((item: unknown, index: number) => nodes(value.children[0](() => item, () => index)));
    if (typeof value.type === 'function') return nodes(value.type(Object.create(value.props, { children: { value: value.children } })));
    return [value, ...nodes(value.props.actions), ...value.children.flatMap(nodes)];
  }
  const find = (tree: Node, id: string) => { const node = nodes(tree).find(item => item.props.testID === id); if (!node) throw new Error('Missing production control ' + id); return node; };
  return { open, opened, active, generation, foreground, connection, calls, backs, find, nodes, setResponse: (next: typeof respond) => { respond = next; },
    setPreferences: (next: model.Row) => { preferences = next; },
    setProviders: (next: model.Row[]) => { providers = next; },
    press: (tree: Node, id: string) => find(tree, id).props.onPress(), change: (tree: Node, id: string, value: unknown) => find(tree, id).props.onChange(value),
  };
}

it('Provider model sheet guards every native dismissal channel while save is pending', async () => {
  const f = fixture({ desktop: true }); f.setProviders([{ id: 'fixture', name: 'Fixture', models: { coder: { name: 'Coder', capabilities: { toolcall: true, reasoning: true, input: { text: true, image: true } }, limit: { context: 32000, output: 4000 } } } }]);
  const page = f.open({ entity: 'fixture' }); await flush();
  f.press(page, 'settings-provider-edit-coder');
  let finish!: (value: unknown) => void; f.setResponse(async () => new Promise(resolve => { finish = resolve; }));
  f.press(page, 'settings-provider-model-save'); await flush();
  const sheet = f.find(page, 'settings-provider-model-sheet');
  expect(sheet.props.closeOnSwipe).toBe(false); expect(sheet.props.closeOnEscape).toBe(false); expect(sheet.props.closeOnBackdropPress).toBe(false);
  sheet.props.onOpenChange({ open: false }); expect(sheet.props.open).toBe(true);
  finish({}); await flush();
});

it('Provider model rows expose real catalog capabilities and bulk add preserves other providers', async () => {
  const f = fixture({ desktop: true }); f.setProviders([{ id: 'fixture', name: 'Fixture', models: { coder: { name: 'Coder', capabilities: { toolcall: true, reasoning: true, input: { image: true } }, limit: { context: 32000, output: 4000 } } } }]);
  f.setPreferences({ hiddenModels: [{ providerID: 'fixture', modelID: 'coder' }, { providerID: 'other', modelID: 'keep' }] });
  const page = f.open({ entity: 'fixture' }); await flush();
  const pageNodes = f.nodes(page);
  const texts = pageNodes.flatMap(node => node.children).filter(value => typeof value === 'string').join('\n');
  for (const key of ['toolCalling', 'reasoning', 'imageInput']) {
    expect(pageNodes.some(node => node.props.accessibilityLabel === 'settings.providers.page.models.capability.' + key)).toBe(true);
  }
  expect(texts).toContain('32K'); expect(texts).toContain('4K');
  f.press(page, 'settings-provider-add-all'); await flush();
  expect(f.calls.find(call => call.method === 'PUT')?.body).toEqual({ hiddenModels: [{ providerID: 'other', modelID: 'keep' }] });
});

it('Provider create ACK publishes catalog revision and repeated Done never repeats POST', async () => {
  const f = fixture({ desktop: true }), parent = f.open(), page = f.open({ create: true }); await flush();
  f.change(page, 'settings-provider-name', 'Created'); f.change(page, 'settings-provider-url', 'https://provider.example.invalid/v1');
  f.press(page, 'settings-provider-add-model'); f.change(page, 'settings-provider-model-id', 'coder'); f.press(page, 'settings-provider-model-save'); await flush();
  f.press(page, 'settings-provider-save'); await flush();
  expect(f.nodes(parent).some(node => node.props.label === 'Created' || node.children.includes('Created'))).toBe(true);
  f.press(page, 'settings-provider-save'); await flush(); expect(f.calls.filter(call => call.path === '/api/config/providers/custom' && call.method === 'POST')).toHaveLength(1);
});

it('Provider unknown create adopts only its stable ID on restored GET, never replays POST', async () => {
  const f = fixture({ desktop: true }), page = f.open({ create: true }); await flush();
  f.change(page, 'settings-provider-name', 'Created'); f.change(page, 'settings-provider-url', 'https://provider.example.invalid/v1');
  f.press(page, 'settings-provider-add-model'); f.change(page, 'settings-provider-model-id', 'coder'); f.press(page, 'settings-provider-model-save'); await flush();
  let saved: any;
  f.setResponse(async (_path, method, body) => { if (method === 'POST') { saved = { ...body.config, id: body.providerId }; throw new Error('Lost create ACK'); } throw new Error('Read failed'); });
  f.press(page, 'settings-provider-save'); await flush(); f.setProviders([saved]); f.setResponse(null); f.generation.set(2); await flush();
  f.press(page, 'settings-provider-save'); await flush(); expect(f.backs).toHaveLength(1);
  expect(f.calls.filter(call => call.path === '/api/config/providers/custom' && call.method === 'POST')).toHaveLength(1);
});

it('Provider catalog model edits retain unknown submission; retry reads, never sends a second PUT', async () => {
  const f = fixture({ desktop: true }); const original = { id: 'fixture', name: 'Fixture', models: { coder: { name: 'Coder', capabilities: { toolcall: true, input: { text: true } } } } };
  f.setProviders([original]); const page = f.open({ entity: 'fixture' }); await flush();
  f.press(page, 'settings-provider-edit-coder'); f.change(page, 'settings-model-name', 'Edited');
  f.setResponse(async (_path, method) => { if (method === 'PUT') throw new Error('Lost model ACK'); throw new Error('Failed read'); });
  f.press(page, 'settings-provider-model-save'); await flush(); f.press(page, 'settings-provider-model-save'); await flush();
  expect(f.calls.filter(call => call.method === 'PUT')).toHaveLength(1);
  f.setProviders([{ ...original, models: { coder: { ...original.models.coder, name: 'Edited' } } }]); f.setResponse(null); f.generation.set(2); await flush();
  expect(f.find(page, 'settings-provider-model-sheet').props.open).toBe(false);
});

it('Provider retained parent queues revision refresh behind an old read and refreshes again on returning to top', async () => {
  const f = fixture({ desktop: true }); let release!: (value: unknown) => void; let first = true;
  f.setResponse(async resource => {
    if (first && resource.startsWith('/api/config/catalog/providers')) { first = false; return new Promise(resolve => { release = resolve; }); }
  });
  const parent = f.open(); await flush();
  const page = f.open({ create: true }); await flush(); f.change(page, 'settings-provider-name', 'Created'); f.change(page, 'settings-provider-url', 'https://provider.example.invalid/v1');
  f.press(page, 'settings-provider-add-model'); f.change(page, 'settings-provider-model-id', 'coder'); f.press(page, 'settings-provider-model-save'); await flush(); f.press(page, 'settings-provider-save');
  await flush(); release({ schemaVersion: 1, providers: [] }); await flush();
  expect(f.nodes(parent).some(node => node.props.label === 'Created' || node.children.includes('Created'))).toBe(true);
  f.active.set(false); await flush(); const before = f.calls.length; f.active.set(true); await flush(); expect(f.calls.length).toBeGreaterThan(before);
});

it('unknown model visibility PUT retries only GET even when user requests the opposite action', async () => {
  const f = fixture({ desktop: true }); f.setProviders([{ id: 'fixture', models: { coder: { name: 'Coder' } } }]);
  const page = f.open({ entity: 'fixture' }); await flush();
  f.setResponse(async (resource, method, body) => { if (resource === '/api/config/settings' && method === 'PUT') { f.setPreferences(body); throw new Error('Lost visibility ACK'); } });
  f.press(page, 'settings-provider-toggle-coder'); await flush(); f.press(page, 'settings-provider-add-all'); await flush();
  expect(f.calls.filter(call => call.method === 'PUT')).toHaveLength(1);
});

it('acknowledged model edit waits for matching catalog, preserves the submission through stale reads and retries GET only', async () => {
  const f = fixture({ desktop: true }); const original = { id: 'fixture', models: { coder: { name: 'Coder', capabilities: { toolcall: true, input: { text: true } } } } };
  f.setProviders([original]); const page = f.open({ entity: 'fixture' }); await flush();
  f.press(page, 'settings-provider-edit-coder'); f.change(page, 'settings-model-name', 'Edited');
  f.setResponse(async (_resource, method) => method === 'PUT' ? { providerId: 'fixture', modelId: 'coder' } : undefined);
  f.press(page, 'settings-provider-model-save'); await flush(); expect(f.find(page, 'settings-provider-model-sheet').props.open).toBe(true);
  f.change(page, 'settings-model-name', 'Must not replace submission');
  expect(f.find(page, 'settings-model-name').props.value).toBe('Edited');
  f.setProviders([{ ...original, models: { coder: { ...original.models.coder, name: 'Edited' } } }]);
  f.press(page, 'settings-provider-model-save'); await flush(); expect(f.find(page, 'settings-provider-model-sheet').props.open).toBe(false);
  expect(f.calls.filter(call => call.method === 'PUT')).toHaveLength(1);
});

it('Provider old production callbacks cannot dispatch after Host A → B → A', async () => {
  const f = fixture({ desktop: true }), page = f.open({ create: true }); await flush();
  const callback = f.find(page, 'settings-provider-save').props.onPress;
  f.connection.set({ id: 'other', url: 'https://other.invalid', authorizationID: 'other' }); await flush();
  f.connection.set({ id: 'synthetic', url: 'https://synthetic.invalid', authorizationID: 'synthetic' }); f.generation.set(2); await flush();
  const count = f.calls.length; callback(); await flush(); expect(f.calls).toHaveLength(count); expect(f.backs).toHaveLength(0);
});

it('fifty model filter updates perform no network or model writes', async () => {
  const f = fixture(); f.setProviders([{ id: 'fixture', models: Object.fromEntries(Array.from({ length: 500 }, (_, index) => ['model-' + index, { name: 'Model ' + index, capabilities: { toolcall: true } }])) }]);
  const page = f.open({ entity: 'fixture' }); await flush(); const count = f.calls.length;
  for (let i = 0; i < 50; i++) { f.change(page, 'settings-provider-filter', 'model-' + i); f.nodes(page); }
  await flush(); expect(f.calls).toHaveLength(count);
});

it.each([false, true])('Provider recovery only clears its in-memory key when the captured stable ID is found (matched=%s)', async matched => {
  const f = fixture({ desktop: true }), page = f.open({ create: true }); await flush();
  f.change(page, 'settings-provider-name', 'Created'); f.change(page, 'settings-provider-url', 'https://provider.example.invalid/v1');
  const key = () => f.nodes(page).find(node => node.props.accessibilityLabel === 'settings.voice.page.field.apiKey' || node.props.title === 'settings.voice.page.field.apiKey')!;
  key().props.onChange('synthetic-key'); f.press(page, 'settings-provider-add-model'); f.change(page, 'settings-provider-model-id', 'coder'); f.press(page, 'settings-provider-model-save'); await flush();
  let submitted: any;
  f.setResponse(async (_path, method, body) => { if (method === 'POST') { submitted = body; throw new Error('Lost ACK'); } });
  f.press(page, 'settings-provider-save'); await flush();
  expect(Object.keys(submitted).sort()).toEqual(['apiKey', 'config', 'providerId']); expect(submitted.providerId).toMatch(/^custom-[a-z0-9-]+$/);
  f.setProviders([{ ...submitted.config, id: matched ? submitted.providerId : 'another-provider' }]); f.setResponse(null); f.generation.set(2); await flush();
  expect(key().props.value).toBe(matched ? '' : 'synthetic-key'); f.press(page, 'settings-provider-save'); await flush();
  expect(f.backs).toHaveLength(matched ? 1 : 0); expect(f.calls.filter(call => call.path === '/api/config/providers/custom' && call.method === 'POST')).toHaveLength(1);
});

it('model names longer than the Host limit are rejected locally with zero PUT and remain editable', async () => {
  const f = fixture({ desktop: true }); f.setProviders([{ id: 'fixture', models: { coder: { name: 'Coder' } } }]);
  const page = f.open({ entity: 'fixture' }); await flush(); f.press(page, 'settings-provider-edit-coder');
  f.change(page, 'settings-model-name', 'x'.repeat(1025)); f.press(page, 'settings-provider-model-save'); await flush();
  expect(f.calls.filter(call => call.method === 'PUT')).toHaveLength(0);
  expect(f.find(page, 'settings-model-name').props.disabled).toBe(false);
  f.change(page, 'settings-model-name', 'Corrected'); expect(f.find(page, 'settings-model-name').props.value).toBe('Corrected');
});

it.each(['code', 'current-wire'] as const)('explicit model validation rejection (%s) releases only the rejected attempt and allows one corrected PUT', async shape => {
  const f = fixture({ desktop: true }); const original = { id: 'fixture', models: { coder: { name: 'Coder', capabilities: { toolcall: true, input: { text: true } } } } };
  f.setProviders([original]); const page = f.open({ entity: 'fixture' }); await flush(); f.press(page, 'settings-provider-edit-coder');
  f.change(page, 'settings-model-name', 'Rejected draft');
  f.setResponse(async (_resource, method) => { if (method === 'PUT') throw shape === 'code' ? Object.assign(new Error('INVALID_MODEL'), { status: 400, code: 'INVALID_MODEL' }) : Object.assign(new Error('HTTP 400: Unable to save provider model'), { status: 400 }); });
  f.press(page, 'settings-provider-model-save'); await flush();
  expect(f.find(page, 'settings-provider-model-sheet').props.open).toBe(true);
  expect(f.find(page, 'settings-model-name').props.value).toBe('Rejected draft'); expect(f.find(page, 'settings-model-name').props.disabled).toBe(false);
  f.change(page, 'settings-model-name', 'Corrected'); expect(f.find(page, 'settings-model-name').props.value).toBe('Corrected');
  f.setResponse(async (_resource, method, body) => {
    if (method !== 'PUT') return;
    expect(body.name).toBe('Corrected'); f.setProviders([{ ...original, models: { coder: { ...original.models.coder, name: body.name } } }]);
    return { providerId: 'fixture', modelId: 'coder' };
  });
  f.press(page, 'settings-provider-model-save'); await flush();
  expect(f.calls.filter(call => call.method === 'PUT')).toHaveLength(2); expect(f.find(page, 'settings-provider-model-sheet').props.open).toBe(false);
});

it.each(['generic-400', 'invalid-model-500', 'network'] as const)('model %s failures retain the unknown submission and retry only GET', async shape => {
  const f = fixture({ desktop: true }); f.setProviders([{ id: 'fixture', models: { coder: { name: 'Coder' } } }]);
  const page = f.open({ entity: 'fixture' }); await flush(); f.press(page, 'settings-provider-edit-coder'); f.change(page, 'settings-model-name', 'Unknown draft');
  f.setResponse(async (_resource, method) => { if (method === 'PUT') throw shape === 'generic-400' ? Object.assign(new Error('Other rejection'), { status: 400 }) : shape === 'invalid-model-500' ? Object.assign(new Error('INVALID_MODEL'), { status: 500, code: 'INVALID_MODEL' }) : new Error('Network lost ACK'); });
  f.press(page, 'settings-provider-model-save'); await flush();
  expect(f.find(page, 'settings-model-name').props.disabled).toBe(true); f.change(page, 'settings-model-name', 'Must stay unknown');
  expect(f.find(page, 'settings-model-name').props.value).toBe('Unknown draft');
  f.press(page, 'settings-provider-model-save'); await flush(); expect(f.calls.filter(call => call.method === 'PUT')).toHaveLength(1);
});

it('visibility preflight GET failure submits no PUT; explicit retry removes and adds through real settings PUTs', async () => {
  const f = fixture({ desktop: true }); f.setProviders([{ id: 'fixture', models: { coder: { name: 'Coder' } } }]);
  f.setPreferences({ hiddenModels: [{ providerID: 'other', modelID: 'keep' }] });
  const page = f.open({ entity: 'fixture' }); await flush();
  f.setResponse(async (resource, method) => { if (resource === '/api/config/settings' && method === 'GET') throw Object.assign(new Error('HTTP 500: Failed to read settings'), { status: 500 }); });
  f.press(page, 'settings-provider-toggle-coder'); await flush();
  expect(f.calls.filter(call => call.method === 'PUT')).toHaveLength(0);
  expect(f.find(page, 'settings-provider-toggle-coder').props.accessibilityLabel).toBe('settings.providers.custom.removeModel');
  f.setResponse(null); f.press(page, 'settings-provider-toggle-coder'); await flush();
  expect(f.find(page, 'settings-provider-toggle-coder').props.accessibilityLabel).toBe('settings.providers.custom.addModel');
  expect(f.calls.filter(call => call.method === 'PUT').map(call => call.body)).toEqual([{ hiddenModels: [{ providerID: 'other', modelID: 'keep' }, { providerID: 'fixture', modelID: 'coder' }] }]);
  f.press(page, 'settings-provider-toggle-coder'); await flush();
  expect(f.find(page, 'settings-provider-toggle-coder').props.accessibilityLabel).toBe('settings.providers.custom.removeModel');
  expect(f.calls.filter(call => call.method === 'PUT').at(-1)?.body).toEqual({ hiddenModels: [{ providerID: 'other', modelID: 'keep' }] });
});

it.each(['visibility', 'model'] as const)('synthetic %s 409 with no committed value cannot certify a second PUT', async surface => {
  const f = fixture({ desktop: true }); f.setProviders([{ id: 'fixture', models: { coder: { name: 'Coder' } } }]);
  const page = f.open({ entity: 'fixture' }); await flush();
  if (surface === 'model') { f.press(page, 'settings-provider-edit-coder'); f.change(page, 'settings-model-name', 'Unconfirmed'); }
  f.setResponse(async (_resource, method) => { if (method === 'PUT') throw Object.assign(new Error(surface === 'model' ? 'HTTP 409: Fixture model conflict' : 'HTTP 409: Fixture visibility conflict'), { status: 409 }); });
  const action = surface === 'model' ? 'settings-provider-model-save' : 'settings-provider-toggle-coder';
  f.press(page, action); await flush(); const afterFailure = f.calls.length;
  f.press(page, action); await flush();
  expect(f.calls.filter(call => call.method === 'PUT')).toHaveLength(1);
  expect(f.calls.slice(afterFailure).every(call => call.method === 'GET')).toBe(true);
  if (surface === 'model') {
    expect(f.find(page, 'settings-model-name').props.disabled).toBe(true);
    expect(f.find(page, 'settings-model-name').props.value).toBe('Unconfirmed');
  } else expect(f.find(page, 'settings-provider-toggle-coder').props.accessibilityLabel).toBe('settings.providers.custom.removeModel');
});

it('Desktop Providers view aligns with Electron: logo list, connection details card, inline model toolbar and custom form', async () => {
  const f = fixture({ desktop: true });
  f.setProviders([
    {
      id: 'example-auto', name: 'Example Auto', integrationID: 'example-auto',
      models: {
        'glm-5.4': { name: 'GLM-5.4', capabilities: { toolcall: true, reasoning: true, input: { image: true } }, limit: { context: 400000, output: 128000 } },
        'hidden-m': { name: 'Hidden Model', capabilities: { toolcall: false }, limit: { context: 64000 } },
      },
    },
  ]);
  f.setPreferences({ hiddenModels: [{ providerID: 'example-auto', modelID: 'hidden-m' }] });
  f.setResponse(async (resource) => {
    if (resource.startsWith('/api/provider')) return { data: [{ id: 'example-auto', integrationID: 'example-auto' }] };
    if (resource.startsWith('/api/config/providers/sources')) return {
      'example-auto': { origin: 'runtime', files: [], auth: { exists: false }, user: { exists: false }, project: { exists: false }, custom: { exists: false } },
    };
    return undefined;
  });

  // 1. Desktop sidebar list
  const list = f.open(); await flush();
  expect(f.find(list, 'settings-provider-add')).toBeTruthy();
  expect(f.find(list, 'settings-provider-search')).toBeTruthy();
  expect(f.nodes(list).some(node => node.props.testID === 'settings-provider-custom-entry')).toBe(false);
  expect(f.find(list, 'settings-provider-item-example-auto')).toBeTruthy();
  expect(f.nodes(list).some(node => node.type === 'NativeProviderLogo' && node.props.providerID === 'example-auto')).toBe(true);

  // 2. Desktop provider detail: header logo + delete, connection details, inline model toolbar & single-line model rows
  const callsBeforeDetail = f.calls.length;
  const detail = f.open({ entity: 'example-auto' }); await flush();
  const detailCalls = f.calls.slice(callsBeforeDetail).map(c => c.path);
  expect(detailCalls.filter(p => p.startsWith('/api/config/providers/sources'))).toHaveLength(1);
  expect(detailCalls.some(p => p.startsWith('/api/integration'))).toBe(false);
  expect(f.find(detail, 'settings-provider-more').props.items[0]).toMatchObject({ id: 'delete', disabled: true });
  expect(f.find(detail, 'settings-provider-filter')).toBeTruthy();
  expect(f.find(detail, 'settings-provider-add-all')).toBeTruthy();
  expect(f.find(detail, 'settings-provider-remove-all')).toBeTruthy();
  expect(f.nodes(detail).some(node => node.type === 'Integration')).toBe(false);
  expect(f.nodes(detail).some(node => node.type === 'NativeModelLogo' && node.props.modelID === 'glm-5.4')).toBe(true);
  const detailNodes = f.nodes(detail);
  expect(detailNodes.some(node => node.props.accessibilityLabel === 'settings.providers.page.models.capability.toolCalling')).toBe(true);
  expect(detailNodes.some(node => node.props.accessibilityLabel === 'settings.providers.page.models.capability.reasoning')).toBe(true);
  expect(detailNodes.some(node => node.props.accessibilityLabel === 'settings.providers.page.models.capability.imageInput')).toBe(true);
  const detailTexts = detailNodes.flatMap(node => node.children).filter(v => typeof v === 'string').join('\n');
  expect(detailTexts).toContain('GLM-5.4');
  expect(detailTexts).toContain('400K');
  expect(detailTexts).toContain('128K');

  f.press(list, 'settings-provider-import-entry');
  expect(f.opened[0]).toEqual({ page: 'providers', create: true });
  const choices = f.open(f.opened[0]); await flush();
  expect(f.find(choices, 'settings-provider-name').props.placeholder).toBe('settings.providers.custom.nameHint');
  expect(f.find(choices, 'settings-provider-url').props.placeholder).toBe('https://example.com');
  expect(f.find(choices, 'settings-provider-key').props.placeholder).toBe('settings.providers.custom.keyHint');
  expect(f.find(choices, 'settings-provider-key').props.masked).toBe(true);
});

it('Mobile Providers allows picker visibility without requesting desktop credentials', async () => {
  const f = fixture();
  const manyModels: Record<string, model.Row> = {};
  for (let i = 0; i < 105; i++) manyModels[`m-${String(i).padStart(3, '0')}`] = { name: `Model ${i}` };
  f.setProviders([
    { id: 'deepseek', name: 'DeepSeek', models: { r1: { name: 'R1' }, v3: { name: 'V3' } } },
    { id: 'openai', name: 'OpenAI', models: manyModels },
    { id: 'project-only', name: 'Project only', models: {} },
  ]);
  f.setPreferences({ hiddenModels: [{ providerID: 'openai', modelID: 'm-000' }] });
  f.setResponse(async (resource) => {
    if (resource.startsWith('/api/provider')) return { data: [{ id: 'deepseek', integrationID: 'deepseek' }, { id: 'openai', integrationID: 'openai' }] };
    if (resource === '/api/config/providers/sources') return {
      deepseek: { origin: 'config', files: [{ scope: 'user', path: '/u/settings.json' }], auth: { exists: true, type: 'api' }, user: { exists: true }, project: { exists: false }, custom: { exists: false } },
      openai: { origin: 'user', files: [{ scope: 'user', path: 'models.json' }], user: { exists: true } },
      'project-only': { origin: 'config', files: [{ scope: 'project', path: '/p/settings.json' }], auth: { exists: true, type: 'api' }, user: { exists: false }, project: { exists: true }, custom: { exists: false } },
    };
    return undefined;
  });

  const list = f.open(); await flush();
  expect(f.nodes(list).some(node => node.props.testID === 'settings-provider-add')).toBe(false);
  expect(f.find(list, 'settings-provider-search')).toBeTruthy();
  expect(f.nodes(list).some(node => node.props.testID === 'settings-provider-custom-entry')).toBe(false);
  const listNodes = f.nodes(list);
  const groupLabels = listNodes.filter(node => node.type === 'SettingsGroup' && node.props.label).map(node => node.props.label);
  expect(groupLabels).toEqual([]);
  expect(listNodes.some(node => node.props.testID === 'settings-provider-item-project-only')).toBe(false);
  expect(f.find(list, 'settings-provider-item-openai')).toBeTruthy();
  expect(f.calls.filter(c => c.path.startsWith('/api/config/providers/sources'))).toEqual([
    { path: '/api/config/providers/sources', method: 'GET', body: undefined },
  ]);
  const deepseekItem = f.find(list, 'settings-provider-item-deepseek');
  expect(f.nodes(deepseekItem).some(node => node.type === 'NativeProviderLogo' && node.props.providerID === 'deepseek')).toBe(true);
  const deepseekTexts = f.nodes(deepseekItem).flatMap(node => node.children).filter(v => typeof v === 'string');
  expect(deepseekTexts).toContain('DeepSeek');
  expect(deepseekTexts).not.toContain('settings.providers.page.auth.apiKeyLabel');
  expect(deepseekTexts).toContain('2');


  const detail = f.open({ entity: 'openai' }); await flush();
  expect(f.find(detail, 'settings-provider-identity')).toBeTruthy();
  expect(f.find(detail, 'settings-provider-enabled').props.checked).toBe(true);
  expect(f.calls.some(c => c.path.endsWith('/custom/read'))).toBe(false);
  expect(f.nodes(f.find(detail, 'settings-provider-identity')).some(node => node.type === 'NativeProviderLogo' && node.props.providerID === 'openai')).toBe(true);
  const detailNodes = f.nodes(detail);
  const connectionGroup = detailNodes.find(node => node.type === 'SettingsGroup' && node.props.label === 'settings.providers.page.connectionDetails.title');
  expect(connectionGroup).toBeUndefined();
  expect(detailNodes.some(node => /^settings-provider-(config-edit|delete|copy|export|edit-|toggle-|add-all|remove-all)/.test(node.props.testID))).toBe(false);
  expect(detailNodes.some(node => node.type === 'Integration')).toBe(false);
  expect(detailNodes.some(node => node.props.testID === 'settings-provider-delete-metadata-retry')).toBe(false);
  const modelIDs = detailNodes.filter(node => typeof node.props.testID === 'string' && node.props.testID.startsWith('settings-provider-model-m-')).map(node => node.props.testID);
  expect(modelIDs).toHaveLength(100);
  expect(modelIDs[0]).toBe('settings-provider-model-m-001');
  expect(modelIDs).not.toContain('settings-provider-model-m-000');
  expect(detailNodes.some(node => node.type === 'NativeModelLogo' && node.props.modelID === 'm-001')).toBe(true);
  const detailTexts = detailNodes.flatMap(node => node.children).filter(v => typeof v === 'string').join('\n');
  expect(detailTexts).toContain('settings.providers.models.limit');
});

for (const desktop of [false, true]) {
  it('hides provider search until a provider exists, desktop=' + desktop, async () => {
    const f = fixture({ desktop });
    f.setProviders([]);
    const list = f.open({ directory: '/example' });
    await flush();
    expect(f.nodes(list).some(node => node.props.testID === 'settings-provider-search')).toBe(false);
    expect(f.nodes(list).some(node => node.props.testID === 'settings-provider-add')).toBe(desktop);
    expect(f.calls.some(call => call.path.includes('directory'))).toBe(false);
  });
}

it('adapts provider fields to desktop pane width and masks credentials again on clear', async () => {
  const f = fixture({ desktop: true });
  const page = f.open({ create: true }); await flush();
  const fields = () => f.nodes(page).filter(node => node.type === 'SettingsFormField');
  expect(f.find(page, 'settings-provider-protocol').props.items.map((item: model.Row) => item.title)).toEqual([
    'OpenAI Chat Completions (/v1/chat/completions)', 'OpenAI Responses (/v1/responses)', 'Anthropic Messages (/v1/messages)',
  ]);
  expect(f.find(page, 'settings-provider-url-info').props.tooltip).toBe('settings.providers.custom.urlHelp');
  expect(() => f.find(page, 'settings-provider-url-details')).toThrow();
  f.press(page, 'settings-provider-url-info');
  expect(f.find(page, 'settings-provider-url-details')).toBeDefined();
  f.press(page, 'settings-provider-url-info');
  expect(() => f.find(page, 'settings-provider-url-details')).toThrow();
  for (const width of [390, 620]) {
    f.find(page, 'settings-provider-form').props.onLayout({ bounds: { size: { width } } });
    expect(fields().every(field => field.props.stacked === true)).toBe(true);
  }
  const key = () => f.find(page, 'settings-provider-key');
  f.change(page, 'settings-provider-key', 'fixture');
  f.press(page, 'settings-provider-toggle-key');
  expect(key().props.masked).toBe(false);
  f.change(page, 'settings-provider-key', '');
  expect(key().props.masked).toBe(true);
  f.change(page, 'settings-provider-url', 'https://example.com/custom#');
  expect(f.find(page, 'settings-provider-sync').props.disabled).toBe(true);
});

it('remote editing requires a new key or explicit clearing after endpoint changes', async () => {
  const f = fixture({ desktop: true });
  const original = { id: 'fixture', name: 'Example', package: 'openai-completions', revision: 'one', models: { coder: { name: 'Coder' } } };
  f.setProviders([original]);
  let submitted: model.Row | undefined;
  f.setResponse(async (path, method, body) => {
    if (path.endsWith('/custom/read')) return { ...original, baseURL: 'https://example.com', hasKey: true };
    if (method === 'PUT') {
      submitted = body;
      f.setProviders([{ ...original, revision: 'two' }]);
      return { providerId: original.id, revision: 'two' };
    }
  });
  const page = f.open({ entity: original.id }); await flush();
  expect(() => f.find(page, 'settings-provider-save')).toThrow();
  expect(f.find(page, 'settings-provider-key').props.value).toBe('');
  f.change(page, 'settings-provider-url', 'https://api.example.com');
  f.find(page, 'settings-provider-url').props.onBlur(); await flush(); expect(submitted).toBeUndefined();
  expect(f.find(page, 'settings-provider-sync').props.disabled).toBe(true);
  f.change(page, 'settings-provider-url', 'https://example.com');
  expect(f.find(page, 'settings-provider-sync').props.disabled).toBe(false);
  f.change(page, 'settings-provider-url', 'https://api.example.com');
  f.find(page, 'settings-provider-clear-key').props.onChange(true);
  await flush();
  expect(submitted).toMatchObject({ providerId: original.id, revision: 'one', config: { models: { coder: { preserve: true } } } });
  expect(submitted).toHaveProperty('apiKey', '');
  expect(f.find(page, 'settings-provider-url').props.value).toBe('https://api.example.com');
});

it('serializes blurred edits and switches only after the latest revision is verified', async () => {
  const f = fixture({ desktop: true });
  const row = { id: 'fixture', name: 'Example', package: 'openai-completions', revision: 'one', models: { coder: { name: 'Coder' } } };
  f.setProviders([row]);
  let release!: () => void;
  const pending = new Promise<void>(resolve => { release = resolve; });
  const writes: model.Row[] = [];
  f.setResponse(async (path, method, body) => {
    if (path.endsWith('/custom/read')) return { ...row, baseURL: 'https://example.com', hasKey: true };
    if (method !== 'PUT') return;
    writes.push(body);
    if (writes.length === 1) await pending;
    const revision = writes.length === 1 ? 'two' : 'three';
    f.setProviders([{ ...row, revision }]);
    return { providerId: row.id, revision };
  });
  let nav!: { leaveProvider: (next: () => void) => void };
  const page = f.open({ entity: row.id, onCollectionNavigation: (next: typeof nav) => { nav = next; } });
  await flush();
  const name = () => f.find(page, 'settings-provider-name').props;
  f.change(page, 'settings-provider-name', 'First');
  expect(writes).toHaveLength(0);
  name().onBlur(); await flush();
  expect(name().disabled).toBe(false);
  f.change(page, 'settings-provider-name', 'Second');
  name().onBlur();
  nav.leaveProvider(() => f.opened.push({ page: 'providers', entity: 'next' }));
  expect(f.opened).toHaveLength(0);
  release(); await flush();
  expect(writes).toMatchObject([{ revision: 'one', config: { name: 'First' } }, { revision: 'two', config: { name: 'Second' } }]);
  expect(writes.every(body => !('apiKey' in body))).toBe(true);
  expect(f.opened).toEqual([{ page: 'providers', entity: 'next' }]);
});

it('keeps failed changes in the selected provider and retries without navigating', async () => {
  const f = fixture({ desktop: true });
  const row = { id: 'fixture', name: 'Example', package: 'openai-completions', revision: 'one', models: { coder: { name: 'Coder' } } };
  f.setProviders([row]);
  let attempts = 0;
  f.setResponse(async (path, method) => {
    if (path.endsWith('/custom/read')) return { ...row, baseURL: 'https://example.com', hasKey: false };
    if (method !== 'PUT') return;
    if (++attempts === 1) throw new Error('offline');
    f.setProviders([{ ...row, revision: 'two' }]);
    return { providerId: row.id, revision: 'two' };
  });
  let nav!: { leaveProvider: (next: () => void) => void };
  const page = f.open({ entity: row.id, onCollectionNavigation: (next: typeof nav) => { nav = next; } });
  await flush();
  f.change(page, 'settings-provider-name', 'Changed');
  nav.leaveProvider(() => f.opened.push({ page: 'providers', create: true })); await flush();
  expect(f.find(page, 'settings-provider-name').props.value).toBe('Changed');
  expect(f.opened).toHaveLength(0);
  f.press(page, 'settings-provider-retry'); await flush();
  expect(attempts).toBe(2);
  expect(f.opened).toHaveLength(0);
});

it('verifies a saved provider revision without repeating the write', async () => {
  const f = fixture({ desktop: true });
  const row = { id: 'fixture', name: 'Example', package: 'openai-completions', revision: 'one', models: { coder: { name: 'Coder' } } };
  f.setProviders([row]);
  let failRefresh = false;
  f.setResponse(async (path, method) => {
    if (path.endsWith('/custom/read')) return { ...row, baseURL: 'https://example.com', hasKey: true };
    if (method === 'PUT') {
      failRefresh = true;
      f.setProviders([{ ...row, revision: 'two' }]);
      return { providerId: row.id, revision: 'two' };
    }
    if (failRefresh && path.startsWith('/api/config/catalog/providers')) {
      failRefresh = false;
      throw new Error('offline');
    }
  });
  const page = f.open({ entity: row.id }); await flush();
  f.change(page, 'settings-provider-name', 'Updated');
  f.find(page, 'settings-provider-name').props.onBlur(); await flush();
  f.press(page, 'settings-provider-retry'); await flush();
  expect(f.calls.filter(call => call.method === 'PUT')).toHaveLength(1);
  expect(f.find(page, 'settings-provider-name').props.value).toBe('Updated');
  expect(f.find(page, 'settings-provider-name').props.disabled).toBe(false);
});

it('keeps cleared limits empty and retries a mismatched readback without resubmitting', async () => {
  const f = fixture({ desktop: true, local: true });
  const row = { id: 'fixture', name: 'Example', package: 'openai-completions', revision: 'one',
    models: { coder: { name: 'Coder', limit: { context: 8192, output: null } } } };
  f.setProviders([row]);
  f.setResponse(async (path, method) => {
    if (path.endsWith('/custom/read')) return { ...row, baseURL: 'https://example.com', hasKey: true };
    if (method === 'PUT') {
      f.setProviders([{ ...row, revision: 'two' }]);
      return { providerId: row.id, revision: 'two' };
    }
  });
  const page = f.open({ entity: row.id }); await flush();
  const input = (field: string) => f.nodes(page).find(n => n.type === 'SettingsTextInput'
    && n.props.accessibilityLabel === 'settings.providers.custom.' + field)!.props;
  f.press(page, 'settings-provider-edit-coder');
  expect(input('output').value).toBe('');
  expect(input('context').value).toBe('8192');
  input('context').onChange('');
  expect(f.calls.filter(c => c.method === 'PUT')).toHaveLength(0);
  f.press(page, 'settings-provider-model-save'); await flush();
  expect(f.calls.find(c => c.method === 'PUT')!.body.config.models.coder.limit).toEqual({ context: null });
  f.setProviders([{ ...row, revision: 'two', models: { coder: { name: 'Coder', limit: { context: null, output: null } } } }]);
  f.press(page, 'settings-provider-retry'); await flush();
  expect(f.calls.filter(c => c.method === 'PUT')).toHaveLength(1);
  expect(f.find(page, 'settings-provider-name').props.disabled).toBe(false);
  f.press(page, 'settings-provider-edit-coder');
  expect(input('context').value).toBe('');
  expect(input('output').value).toBe('');
});

it('commits model edits without a second provider confirmation', async () => {
  const f = fixture({ desktop: true });
  const row = { id: 'fixture', name: 'Example', package: 'openai-completions', revision: 'one', models: { coder: { name: 'Coder' } } };
  f.setProviders([row]);
  f.setResponse(async (path, method) => {
    if (path.endsWith('/custom/read')) return { ...row, baseURL: 'https://example.com', hasKey: true };
    if (method === 'PUT') {
      f.setProviders([{ ...row, revision: 'two', models: { coder: { name: 'Updated' } } }]);
      return { providerId: row.id, revision: 'two' };
    }
  });
  const page = f.open({ entity: row.id }); await flush();
  f.press(page, 'settings-provider-edit-coder');
  f.change(page, 'settings-model-name', 'Updated');
  f.press(page, 'settings-provider-model-save'); await flush();
  const writes = f.calls.filter(call => call.method === 'PUT');
  expect(writes).toHaveLength(1);
  expect(writes[0].body).toMatchObject({ revision: 'one', config: { models: { coder: { name: 'Updated' } } } });
  expect(f.find(page, 'settings-provider-model-sheet').props.open).toBe(false);
});

it('creates an empty provider from plus, selects it and assigns an unused default name', async () => {
  const f = fixture({ desktop: true, local: true });
  f.setProviders([{ id: 'one', name: 'settings.providers.custom.newProvider', models: {} }]);
  const page = f.open(); await flush();
  f.press(page, 'settings-provider-add'); await flush();
  const created = f.calls.find(c => c.method === 'POST' && c.path.endsWith('/custom'))!.body;
  expect(created.config).toMatchObject({ name: 'settings.providers.custom.newProvider 2', models: {}, settings: { baseURL: '' } });
  expect(f.opened).toEqual([{ page: 'providers', entity: created.providerId }]);
});

it('keeps the local credential across address edits and keeps model visibility independent', async () => {
  const f = fixture({ desktop: true, local: true });
  const row = { id: 'fixture', name: 'Example', package: 'openai-completions', revision: 'one', models: {} };
  f.setProviders([row]);
  f.setPreferences({ hiddenModels: [{ providerID: row.id, modelID: 'coder' }], hiddenProviders: ['other'] });
  f.setResponse(async (path, method) => {
    if (path.endsWith('/custom/read')) return { ...row, baseURL: '', hasKey: true };
    if (method === 'PUT' && path.endsWith('/custom')) {
      f.setProviders([{ ...row, revision: 'two' }]);
      return { providerId: row.id, revision: 'two' };
    }
  });
  const page = f.open({ entity: row.id }); await flush();
  f.change(page, 'settings-provider-url', 'https://example.com');
  f.find(page, 'settings-provider-url').props.onBlur(); await flush();
  const write = f.calls.find(c => c.method === 'PUT')!;
  expect(write.body.config.models).toEqual({});
  expect(write.body).not.toHaveProperty('apiKey');
  const toggle = () => f.find(page, 'settings-provider-enabled').props;
  toggle().onChange({ checked: false }); await flush();
  expect(toggle().checked).toBe(false);
  toggle().onChange({ checked: true }); await flush();
  expect(toggle().checked).toBe(true);
  expect(f.calls.filter(c => c.method === 'PUT').slice(1).map(c => c.body)).toEqual([
    { hiddenProviders: ['other', row.id] }, { hiddenProviders: ['other'] },
  ]);
});

for (const kind of ['providers', 'models']) {
  it('persists ' + kind + ' in drag order from the entire row', async () => {
    const f = fixture({ desktop: true });
    const ids = ['a', 'b', 'c'];
    const row = { id: 'fixture', name: 'Example', package: 'openai-completions', revision: 'one', models: { a: {}, b: {}, c: {} } };
    f.setProviders(kind === 'providers' ? ids.map(id => ({ id, name: id, models: {} })) : [row]);
    f.setPreferences({ providerModelOrder: { other: ['z'] } });
    f.setResponse(async path => path.endsWith('/custom/read') ? { ...row, baseURL: '', hasKey: false } : undefined);
    const page = f.open(kind === 'providers' ? {} : { entity: row.id }); await flush();
    const measure = (y: number, height: number) => ({ measure: async () => ({ pagePosition: { x: 0, y }, bounds: { size: { width: 320, height } } }) });
    page.props.ref(measure(0, 400));
    const nodes = f.nodes(page);
    const dragRows = nodes.filter(n => n.props.testID?.startsWith('settings-provider-drag-'));
    expect(dragRows).toHaveLength(3);
    expect(nodes.some(n => n.props.name === 'draggable')).toBe(false);
    dragRows.forEach((row, index) => row.props.ref(measure(index * 50, 50)));
    const event = { identifier: 1, pageX: 160, pageY: 20, touches: [{ identifier: 1 }], pointerType: 'mouse' };
    dragRows[0].props.onTouchStartCapture(event);
    dragRows[0].props.onTouchMoveCapture({ ...event, pageY: 130 });
    await flush();
    expect(f.calls.some(c => c.method === 'PUT')).toBe(false);
    dragRows[0].props.onTouchEndCapture({ ...event, pageY: 130, touches: [] });
    await flush();
    const writes = f.calls.filter(c => c.method === 'PUT');
    expect(writes.map(c => c.body)).toEqual([kind === 'providers' ? { providerOrder: ['b','c','a'] } : { providerModelOrder: { other: ['z'], fixture: ['b','c','a'] } }]);
    expect(f.nodes(page).filter(n => n.props.testID?.startsWith('settings-provider-drag-')).map(n => n.props.testID)).toEqual(['b','c','a'].map(id => 'settings-provider-drag-' + id));
  });
}

it('keeps filtered-out IDs in place and rejects a stale drag order', () => {
  expect(providerOrder.moveVisibleIDs(['a','x','b','c'], ['a','b','c'], 'c', 'a')).toEqual(['c','x','a','b']);
  expect(providerOrder.moveVisibleIDs(['b','x','a','c'], ['a','b','c'], 'c', 'a')).toBeUndefined();
});

it('fetches into a selection sheet, preserves existing entries and commits only the checked changes', async () => {
  const f = fixture({ desktop: true, local: true });
  const row = { id: 'fixture', name: 'Example', package: 'openai-completions', revision: 'one',
    models: { keep: { name: 'My name' }, local: { name: 'Local only' } } };
  f.setProviders([row]);
  f.setResponse(async (path, method) => {
    if (path.endsWith('/custom/read')) return { ...row, baseURL: 'https://example.com', hasKey: true };
    if (path.endsWith('/custom/models')) return { models: [{ id: 'first', output: 1024 }, { id: 'second' }, { id: 'keep' }, { id: 'first' }] };
    if (method === 'PUT') {
      f.setProviders([{ ...row, revision: 'two', models: { ...row.models, first: { limit: { context: 32768, output: 1024 } } } }]);
      return { providerId: row.id, revision: 'two' };
    }
  });
  const page = f.open({ entity: row.id }); await flush();
  expect(() => f.find(page, 'settings-provider-export')).toThrow();
  expect(f.find(page, 'settings-provider-more').props.items.map((item: model.Row) => item.id)).toEqual(['delete', 'export']);
  f.press(page, 'settings-provider-sync');
  expect(f.find(page, 'settings-provider-discovery').props.open).toBe(true);
  await flush();
  expect(f.nodes(page).filter(n => n.props.testID?.startsWith('provider-discovery-select-'))).toHaveLength(3);
  expect(f.find(page, 'provider-discovery-select-first').props.accessibilityState.checked).toBe(true);
  f.change(page, 'provider-discovery-filter', 'second');
  f.press(page, 'provider-discovery-all');
  f.change(page, 'provider-discovery-filter', '');
  expect(f.find(page, 'provider-discovery-select-second').props.accessibilityState.checked).toBe(false);
  f.change(page, 'provider-discovery-context-first', '12');
  f.press(page, 'provider-discovery-confirm'); await flush();
  expect(f.find(page, 'settings-provider-discovery').props.open).toBe(true);
  expect(f.calls.filter(c => c.method === 'PUT')).toHaveLength(0);
  f.change(page, 'provider-discovery-context-first', '32768');
  f.press(page, 'provider-discovery-vision-first');
  f.press(page, 'provider-discovery-confirm'); await flush();
  expect(f.find(page, 'settings-provider-discovery').props.open).toBe(false);
  const writes = f.calls.filter(c => c.method === 'PUT');
  expect(writes).toHaveLength(1);
  expect(writes[0].body).not.toHaveProperty('apiKey');
  expect(writes[0].body.config.models).toMatchObject({
    keep: { preserve: true }, local: { preserve: true },
    first: { limit: { context: 32768 }, capabilities: { input: ['text','image'] } },
  });
  expect(writes[0].body.config.models).not.toHaveProperty('second');
});

it('verifies the submitted discovery limits before preserving them in the next blurred edit', async () => {
  const f = fixture({ desktop: true, local: true });
  const row = { id: 'fixture', name: 'Example', package: 'openai-completions', revision: 'one', models: {} };
  f.setProviders([row]);
  let release!: () => void;
  const pending = new Promise<void>(resolve => { release = resolve; });
  const writes: model.Row[] = [];
  f.setResponse(async (path, method, body) => {
    if (path.endsWith('/custom/read')) return { ...row, baseURL: 'https://example.com', hasKey: true };
    if (path.endsWith('/custom/models')) return { models: [{ id: 'coder', context: 8192, output: null }] };
    if (method !== 'PUT') return;
    writes.push(body);
    if (writes.length === 1) await pending;
    const revision = writes.length === 1 ? 'two' : 'three';
    f.setProviders([{ ...row, revision, models: { coder: { limit: { context: null, output: null } } } }]);
    return { providerId: row.id, revision };
  });
  const page = f.open({ entity: row.id }); await flush();
  f.press(page, 'settings-provider-sync'); await flush();
  f.change(page, 'provider-discovery-context-coder', '');
  f.press(page, 'provider-discovery-confirm'); await flush();
  f.change(page, 'settings-provider-name', 'Next');
  f.find(page, 'settings-provider-name').props.onBlur();
  expect(writes).toHaveLength(1);
  release(); await flush();
  expect(writes).toMatchObject([
    { revision: 'one', config: { name: 'Example', models: { coder: { limit: { context: null } } } } },
    { revision: 'two', config: { name: 'Next', models: { coder: { preserve: true } } } },
  ]);
  expect(f.find(page, 'settings-provider-name').props.disabled).toBe(false);
});

it('cancels delayed discovery, retries errors and never mutates a draft on dismissal', async () => {
  const f = fixture({ desktop: true });
  let release!: () => void;
  const waiting = new Promise<void>(resolve => { release = resolve; });
  let attempts = 0;
  f.setResponse(async path => {
    if (!path.endsWith('/custom/models')) return;
    attempts++;
    if (attempts === 1) { await waiting; return { models: [{ id: 'stale' }] }; }
    if (attempts === 2) throw new Error('offline');
    return { models: [{ id: 'fresh' }] };
  });
  const page = f.open({ create: true }); await flush();
  f.change(page, 'settings-provider-url', 'https://example.com');
  f.press(page, 'settings-provider-sync'); await flush();
  f.press(page, 'provider-discovery-cancel');
  f.press(page, 'settings-provider-sync'); await flush();
  f.press(page, 'provider-discovery-retry'); await flush();
  release(); await flush();
  expect(f.find(page, 'provider-discovery-select-fresh')).toBeDefined();
  expect(() => f.find(page, 'provider-discovery-select-stale')).toThrow();
  f.press(page, 'provider-discovery-cancel');
  expect(() => f.find(page, 'settings-provider-draft-fresh')).toThrow();
  expect(f.calls.some(c => c.method === 'PUT')).toBe(false);
});

it('icon gallery previews without writing, filters aliases and saves only changed choices', async () => {
  const f = fixture({ desktop: true });
  const row = { id: 'fixture', name: 'Example', package: 'openai-completions', revision: 'one', logo: 'openai', models: {} };
  f.setProviders([row]);
  const writes: model.Row[] = [];
  f.setResponse(async (path, method, body) => {
    if (path.endsWith('/custom/read')) return { ...row, baseURL: 'https://example.com', hasKey: true };
    if (method !== 'PUT') return;
    writes.push(body);
    row.revision += 'x';
    row.logo = String((body.config as model.Row).logo);
    f.setProviders([{ ...row }]);
    return { providerId: row.id, revision: row.revision };
  });
  const page = f.open({ entity: row.id }); await flush();
  const open = () => f.press(page, 'settings-provider-icon');
  open();
  expect(f.find(page, 'provider-icon-choice-openai').props.accessibilityState.selected).toBe(true);
  f.find(page, 'provider-icon-choice-deepseek').props.onMouseEnter();
  const preview = () => f.nodes(page).find(n => n.type === 'NativeProviderLogo' && n.props.size === 36)?.props.providerID;
  expect(preview()).toBe('deepseek');
  f.find(page, 'settings-provider-icons').props.onOpenChange({ open: false });
  open();
  expect(preview()).toBe('openai');
  f.press(page, 'provider-icon-choice-openai');
  open();
  f.change(page, 'provider-icon-search', '深度求索');
  expect(f.nodes(page).filter(n => n.props.testID?.startsWith('provider-icon-choice-'))).toHaveLength(1);
  expect(writes).toHaveLength(0);
  f.press(page, 'provider-icon-choice-deepseek'); await flush();
  expect(f.find(page, 'settings-provider-icons').props.open).toBe(false);
  open();
  f.press(page, 'provider-icon-choice-auto'); await flush();
  expect(writes).toMatchObject([{ config: { logo: 'deepseek' } }, { config: { logo: '' } }]);
});
