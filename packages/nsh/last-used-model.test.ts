import { expect, it, vi } from 'vitest';
const disk = vi.hoisted(() => new Map<string, string>());
vi.mock('nsh', () => ({ Storage: {
  getItem: async (key: string) => disk.get(key) ?? null,
  setItem: async (key: string, value: string) => { disk.set(key, value); },
} }));

it('persists the most recent accepted send, ignoring unsent choices and late acknowledgements', async () => {
  const store = await import('./last-used-model');
  const a = { providerID: 'p', id: 'one', variant: 'high' };
  const b = { providerID: 'p', id: 'two' };
  const first = store.stampModel(a);
  expect(await store.lastUsedModel()).toBeUndefined();
  await store.rememberAdmittedModel(first);
  const failed = store.stampModel(b);
  expect(await store.lastUsedModel()).toEqual(a);
  await store.rememberAdmittedModel(store.stampModel(b));
  await store.rememberAdmittedModel({ ...failed, id: 'late' });
  vi.resetModules();
  expect(await (await import('./last-used-model')).lastUsedModel()).toEqual(b);
});
