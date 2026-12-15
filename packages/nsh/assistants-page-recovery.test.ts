import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';
import ts from 'typescript';
import { describe, expect, it, vi } from 'vitest';
import * as core from './assistants-core';
import * as model from './model';
import * as runtimeScope from './runtime-scope';

const root = path.dirname(fileURLToPath(import.meta.url));
function loadKit(ports: Record<string, unknown>) {
  const mods: Record<string, unknown> = {
    nsh: { signal: ports.signal, computed: (r: () => unknown) => r, effect: ports.effect, batch: (fn: () => unknown) => fn(), untracked: ports.untracked, cleanup: ports.cleanup, lifecycle: ports.lifecycle, host: ports.host ?? { on: () => () => {} }, Storage: { getItem: async () => null, setItem: async () => {}, removeItem: async () => {} } },
    '../state': { app: ports.app, captureHostOperation: ports.captureHostOperation, epoch: ports.epoch },
    '../settings-protocol': { createSettingsTransaction: (req: unknown) => req },
    '../confirm-dialog': { showNativeConfirm: ports.showNativeConfirm },
    '../model': model,
    '../runtime-scope': runtimeScope,
    '../runtime': { observeRemoteEvents: () => () => {} },
  };
  const evalKit = (file: string) => {
    const out = ts.transpileModule(readFileSync(path.join(root, 'kit', file), 'utf8'), { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2023 } }).outputText;
    const exp: Record<string, unknown> = {};
    vm.runInNewContext(out, { exports: exp, Error, setTimeout: ports.setTimeout ?? setTimeout, clearTimeout: ports.clearTimeout ?? clearTimeout, setInterval, clearInterval, AbortController, require: (id: string) => { if (!(id in mods)) throw new Error('Unwired kit import: ' + id); return mods[id]; } });
    return exp;
  };
  mods['./scope'] = evalKit('scope.ts');
  mods['./store'] = evalKit('store.ts');
  mods['./primitives'] = evalKit('primitives.ts');
  mods['./query'] = evalKit('query.ts');
  return { ...(mods['./scope'] as object), ...(mods['./store'] as object), ...(mods['./primitives'] as object), ...(mods['./query'] as object) };
}
const flush = async () => { for (let i = 0; i < 40; i++) await Promise.resolve(); };
const deferred = () => { let resolve!: (value: unknown) => void; const promise = new Promise(done => { resolve = done; }); return { promise, resolve }; };
function production(file: string, name: string, ports: Record<string, unknown>, observations?: string) {
  const source = ts.createSourceFile(file, readFileSync(path.join(root, file), 'utf8'), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
  const declaration = source.statements.find((node): node is ts.FunctionDeclaration => ts.isFunctionDeclaration(node) && node.name?.text === name)!;
  const body = declaration.body!.statements.filter(node => !observations || !ts.isReturnStatement(node)).map(node => node.getText(source)).join('\n');
  const output = ts.transpileModule(`function ${name}(${declaration.parameters.map(node => node.getText(source)).join(', ')}) { ${body}; ${observations ? `return { ${observations} };` : ''} }`, { compilerOptions: { target: ts.ScriptTarget.ES2023, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React } }).outputText;
  return new Function(...Object.keys(ports), `${output}; return ${name};`)(...Object.values(ports));
}
function harness() {
  const effects: Array<() => void> = [], cleanups: Array<() => void> = [];
  const signal = <T>(value: T) => Object.assign(() => value, { set(next: T) { value = next; } });
  const generation = signal(1), lifecycle = signal('active'), visible = signal(true);
  const connection = signal({ id: 'A', url: 'https://a.example', authorizationID: 'auth-a' });
  const app = { connection, runtimeScope: signal({ lease: 'one' }), bots: signal<model.Row[]>([]) };
  const calls: Array<{ path: string; method: string; body: unknown; generation: number }> = [];
  let respond = (path: string, _method: string, _body: unknown): unknown => path.endsWith('capability') ? { supported: true, enabled: true } : path.endsWith('snapshot') ? { revision: 1, enabled: true, assistants: [] } : path.endsWith('scheduled-tasks') ? { tasks: [] } : {};
  const captureHostOperation = () => {
    const captured = generation(), identity = connection();
    const current = () => captured === generation() && identity === connection() && lifecycle() === 'active';
    return { current, request: async (path: string, method = 'GET', body?: unknown) => { if (!current()) throw Error('stale'); calls.push({ path, method, body, generation: captured }); const result = await respond(path, method, body); if (!current()) throw Error('stale'); return result; } };
  };
  const tick = () => effects.forEach(work => work());
  const ports = { ...model, ...core, signal, lifecycle, app, epoch: generation, captureHostOperation, captureHostRequest: () => captureHostOperation().request,
    cleanup: (work: () => void) => cleanups.push(work), effect: (work: () => void) => { effects.push(work); work(); }, untracked: (work: () => unknown) => work(),
    host: { on: () => () => {} }, t: (key: string) => key, setTimeout: vi.fn(() => 1), clearTimeout: vi.fn(), wireLanguage: () => 'en',
    AlertDialog: { show: async () => ({ action: 'clear' }) },
    showNativeConfirm: (...args: unknown[]) => (ports.AlertDialog as { show: (...a: unknown[]) => unknown }).show(...args) };
  const createPageOperations = production('page-operations.ts', 'createPageOperations', ports);
  const kit = loadKit(ports);
  return { ...ports, ...kit, createPageOperations, scheduledStatusLabel: (s: unknown) => String(s), scheduleSummary: () => '', calls, visible, tick, respond(work: typeof respond) { respond = work; },
    suspend() { generation.set(generation() + 1); lifecycle.set('background'); tick(); },
    resume() { lifecycle.set('active'); tick(); }, reconnect() { generation.set(generation() + 1); tick(); },
    switchHost(id: string) { connection.set({ id, url: `https://${id}.example`, authorizationID: `auth-${id}` }); generation.set(generation() + 1); tick(); },
    dispose() { cleanups.reverse().forEach(work => work()); } };
}

describe('retained assistant production page callbacks', () => {
  for (const [file, name, observations] of [
    ['assistants-settings.tsx', 'AssistantSettings', 'load, loading, error'],
    ['assistants-details.tsx', 'AssistantDetails', 'tasksQuery'],
  ]) {
    it(`${name} resumes GET on the new lease and permanently retires after Host switch`, async () => {
      const h = harness();
      const owner = production(file, name, h, observations)({ bot: { id: 'bot' }, get active() { return h.visible(); }, onDone() {}, onClose() {} });
      const reload = name === 'AssistantDetails' ? owner.tasksQuery.refetch : owner.load;
      await flush(); const count = h.calls.length;
      expect(count).toBeGreaterThan(0);
      h.suspend(); await reload(); expect(h.calls).toHaveLength(count);
      h.resume(); await flush(); expect(h.calls.length).toBeGreaterThan(count);
      if (name === 'AssistantDetails') {
        expect(h.calls.slice(count)).toEqual([{ path: '/api/gcode/assistants/bot/scheduled-tasks', method: 'GET', body: undefined, generation: 2 }]);
        expect(owner.tasksQuery.status()).toBe('success');
      }
      h.reconnect(); await flush(); const next = h.calls.length;
      await reload(); await flush(); expect(h.calls.length).toBeGreaterThan(next);
      expect(h.calls.slice(next).every(call => call.generation === 3)).toBe(true);
      h.visible.set(false); h.tick(); const hidden = h.calls.length;
      await reload(); expect(h.calls).toHaveLength(hidden);
      h.visible.set(true); h.tick(); await flush(); expect(h.calls.length).toBeGreaterThan(hidden);
      const retired = h.calls.length;
      h.switchHost('B'); h.switchHost('A'); await reload(); await flush();
      expect(h.calls).toHaveLength(retired); h.dispose();
    });
    it(`${name} permanently fences full authorization retirement`, async () => {
      const h = harness();
      const owner = production(file, name, h, observations)({ bot: { id: 'bot' }, onDone() {}, onClose() {} });
      const reload = name === 'AssistantDetails' ? owner.tasksQuery.refetch : owner.load;
      await flush(); const original = h.app.connection();
      const count = h.calls.length;
      expect(count).toBeGreaterThan(0);
      h.app.connection.set({ ...original, authorizationID: 'new-auth' }); h.tick();
      h.app.connection.set(original); h.tick(); await reload(); await flush();
      expect(h.calls).toHaveLength(count); h.dispose();
    });
  }
  it('settings capability continuation cannot borrow the replacement sender', async () => {
    const h = harness(), gate = deferred();
    h.respond(() => gate.promise);
    const owner = production('assistants-settings.tsx', 'AssistantSettings', h, 'load, loading, error')({ onCreate() {}, onEdit() {} });
    h.suspend(); h.resume(); gate.resolve({ supported: true, enabled: true }); await flush();
    const snapshots = h.calls.filter(call => call.path.endsWith('/snapshot'));
    expect(snapshots.every(call => call.generation === 2)).toBe(true); expect(snapshots).toHaveLength(1); h.dispose();
  });
  it('details stale confirmation cannot clear history on a new lease', async () => {
    const h = harness(), gate = deferred(); h.AlertDialog.show = () => gate.promise as Promise<{ action: string }>;
    const owner = production('assistants-details.tsx', 'AssistantDetails', h, 'clearHistory, clearing, historyError')({ bot: { id: 'bot' }, historyActions: { clearLabel: 'clear' }, onDone() {} });
    await flush(); const work = owner.clearHistory(); h.suspend(); h.resume(); gate.resolve({ action: 'clear' }); await work;
    expect(h.calls.filter(call => call.method === 'POST')).toHaveLength(0); expect(owner.clearing()).toBe(false); h.dispose();
  });
  it('details unknown reset only GETs on explicit retry', async () => {
    const h = harness(), gate = deferred();
    const owner = production('assistants-details.tsx', 'AssistantDetails', h, 'clearHistory, clearing, historyError')({ bot: { id: 'bot' }, historyActions: { clearLabel: 'clear' }, onDone() {} });
    await flush(); h.respond((path, method) => method === 'POST' ? gate.promise : path.endsWith('capability') ? { supported: true, enabled: true } : { tasks: [] });
    const work = owner.clearHistory(); await flush(); h.suspend(); h.resume(); gate.resolve({ assistantID: 'bot', reset: true, historyCleared: true, generation: 2 }); await work;
    await owner.clearHistory(); expect(h.calls.filter(call => call.method === 'POST')).toHaveLength(1);
    expect(h.calls.some(call => call.path.endsWith('/contact/messages?limit=1'))).toBe(true); h.dispose();
  });
});
