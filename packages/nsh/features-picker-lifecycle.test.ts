import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { expect, it } from 'vitest';
import { featurePickerFixture } from './tests/features-picker-fixture';
import { nativeLayoutDensity } from './native-density';
import { record } from './model';

it('the native sheet stays open after the previous selection acknowledgement and retains its variant', () => {
  const steps = [
    'await app.press("id:features-model-picker");',
    'await app.waitFor("id:model-variant-p0-m0-1");',
    'await app.press("id:model-variant-p0-m0-1");',
    'await app.waitFor("id:model-effort-p0-m0-1-high");',
    'await app.press("id:model-effort-p0-m0-1-high");',
    'await app.waitFor("id:features-model-picker >> text:Bulk 0-1");',
    'await app.waitUntil(() => !!app.storage()["picker.preferences"]);',
    'expect(JSON.parse(app.storage()["picker.preferences"]).recentModels[0]).toEqual({ providerID: "p0", modelID: "m0-1", variant: "high" });',
    'await app.press("id:features-model-picker");',
    'await app.waitUntil(() => !!app.storage()["picker.receipt"]);',
    'expect(JSON.parse(app.storage()["picker.receipt"])).toEqual({ writes: 1, selections: 1 });',
    'await app.waitFor("id:model-search");',
    'await app.keyboard.press("Escape");',
    'await app.waitFor("id:model-search", { state: "gone" });',
    'expect(app.shows("id:features-model-picker >> text:Bulk 0-1")).toBe(true);',
  ];
  const result = spawnSync(process.env.NSH_BIN || 'nsh', ['test', 'features-model-picker-fixture.tsx'], {
    cwd: fileURLToPath(new URL('.', import.meta.url)), input: steps.join('\n'), encoding: 'utf8', timeout: 60_000,
  });
  expect(result.status, result.stdout + result.stderr).toBe(0);
}, 75_000);

it.each([50, 100, 105, 200])('scales picker spacing at %s%% density', padding => {
  const scale = Math.sqrt(padding / 100);
  expect(nativeLayoutDensity(padding).pages.modelPicker).toEqual({ paddingHorizontal: 8 * scale, paddingBottom: 24 * scale, gap: 8 * scale });
});

it('a preference pre-read failure retains the original selection and retry across reload', async () => {
  let reads = 0;
  const writes: unknown[] = [];
  const { picker, selected, selections } = featurePickerFixture(async (_path, method = 'GET', body) => {
    if (method === 'GET' && ++reads === 2) throw new Error('pre-write read offline');
    if (method === 'PUT') writes.push(body);
    return {};
  });
  await picker.load();
  await picker.choose(selected);
  expect(selections).toEqual([selected]);
  expect(writes).toHaveLength(0);
  await picker.load();
  await picker.retry();
  expect(selections).toEqual([selected]);
  expect(writes).toEqual([{ recentModels: [selected] }]);
});

it('reconciles an unconfirmed favorite patch by GET only and compares its exact variant', async () => {
  let settings: Record<string, unknown> = {}, reads = 0;
  const writes: unknown[] = [];
  const { picker, selected, selections } = featurePickerFixture(async (_path, method = 'GET', body) => {
    if (method === 'PUT') { writes.push(body); throw new Error('favorite ACK unknown'); }
    reads++; return settings;
  });
  await picker.load();
  await picker.favorite(selected);
  expect(writes).toEqual([{ favoriteModels: [selected] }]);
  await picker.load();
  expect(reads).toBe(2);
  expect(picker.pending()).toBe(true);
  settings = { favoriteModels: [{ ...selected, variant: 'low' }] };
  await picker.retry();
  expect(picker.pending()).toBe(true);
  settings = record(writes[0]);
  await picker.retry();
  expect(picker.pending()).toBe(false);
  expect(writes).toHaveLength(1);
  expect(selections).toHaveLength(0);
});

it('retiring the captured editor fences an in-flight pre-read', async () => {
  let reads = 0, finish!: (value: unknown) => void;
  const writes: unknown[] = [];
  const { picker, selected, retire, selections } = featurePickerFixture(async (_path, method = 'GET', body) => {
    if (method === 'PUT') { writes.push(body); return {}; }
    if (++reads === 2) return new Promise(resolve => { finish = resolve; });
    return {};
  });
  await picker.load();
  const selection = picker.choose(selected);
  retire();
  finish({});
  await selection;
  await picker.load();
  await picker.retry();
  expect(reads).toBe(2);
  expect(writes).toHaveLength(0);
  expect(selections).toEqual([selected]);
});

it('a late ACK cannot repeat a selection or write after reload', async () => {
  let reads = 0, finish!: (value: unknown) => void, admitted!: () => void;
  const started = new Promise<void>(resolve => { admitted = resolve; });
  const writes: unknown[] = [];
  const { picker, selected, selections } = featurePickerFixture(async (_path, method = 'GET', body) => {
    if (method === 'PUT') {
      writes.push(body);
      return new Promise(resolve => { finish = resolve; admitted(); });
    }
    reads++; return {};
  });
  await picker.load();
  const selection = picker.choose(selected);
  await started;
  await picker.load();
  await picker.choose(selected);
  expect(reads).toBe(2);
  expect(picker.busy()).toBe(true);
  finish({});
  await selection;
  expect(picker.busy()).toBe(false);
  expect(writes).toHaveLength(1);
  expect(selections).toEqual([selected]);
});
