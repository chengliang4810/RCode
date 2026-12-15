import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { afterAll, beforeAll, expect, test } from 'vitest';

const directory = path.dirname(fileURLToPath(import.meta.url));
let temporary: string, fixture: string, largeFixture: string;
beforeAll(() => {
  const scratch = path.join(directory, '.nsh');
  mkdirSync(scratch, { recursive: true });
  temporary = mkdtempSync(path.join(scratch, 'model-picker-test-'));
  fixture = path.join(temporary, 'host.js');
  // NSH's headless host is one self-contained entry, without URL or module-loader APIs.
  writeFileSync(fixture, `export function createHost() {
    let selection = { providerID: 'fixture', id: 'current', variant: 'low' };
    let recentFailed = false, modelWrites = 0, catalogReads = 0;
    let settings = { unrelated: 'preserve', hiddenModels: [{ providerID: 'fixture', modelID: 'hidden' }], favoriteModels: [], recentModels: [{ providerID: 'other', modelID: 'second', variant: 'high' }] };
    return { call(name, input) {
      if (name !== 'runtime.request') throw new Error('Unexpected bridge call');
      if (input.method !== 'GET' && (input.expectedHost?.hostID !== 'fixture-host' || input.expectedHost?.lease !== 'fixture-lease')) throw new Error('Missing synthetic write authority');
      const pathname = input.path.split('?')[0];
      if (pathname === '/api/config/catalog/providers') return { status: 200, body: { schemaVersion: 1, providers: [
        { id: 'fixture', name: 'Fixture provider', logo: ++catalogReads === 1 ? 'deepseek' : 'google', models: { current: { id: 'current', name: 'Current native model', variants: { low: {}, high: {} }, capabilities: { reasoning: true, toolcall: true, input: { image: true, pdf: true } }, limit: { context: 400000 } }, hidden: { id: 'hidden', name: 'Hidden model' } } },
        { id: 'other', name: 'Other provider', models: { second: { id: 'second', name: 'Second native model', variants: { low: {}, high: {} } } } },
        { id: 'openai', name: 'OpenAI', models: { overflow: { id: 'overflow', name: 'Overflow model', variants: { high: {}, one: {}, low: {}, medium: {}, xhigh: {}, two: {}, three: {}, four: {}, ultra: {} } } } }
      ] } };
      if (pathname === '/api/session/test-session') return { status: 200, body: { id: 'test-session', model: selection } };
      if (pathname === '/api/session/test-session/model') {
        modelWrites++;
        if (modelWrites > 1) throw new Error('Selection must not be resent after recent failure');
        selection = input.body.model;
        if (!(selection.id === 'second' && selection.providerID === 'other' && selection.variant === 'high') && !(selection.id === 'overflow' && selection.providerID === 'openai' && selection.variant === 'ultra')) throw new Error('Wrong exact model or remembered variant');
        return { status: 200, body: {} };
      }
      if (pathname === '/api/config/settings') {
        if (input.method === 'PUT') {
          if (Object.keys(input.body).some(key => key !== 'favoriteModels' && key !== 'recentModels')) throw new Error('Unrelated settings overwrite');
          if (input.body.recentModels && !recentFailed) { recentFailed = true; return { status: 503, body: { message: 'Retry recent only' } }; }
          settings = { ...settings, ...input.body };
        }
        return { status: 200, body: settings };
      }
      throw new Error('Unexpected picker wire ' + pathname);
    } };
  }`);
  largeFixture = path.join(temporary, 'large-host.js');
  writeFileSync(largeFixture, `export function createHost() {
    const providers = Array.from({ length: 20 }, (_, p) => ({ id: 'p' + p, name: 'Provider ' + p, models: Object.fromEntries(Array.from({ length: 20 }, (_, m) => {
      const id = 'm' + p + '-' + m;
      return [id, { id, name: 'Bulk ' + p + '-' + m, variants: { low: {}, high: {} }, limit: { context: 200000 } }];
    })) }));
    return { call(name, input) {
      const pathname = input.path.split('?')[0];
      const body = pathname === '/api/config/catalog/providers' ? { schemaVersion: 1, providers }
        : pathname === '/api/session/test-session' ? { id: 'test-session', model: { providerID: 'p0', id: 'm0-0' } } : {};
      return { status: 200, body };
    } };
  }`);
});
afterAll(() => { if (temporary) rmSync(temporary, { recursive: true, force: true }); });

function run(steps: string[], host = fixture) {
  const result = spawnSync(process.env.NSH_BIN || 'nsh', ['test', 'chat-models-fixture.tsx', '--web-host', host], { cwd: directory, encoding: 'utf8', timeout: 60_000, input: steps.join('\n') });
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
}
test('native sheet navigates provider sections, disables the rail during flat search, and persists favorites', () => {
  run([
    'await app.press("id:open-model");',
    'await app.waitFor("id:model-fixture-current");',
    'expect(app.texts()).toContain("400k ctx");',
    'expect(app.spanStyle("id:model-provider-group-fixture >> text:400k ctx").fontSize).toBe(12);',
    'expect(app.spanStyle("id:model-provider-group-fixture >> text:Current native model").fontSize).toBe(14);',
    'expect(app.spanStyle("id:model-provider-group-fixture >> text:Current native model").fontWeight).toBe(500);',
    'expect(app.spanStyle("id:model-provider-group-fixture >> text:Fixture provider").fontSize).toBe(12);',
    'expect(app.shows("id:model-fixture-hidden")).toBe(false);',
    'expect(app.accessibility("id:model-rail-all").selected).toBe(true);',
    'await app.press("id:model-provider-fixture");',
    'await app.press("id:model-provider-other");',
    'expect(app.accessibility("id:model-provider-other").selected).toBe(true);',
    'await app.press("id:model-provider-group-other >> id:model-variant-other-second");',
    'await app.waitFor("id:model-provider-group-other >> id:model-effort-other-second-high");',
    'await app.press("id:model-provider-group-other >> id:model-favorite-other-second");',
    'await app.waitFor("text:Favorites");',
    'await app.back();',
    'await app.waitFor("id:open-model");',
    'await app.press("id:open-model");',
    'await app.waitFor("text:Favorites");',
    'await app.type("id:model-search", "second");',
    'await app.waitUntil(() => !app.shows("id:model-fixture-current"));',
    'expect(app.enabled("id:model-rail-all")).toBe(false);',
    'expect(app.enabled("id:model-provider-other")).toBe(false);',
    'expect(app.shows("id:model-provider-group-other")).toBe(false);',
    'expect(app.texts()).toContain("Second native model");',
    'await app.press("id:model-search-clear");',
    'expect(app.value("id:model-search")).toBe("");',
    'await app.waitFor("id:model-fixture-current");',
    'expect(app.accessibility("id:model-rail-all").selected).toBe(true);',
  ]);
}, 75_000);
test('desktop provider selection filters compact rows without shortcuts', () => {
  const script = path.join(temporary, 'desktop-provider.test.ts');
  writeFileSync(script, `import { expect, open, test } from 'nsh/test';
test('desktop provider selection', async () => {
  const app = await open(${JSON.stringify(path.join(directory, 'chat-models-fixture.tsx'))}, { platform: 'windows' });
  try {
    await app.press('id:open-model');
    await app.waitFor('id:model-fixture-current');
    expect(app.accessibility('id:model-provider-fixture').selected).toBe(true);
    expect(app.shows('id:model-rail-all')).toBe(false);
    expect(app.shows('id:model-provider-fixture >> id:provider-logo-deepseek')).toBe(true);
    expect(app.shows('id:model-favorite-fixture-current')).toBe(false);
    expect(app.shows('id:model-other-second')).toBe(false);
    expect(app.texts()).toContain('400K');
    await app.hover('id:model-fixture-current');
    await app.wait(550);
    expect(app.shows('id:model-detail-tooltip')).toBe(false);
    expect(app.shows('id:model-vision-fixture-current')).toBe(true);
    expect(app.shows('id:model-variant-fixture-current')).toBe(false);
    expect(app.layout('id:model-fixture-current')!.height).toBeLessThan(34);
    await app.press('id:model-provider-other');
    await app.waitFor('id:model-other-second');
    expect(app.shows('id:model-fixture-current')).toBe(false);
    expect(app.accessibility('id:model-provider-other').selected).toBe(true);
    expect(app.texts()).toContain('Manage providers');
    expect(app.layout('id:model-picker-footer')!.height).toBe(34);
    expect(app.layout('id:model-picker-add-provider')!.height).toBe(22);
    await app.press('id:model-picker-add-provider');
    await app.waitFor('id:fixture-providers-opened');
    await app.press('id:open-model');
    await app.waitFor('id:model-provider-fixture >> id:provider-logo-google');
    expect(app.shows('id:model-provider-fixture >> id:provider-logo-deepseek')).toBe(false);
  } finally { app.dispose(); }
});`);
  const result = spawnSync(process.env.NSH_BIN || 'nsh', ['test', script, '--web-host', fixture], { cwd: directory, encoding: 'utf8', timeout: 60_000 });
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
}, 75_000);
test('desktop thinking picker uses real options and changes effort independently', () => {
  const script = path.join(temporary, 'desktop-thinking.test.ts');
  writeFileSync(script, `import { expect, open, test } from 'nsh/test';
test('desktop thinking picker', async () => {
  const app = await open(${JSON.stringify(path.join(directory, 'controlled-model-picker-fixture.tsx'))}, { platform: 'windows', clock: {} });
  try {
    await app.setViewport(320, 720);
    await app.waitFor('id:regular-variant >> text:Low');
    const effort = app.layout('id:narrow-variant')!;
    const model = app.layout('id:narrow')!;
    expect(model.x + model.width).toBeLessThanOrEqual(effort.x + 1);
    expect(effort.x + effort.width).toBeLessThanOrEqual(217);
    expect(app.shows('id:summary-variant')).toBe(false);
    await app.press('id:regular-variant');
    await app.waitFor('id:regular-variant-slider');
    expect(app.layout('id:regular-variant-slider')!.width).toBeGreaterThan(170);
    await app.waitFor('id:regular-variant-thumb');
    app.clock.pause();
    const left = app.layout('id:regular-variant-thumb')!.x;
    const offset = () => app.layout('id:regular-variant-thumb')!.x - left;
    await app.drag('id:regular-variant-thumb', { x: 70, y: 0 });
    const released = offset();
    expect(released).toBeGreaterThan(30);
    await app.clock.runFor(80);
    expect(offset()).toBeGreaterThan(0);
    expect(offset()).toBeLessThan(released);
    await app.clock.runFor(180);
    expect(Math.abs(offset())).toBeLessThan(1);
    expect(app.shows('text:Selection first/none')).toBe(true);
    await app.drag('id:regular-variant-thumb', { x: 115, y: 0 });
    await app.waitFor('text:Selection first/high');
    await app.clock.runFor(260);
    expect(offset()).toBeGreaterThan(150);
    await app.keyboard.press('home');
    await app.clock.runFor(80);
    expect(offset()).toBeGreaterThan(0);
    expect(offset()).toBeLessThan(150);
    await app.clock.runFor(160);
    app.clock.resume();
    await app.waitFor('text:Selection first/low');
    await app.keyboard.press('right');
    await app.waitFor('text:Selection first/high');
    await app.keyboard.press('left');
    await app.waitFor('text:Selection first/low');
    await app.keyboard.press('end');
    await app.waitFor('text:Selection first/high');
    await app.keyboard.press('escape');
    await app.press('id:regular');
    await app.waitFor('id:model-local-second');
    await app.press('id:model-local-second');
    await app.waitFor('text:Selection second/low');
    await app.press('id:regular');
    await app.waitFor('id:model-local-single');
    await app.press('id:model-local-single');
    await app.waitFor('text:Selection single/medium');
    expect(app.shows('id:regular-variant')).toBe(true);
    expect(app.accessibility('id:regular-variant').role).not.toBe('button');
    await app.press('id:regular');
    await app.waitFor('id:model-local-plain');
    await app.press('id:model-local-plain');
    await app.waitFor('text:Selection plain/none');
    expect(app.shows('id:regular-variant')).toBe(false);
  } finally { app.dispose(); }
});`);
  const result = spawnSync(process.env.NSH_BIN || 'nsh', ['test', script, '--web-host', fixture], { cwd: directory, encoding: 'utf8', timeout: 60_000 });
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
}, 75_000);
test('Android model rows use smaller text and less vertical space than iOS', () => {
  const script = path.join(temporary, 'model-row-layout.test.ts');
  writeFileSync(script, `import { expect, open, test } from 'nsh/test';
test('Android model row density', async () => {
  const entry = ${JSON.stringify(path.join(directory, 'chat-models-fixture.tsx'))};
  async function measure(platform: 'android' | 'ios') {
    const app = await open(entry, { platform });
    try {
      await app.press('id:open-model');
      const providerRow = 'id:model-provider-group-fixture >> id:model-fixture-current';
      const recentRow = 'id:model-recents >> id:model-other-second';
      await app.waitFor(providerRow);
      await app.waitFor(recentRow);
      return {
        providerRowHeight: app.layout(providerRow)?.height,
        recentRowHeight: app.layout(recentRow)?.height,
        title: app.spanStyle(providerRow + ' >> text:Current native model')?.fontSize,
        context: app.spanStyle(providerRow + ' >> text:400k ctx')?.fontSize,
      };
    } finally { app.dispose(); }
  }
  const ios = await measure('ios');
  const android = await measure('android');
  expect(android.providerRowHeight).toBeLessThan(ios.providerRowHeight!);
  expect(android.recentRowHeight).toBeLessThan(ios.recentRowHeight!);
  expect(android.title).toBeLessThan(ios.title!);
  expect(android.context).toBeLessThan(ios.context!);
});`);
  const result = spawnSync(process.env.NSH_BIN || 'nsh', ['test', script, '--web-host', fixture], { cwd: directory, encoding: 'utf8', timeout: 60_000 });
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
}, 75_000);
test('a 400-model catalog mounts only the rows near the viewport when opened, jumped, scrolled and searched', () => {
  run([
    'const rows = () => app.texts().filter(text => text.startsWith("Bulk ")).length;',
    'await app.press("id:open-model");',
    'await app.waitFor("id:model-provider-group-p0 >> id:model-p0-m0-0");',
    'const bounded = () => { expect(rows()).toBeGreaterThan(5); expect(rows()).toBeLessThan(60); };',
    'bounded();',
    'await app.press("id:model-provider-p12");',
    'await app.waitFor("id:model-provider-group-p12 >> id:model-p12-m12-0");',
    'expect(app.accessibility("id:model-provider-p12").selected).toBe(true);',
    'await app.press("id:model-variant-p12-m12-1");',
    'await app.waitFor("id:model-effort-p12-m12-1-high");',
    'await app.scroll("id:model-results", 1000);',
    'bounded();',
    'expect(app.accessibility("id:model-provider-p12").selected).toBe(true);',
    'await app.scroll("id:model-results", 1000);',
    'expect(app.accessibility("id:model-provider-p13").selected).toBe(true);',
    'await app.type("id:model-search", "bulk");',
    'await app.waitFor("id:model-p0-m0-0");',
    'bounded();',
    'await app.scroll("id:model-results", 3000);',
    'await app.type("id:model-search", " 7-");',
    'await app.waitFor("id:model-p7-m7-0");',
    'bounded();',
    'await app.press("id:model-search-clear");',
    'await app.waitFor("id:model-recents >> id:model-p0-m0-0");',
    'bounded();',
    'await app.press("id:model-provider-p15");',
    'await app.waitFor("id:model-provider-group-p15 >> id:model-p15-m15-0");',
  ], largeFixture);
}, 75_000);
test('Chinese context has no number-unit whitespace and uses the mobile metadata text size', () => {
  run([
    'await app.press("id:fixture-chinese");',
    'await app.press("id:open-model");',
    'await app.waitFor("text:40万 ctx");',
    'await app.waitFor("id:model-variant-fixture-current >> text:低");',
    'await app.press("id:model-provider-group-fixture >> id:model-variant-fixture-current");',
    'await app.waitFor("id:model-effort-fixture-current-high >> text:高");',
    'expect(app.texts()).not.toContain("40 万 ctx");',
    'expect(app.spanStyle("id:model-provider-group-fixture >> text:40万 ctx").fontSize).toBe(12);',
  ]);
}, 75_000);
test('a failed recent-write closes the sheet silently and never resends the successful model write', () => {
  run([
    'await app.press("id:open-model");',
    'await app.waitFor("id:model-recents >> id:model-other-second");',
    'await app.press("id:model-recents >> id:model-other-second");',
    'await app.waitFor("id:open-model");',
    'expect(app.shows("id:model-picker-error")).toBe(false);',
    'expect(app.texts().join("\\n")).not.toMatch(/Retry recent only/);',
  ]);
}, 75_000);
test('overflow has seven inline variants plus Default, a full secondary list, back and close; choosing closes without waiting on recents', () => {
  run([
    'await app.press("id:open-model");',
    'await app.waitFor("id:model-provider-openai");',
    'expect(app.shows("id:provider-logo-openai")).toBe(true);',
    'await app.press("id:model-provider-openai");',
    'await app.press("id:model-provider-group-openai >> id:model-variant-openai-overflow");',
    'await app.waitFor("id:model-effort-openai-overflow-more");',
    'expect(app.shows("id:model-effort-openai-overflow-ultra")).toBe(true);',
    'expect(app.shows("id:model-effort-openai-overflow-two")).toBe(true);',
    'expect(app.shows("id:model-effort-openai-overflow-three")).toBe(false);',
    'expect(app.shows("id:model-effort-openai-overflow-four")).toBe(false);',
    'await app.press("id:model-effort-openai-overflow-more");',
    'await app.waitFor("id:model-variant-option-ultra");',
    'expect(app.shows("id:model-search")).toBe(false);',
    'await app.press("id:model-variant-back");',
    'await app.waitFor("id:model-search");',
    'await app.press("id:model-effort-openai-overflow-more");',
    'await app.press("id:model-variant-option-ultra");',
    'await app.waitFor("id:open-model");',
    'expect(app.shows("id:model-picker-error")).toBe(false);',
    'expect(app.texts().join("\\n")).not.toMatch(/Retry recent only/);',
  ]);
}, 75_000);
test('new-session picker uses the same branded overflow page and search clear, then closes without session writes', () => {
  run([
    'await app.press("id:open-new-model");',
    'await app.waitFor("id:model-provider-openai");',
    'await app.type("id:new-session-selection-search", "overflow");',
    'await app.waitFor("id:model-openai-overflow");',
    'await app.press("id:model-variant-openai-overflow");',
    'await app.waitFor("id:model-effort-openai-overflow-more");',
    'await app.press("id:model-search-clear");',
    'expect(app.value("id:new-session-selection-search")).toBe("");',
    'expect(app.shows("id:model-effort-openai-overflow-more")).toBe(false);',
    'await app.press("id:model-provider-openai");',
    'await app.press("id:model-variant-openai-overflow");',
    'await app.press("id:model-effort-openai-overflow-more");',
    'await app.waitFor("id:model-variant-option-ultra");',
    'await app.press("id:model-variant-back");',
    'await app.waitFor("id:new-session-selection-search");',
    'await app.press("id:model-effort-openai-overflow-more");',
    'await app.press("id:model-variant-option-ultra");',
    'await app.waitFor("id:open-new-model");',
    'expect(app.shows("id:model-picker-error")).toBe(false);',
  ]);
}, 75_000);

test('unavailable catalog renders centered SVG banner and retry action without stray rail or search-empty copy, then recovers on retry', () => {
  const unavailableHost = path.join(temporary, 'unavailable-host.js');
  writeFileSync(unavailableHost, `export function createHost() {
    let providerCalls = 0;
    return { call(name, input) {
      if (name !== 'runtime.request') throw new Error('Unexpected bridge call');
      const pathname = input.path.split('?')[0];
      if (pathname === '/api/config/catalog/providers') {
        if (++providerCalls === 1) return { status: 400, body: { error: 'Directory not found' } };
        return { status: 200, body: { schemaVersion: 1, providers: [{ id: 'fixture', name: 'Fixture provider', models: { current: { id: 'current', name: 'Recovered model' } } }] } };
      }
      if (pathname === '/api/config/settings') return { status: 200, body: { favoriteModels: [], recentModels: [] } };
      if (pathname === '/api/session/test-session') return { status: 200, body: { id: 'test-session', model: { providerID: 'fixture', id: 'current' } } };
      throw new Error('Unexpected picker wire ' + pathname);
    } };
  }`);
  run([
    'await app.press("id:open-model");',
    'await app.waitFor("id:model-picker-empty-artwork");',
    'await app.waitFor("id:model-picker-error");',
    'expect(app.shows("id:model-picker-retry")).toBe(true);',
    'expect(app.shows("id:model-rail-all")).toBe(false);',
    'expect(app.shows("id:model-search")).toBe(false);',
    'expect(app.texts()).not.toContain("No providers or models match your search.");',
    'await app.press("id:model-picker-retry");',
    'await app.waitFor("id:model-fixture-current");',
    'expect(app.shows("id:model-picker-error")).toBe(false);',
    'expect(app.shows("id:model-rail-all")).toBe(true);',
  ], unavailableHost);
}, 75_000);

test('empty catalog shows centered SVG illustration with add-provider guidance action and no search-empty copy', () => {
  const emptyHost = path.join(temporary, 'empty-host.js');
  writeFileSync(emptyHost, `export function createHost() {
    return { call(name, input) {
      if (name !== 'runtime.request') throw new Error('Unexpected bridge call');
      const pathname = input.path.split('?')[0];
      if (pathname === '/api/config/catalog/providers') return { status: 200, body: { schemaVersion: 1, providers: [] } };
      if (pathname === '/api/config/settings') return { status: 200, body: { favoriteModels: [], recentModels: [] } };
      if (pathname === '/api/session/test-session') return { status: 200, body: { id: 'test-session', model: {} } };
      throw new Error('Unexpected picker wire ' + pathname);
    } };
  }`);
  run([
    'await app.press("id:open-model");',
    'await app.waitFor("id:model-picker-empty-artwork");',
    'await app.waitFor("id:model-picker-empty");',
    'expect(app.shows("id:model-picker-open-providers")).toBe(true);',
    'expect(app.shows("id:model-rail-all")).toBe(false);',
    'expect(app.shows("id:model-search")).toBe(false);',
    'expect(app.texts()).not.toContain("No providers or models match your search.");',
    'await app.press("id:model-picker-open-providers");',
    'await app.waitFor("id:fixture-providers-opened");',
  ], emptyHost);
}, 75_000);

test('search with no matches shows centered SVG illustration and clear-search action that restores models', () => {
  run([
    'await app.press("id:open-model");',
    'await app.waitFor("id:model-fixture-current");',
    'await app.type("id:model-search", "zzz-nonexistent-model");',
    'await app.waitFor("id:model-picker-search-empty");',
    'expect(app.shows("id:model-picker-empty-artwork")).toBe(true);',
    'expect(app.shows("id:model-picker-clear-search")).toBe(true);',
    'expect(app.shows("id:model-rail-all")).toBe(false);',
    'expect(app.shows("id:model-search")).toBe(true);',
    'await app.press("id:model-picker-clear-search");',
    'await app.waitFor("id:model-fixture-current");',
    'expect(app.value("id:model-search")).toBe("");',
    'expect(app.shows("id:model-rail-all")).toBe(true);',
  ]);
}, 75_000);
