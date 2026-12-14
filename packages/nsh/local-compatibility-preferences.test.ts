import { expect, it, vi } from 'vitest';
import { createLocalCompatibilityPreferences, iosNativeUiPreferenceKey } from './local-compatibility-preferences-core';

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>(done => { resolve = done; });
  return { promise, resolve };
}
function fixture() {
  const disk = new Map<string, string>(), changes = vi.fn();
  const get = vi.fn(async (key: string) => disk.get(key) ?? null);
  const set = vi.fn(async (key: string, value: string) => { disk.set(key, value); });
  const preferences = createLocalCompatibilityPreferences({ get, set });
  let active = true;
  return { disk, changes, get, set,
    active(value: boolean) { active = value; },
    ios: () => preferences.openIosNativeUi({ current: () => active, changed: changes }),
  };
}

it('an already dispatched write stays on its captured key and serializes before a replacement owner reads', async () => {
  const f = fixture(), write = deferred<void>(), entered = deferred<void>();
  f.set.mockImplementationOnce(async (key, value) => { entered.resolve(); await write.promise; f.disk.set(key, value); });
  const old = f.ios(), saving = old.save({ iosNativeUiEnabled: true });
  await entered.promise; old.dispose(); const replacement = f.ios(), loading = replacement.load();
  expect(f.get).toHaveBeenCalledTimes(1);
  write.resolve(); await expect(saving).rejects.toThrow('stale');
  expect(await loading).toEqual({ iosNativeUiEnabled: true });
  expect(f.changes).toHaveBeenCalledTimes(1);
});

it('queued saves capture drafts and read before every write, and a replaced/disposed owner cannot dispatch queued work', async () => {
  const f = fixture(), owner = f.ios(), draft = { iosNativeUiEnabled: true };
  const saved = owner.save(draft); draft.iosNativeUiEnabled = false;
  expect(await saved).toEqual({ iosNativeUiEnabled: true });
  const events: string[] = [];
  f.get.mockImplementation(async key => { events.push('read'); return f.disk.get(key) ?? null; });
  f.set.mockImplementation(async (key, value) => { events.push('write'); f.disk.set(key, value); });
  await Promise.all([owner.save({ iosNativeUiEnabled: false }), owner.save({ iosNativeUiEnabled: true })]);
  expect(events).toEqual(['read', 'write', 'read', 'write']);
  const stale = owner.save({ iosNativeUiEnabled: true }); f.ios();
  await expect(stale).rejects.toThrow('stale');
  const newOwner = f.ios(); newOwner.dispose(); await expect(newOwner.load()).rejects.toThrow('stale');
});

it('the iOS compatibility flag defaults only after a valid read, persists true and false, and is device-wide across owners', async () => {
  const f = fixture(), owner = f.ios(); expect(owner.snapshot()).toBeNull();
  expect(await owner.load()).toEqual({ iosNativeUiEnabled: false });
  f.disk.set(iosNativeUiPreferenceKey, '{}');
  expect(await owner.load()).toEqual({ iosNativeUiEnabled: false });
  expect(f.set).not.toHaveBeenCalled();
  await owner.save({ iosNativeUiEnabled: true }); owner.dispose();
  const reopened = f.ios(); expect(await reopened.load()).toEqual({ iosNativeUiEnabled: true });
  await reopened.save({ iosNativeUiEnabled: false });
  expect(await f.ios().load()).toEqual({ iosNativeUiEnabled: false });
  expect([...f.disk.keys()]).toEqual([iosNativeUiPreferenceKey]);
});

it('flag corruption, invalid drafts, read/write errors and inactive owners never publish a false default or overwrite prior', async () => {
  const f = fixture(), owner = f.ios(); await owner.save({ iosNativeUiEnabled: true });
  const prior = owner.snapshot(); f.set.mockClear(); f.changes.mockClear();
  for (const raw of ['broken', '[]', '{"iosNativeUiEnabled":"false"}', '{"iosNativeUiEnabled":0}', '{"iosNativeUiEnabled":null}']) {
    f.disk.set(iosNativeUiPreferenceKey, raw);
    await expect(owner.load()).rejects.toThrow('invalid');
    await expect(owner.save({ iosNativeUiEnabled: false })).rejects.toThrow('invalid');
    expect(owner.snapshot()).toBe(prior);
  }
  f.disk.set(iosNativeUiPreferenceKey, JSON.stringify(prior));
  await expect(owner.save({ iosNativeUiEnabled: 'false' as never })).rejects.toThrow('invalid');
  f.get.mockRejectedValueOnce(new Error('disk')); await expect(owner.load()).rejects.toThrow('read_failed');
  f.set.mockRejectedValueOnce(new Error('disk')); await expect(owner.save({ iosNativeUiEnabled: false })).rejects.toThrow('write_failed');
  expect(owner.snapshot()).toBe(prior); expect(f.changes).not.toHaveBeenCalled();
  f.active(false); await expect(owner.save({ iosNativeUiEnabled: false })).rejects.toThrow('stale');
  f.active(true); expect(await owner.save({ iosNativeUiEnabled: false })).toEqual({ iosNativeUiEnabled: false });
});
