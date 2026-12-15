import { spawnSync } from 'node:child_process';
import { copyFileSync, writeFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';
import ts from 'typescript';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { createBotCreationContext, readBotCreationDefaults } from './features-bot-defaults';
import { stageIsolatedNshRoot } from './tests/isolated-nsh-fixture.mjs';
import * as model from './model';
import * as runtimeScope from './runtime-scope';
import type { SettingsRequest } from './settings-protocol';

const directory = path.dirname(fileURLToPath(import.meta.url));
const fixtureDirectory = path.join(directory, 'tests/bot-context-production');
type Reply = { status: number; body: unknown };
type Host = { call(name: string, input?: Record<string, unknown>): unknown };
type Audit = { mutations: number; creates: number; prompts: number; settingsReads: number; configDirectories: string[]; catalogDirectories: Array<string | null>; rejected: unknown[]; requests: Array<{ path: string; method: string }> };
let temporary: string, hostBundle: string, hostSource: string;

beforeAll(() => {
  const parent = process.env.GCODE_TMP_DIR || path.join(tmpdir(), 'gcode');
  mkdirSync(parent, { recursive: true });
  temporary = mkdtempSync(path.join(parent, 'nsh-bot-context-production-'));
  hostBundle = path.join(temporary, 'host.js');
  const result = spawnSync('bun', ['build', 'tests/bot-context-production-host.js', '--target=browser', '--format=cjs', '--outfile', hostBundle], { cwd: directory, encoding: 'utf8', timeout: 30_000 });
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
  expect(path.isAbsolute(hostBundle)).toBe(true);
  hostSource = readFileSync(hostBundle, 'utf8');
});
afterAll(() => { if (temporary) rmSync(temporary, { recursive: true, force: true }); });

function fixtureHost() {
  const context = vm.createContext({ URL: undefined, URLSearchParams: undefined, module: { exports: {} } });
  expect(vm.runInContext('typeof URL + ":" + typeof URLSearchParams', context)).toBe('undefined:undefined');
  vm.runInContext(hostSource, context, { filename: hostBundle });
  const host = vm.runInContext('module.exports.createHost()', context) as Host;
  const snapshot = host.call('connection.list', {}) as { runtimeScope: runtimeScope.RuntimeScope };
  const exports: Record<string, unknown> = {};
  const modules: Record<string, unknown> = { nsh: { host: { available: () => true, call: (name: string, input: Record<string, unknown>) => host.call(name, input) } }, './model': model, './runtime-scope': runtimeScope };
  vm.runInNewContext(ts.transpileModule(readFileSync(path.join(directory, 'runtime.ts'), 'utf8'), { compilerOptions: { target: ts.ScriptTarget.ES2023, module: ts.ModuleKind.CommonJS } }).outputText, {
    exports, require(id: string) { if (!(id in modules)) throw new Error('Unexpected Bot fixture runtime import ' + id); return modules[id]; },
  });
  const request = (exports.bindRequest as (scope: runtimeScope.RuntimeScope) => SettingsRequest)(snapshot.runtimeScope);
  const send = (exports.bindRawRequest as (scope: runtimeScope.RuntimeScope) => (resource: string, method?: string, body?: unknown) => Promise<Reply>)(snapshot.runtimeScope);
  const audit = async () => await request('/__fixture/bot-context-production/audit') as Audit;
  return { host, send, request, audit };
}

describe('Bot context production synthetic Host (Node/VM, not NSH)', () => {
  it('starts with no configured default, plus two plausible decoys', async () => {
    const { send, audit } = fixtureHost();
    expect((await send('/api/config/settings')).body).not.toHaveProperty('defaultModel');
    expect((await send('/api/config?location%5Bdirectory%5D=%2Ffixture%2Fother')).body).toEqual({ model: 'fixture/config-decoy#low' });
    const catalog = (await send('/api/config/catalog/providers?directory=%2Ffixture%2Fother')).body as { providers: Array<{ models: Record<string, unknown> }> };
    expect(Object.keys(catalog.providers[0].models)).toEqual(['gpt-model', 'claude-model', 'config-decoy']);
    expect(await audit()).toMatchObject({ mutations: 0, creates: 0, prompts: 0, rejected: [], configDirectories: ['/fixture/other'] });
  });

  it('real default reader keeps the captured model/variant ahead of config and catalog-first guesses', async () => {
    const { request, audit } = fixtureHost();
    const context = createBotCreationContext(() => 1);
    context.update('/fixture/other', { providerID: 'fixture', modelID: 'claude-model', variant: 'high' });
    const result = await readBotCreationDefaults(request, context.snapshot());
    expect(result).toEqual({ isFirst: true, model: { providerID: 'fixture', modelID: 'claude-model', variant: 'high' } });
    expect(await audit()).toMatchObject({ settingsReads: 1, configDirectories: ['/fixture/other'], catalogDirectories: ['/fixture/other'], mutations: 0, rejected: [] });
  });

  it('the config decoy is a real parsed fallback, not an invalid value that cannot compete', async () => {
    const { request } = fixtureHost();
    const result = await readBotCreationDefaults(request, { directory: '/fixture/other' });
    expect(result.model).toEqual({ providerID: 'fixture', modelID: 'config-decoy', variant: 'low' });
  });

  it('rejects malformed resources, query/method/body mismatches and guessed directories', async () => {
    const { send } = fixtureHost();
    for (const resource of [
      'https://host.example/api/config/settings', '//host.example/api/config',
      '/api/config/settings?', '/api/config/settings?x=1', '/api/config/settings#x',
      '/api/config?directory=%2Ffixture%2Fother', '/api/config',
      '/api/config?location%5Bdirectory%5D=%2Ffixture%2Fproject',
      '/api/config?location%5Bdirectory%5D=%ZZ',
      '/api/config?location%5Bdirectory%5D=%2Ffixture%2Fother&location%5Bdirectory%5D=%2Ffixture%2Fother',
      '/api/config?location%5Bdirectory%5D=%2Ffixture%2Fother?x=1',
      '/api/config/catalog/providers?directory=%2Ffixture%2Fproject',
      '/api/config/catalog/providers?directory=', '/api/config/catalog/providers?directory',
    ]) await expect(send(resource), resource).rejects.toThrow();
    await expect(send('/api/config/commands/metadata?directory=%2Ffixture%2Fother', 'POST', { catalog: false })).rejects.toThrow();
    await expect(send('/api/gcode/assistants/capability', 'PUT', {})).rejects.toThrow();
  });

  it('forbids saving Bots/config/sessions/prompts, while allowing only the exact read-only metadata POST', async () => {
    const { send, audit } = fixtureHost();
    expect((await send('/api/config/commands/metadata?directory=%2Ffixture%2Fother', 'POST', { catalog: true })).status).toBe(200);
    for (const [resource, method] of [
      ['/api/gcode/assistants', 'POST'], ['/api/config/settings', 'PUT'], ['/api/session', 'POST'],
      ['/api/session/anything/prompt?directory=%2Ffixture%2Fother', 'POST'], ['/api/fs/write', 'POST'],
    ]) await expect(send(resource, method, {})).rejects.toThrow('must not mutate Host');
    expect(await audit()).toMatchObject({ mutations: 5, creates: 0, prompts: 0 });
    expect((await audit()).rejected).toHaveLength(5);
    expect(await fixtureHost().audit()).toMatchObject({ mutations: 0, creates: 0, prompts: 0, rejected: [] });
  });

  it('read-only metadata POST still rejects absent/stale scope while the issued scope bound by production runtime succeeds', async () => {
    const { host, request, audit } = fixtureHost();
    const input = { path: '/api/config/commands/metadata?directory=%2Ffixture%2Fother', method: 'POST', body: { catalog: true } };
    expect(() => host.call('runtime.request', input)).toThrow('Missing new-session fixture scope');
    expect(() => host.call('runtime.request', { ...input, expectedHost: { hostID: 'other', lease: 'wrong' } })).toThrow('Stale new-session fixture scope');
    expect(await request(input.path, input.method, input.body)).toMatchObject({ commands: [{ name: 'fixture-command' }, { name: 'fixture-project-command' }] });
    expect(await audit()).toMatchObject({ mutations: 0, creates: 0, prompts: 0 });
  });
});

it('production fixture metadata contains no runtime aliases or browser React graph (no engine)', () => {
  type Dependency = { path: string; original?: string; external?: boolean };
  type Metafile = { inputs: Record<string, { imports: Dependency[] }>; outputs: Record<string, { imports: Dependency[] }> };
  const output = path.join(temporary, 'metadata'), metadata = path.join(output, 'graph.json');
  const result = spawnSync('bun', ['build', 'fixture.tsx', '--target=browser', '--external=nsh', '--external=nsh/*', '--metafile=' + metadata, '--outdir', output], { cwd: fixtureDirectory, encoding: 'utf8', timeout: 30_000 });
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
  const graph = JSON.parse(readFileSync(metadata, 'utf8')) as Metafile;
  const aliases = Object.entries(graph.inputs).flatMap(([file, details]) => details.imports.filter(item => item.original?.startsWith('@/')).map(item => ({ file, imported: item.original })));
  // Bun can resolve these, but NSH 0.4 leaves them as runtime imports. Preserve
  // the source module seam rather than feeding Bun-transformed JSX to NSH.
  expect(aliases).toEqual([]);
  const externals = Object.values(graph.outputs).flatMap(details => details.imports.filter(item => item.external && item.path !== 'nsh' && !item.path.startsWith('nsh/')));
  expect(externals).toEqual([]);
  const browserRuntime = Object.keys(graph.inputs).filter(file => /\/node_modules\/(?:\.bun\/)?(?:react(?:-dom)?(?:@|\/)|zustand(?:@|\/)|@tanstack\/react-query\/)/.test(file));
  expect(browserRuntime).toEqual([]);
  expect(Object.keys(graph.inputs)).toContain('../../application.tsx');
  const config = JSON.parse(readFileSync(path.join(fixtureDirectory, 'tsconfig.json'), 'utf8')) as { extends: string };
  expect(path.resolve(fixtureDirectory, config.extends)).toBe(path.join(directory, 'tsconfig.json'));
});

function stageBotApp() {
  const cwd = stageIsolatedNshRoot(directory, mkdtempSync(path.join(temporary, 'app-')));
  const config = JSON.parse(readFileSync(path.join(fixtureDirectory, 'nsh.json'), 'utf8'));
  writeFileSync(path.join(cwd, 'nsh.json'), JSON.stringify({ ...config, theme: './theme.json' }));
  const source = 'tests/bot-context-production/fixture.tsx';
  mkdirSync(path.dirname(path.join(cwd, source)), { recursive: true });
  copyFileSync(path.join(directory, source), path.join(cwd, source));
  writeFileSync(path.join(cwd, 'App.tsx'), "import './tests/bot-context-production/fixture.tsx';\n");
  return cwd;
}

it.skipIf(process.env.NSH_BOT_CONTEXT_PRODUCTION_BUNDLE !== '1')('production fixture ownbuild resolves all aliases before QuickJS bytecode compilation (no engine)', () => {
  const result = spawnSync(process.env.NSH_BIN || 'nsh', ['build', 'App.tsx', '--out', path.join(temporary, 'ownbuild')], { cwd: stageBotApp(), encoding: 'utf8', timeout: 60_000 });
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
}, 75_000);

// Only main may opt in during its serialized engine window. This worker runs
// the Node/VM cases above and never invokes NSH unless explicitly requested.
it.skipIf(process.env.NSH_BOT_CONTEXT_PRODUCTION_ENGINE !== '1')('public Projects → local selection → Back → Bots create preserves actual model/variant/directory without saving a bot', () => {
  const steps = [
    'await app.waitFor("text:Actual context project");',
    'await app.press("label:Project menu");',
    'await app.press("text:New Session");',
    'await app.waitFor("id:new-session-composer");',
    'await app.press("id:new-session-model");',
    'await app.waitFor("id:model-recents >> id:model-variant-fixture-claude-model");',
    'await app.press("id:model-recents >> id:model-variant-fixture-claude-model");',
    'await app.waitFor("id:model-recents >> id:model-effort-fixture-claude-model-high");',
    'await app.press("id:model-recents >> id:model-effort-fixture-claude-model-high");',
    'await app.waitFor("id:new-session-selection-search", { state: "gone" });',
    'await app.back();',
    'await app.press("label:Bots");',
    'await app.waitFor("id:assistant-onboarding");',
    'await app.press("text:Create bot");',
    'await app.waitUntil(() => app.value("id:features-bot-name") === "My assistant");',
    'await app.waitFor("text:Claude fixture");',
    'await app.waitFor("text:High");',
    'expect(app.shows("id:features-bot-defaults-error")).toBe(false);',
    'expect(app.texts()).not.toContain("GPT fixture");',
    'expect(app.texts()).not.toContain("Configuration decoy");',
    'await app.press("id:bot-context-production-audit");',
    'await app.waitUntil(() => app.texts().some(value => value.startsWith("bot-context-audit:")));',
    'const audit = JSON.parse(app.texts().find(value => value.startsWith("bot-context-audit:")).slice("bot-context-audit:".length));',
    'expect(audit.configDirectories).toEqual(["/fixture/other"]);',
    'expect(audit.catalogDirectories).toContain("/fixture/other");',
    'expect(audit.settingsReads).toBeGreaterThanOrEqual(1); expect(audit.recentWrites).toBe(1);',
    'expect(audit.mutations).toBe(0); expect(audit.creates).toBe(0); expect(audit.prompts).toBe(0);',
    'expect(audit.rejected).toEqual([]);',
    'expect(app.texts().join("\\n")).not.toMatch(/Unexpected new-session|Invalid assistant|ReferenceError|TypeError/);',
  ];
  // Engine expects the ESM createHost export, not the VM-only CJS wrapper.
  const engineHost = path.join(temporary, 'engine-host.js');
  const build = spawnSync('bun', ['build', 'tests/bot-context-production-host.js', '--target=browser', '--outfile', engineHost], { cwd: directory, encoding: 'utf8', timeout: 30_000 });
  expect(build.error, build.stdout + build.stderr).toBeUndefined();
  expect(build.status, build.stdout + build.stderr).toBe(0);
  const cwd = stageBotApp(), script = path.join(cwd, 'bot.test.ts');
  writeFileSync(script, [
    'import { expect, open, test } from "nsh/test";',
    'test("assistant defaults", async () => {',
    `const app = await open(${JSON.stringify(path.join(cwd, 'App.tsx'))}, { platform: "android" });`,
    ...steps,
    '});',
  ].join('\n'));
  const result = spawnSync(process.env.NSH_BIN || 'nsh', ['test', script, '--web-host', engineHost], { cwd, encoding: 'utf8', timeout: 60_000 });
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
}, 95_000);
