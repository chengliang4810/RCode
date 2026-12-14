import { expect, it, vi } from 'vitest';

const disk = vi.hoisted(() => ({ values: new Map<string, string>(), get: vi.fn(), set: vi.fn() }));
vi.mock('nsh', () => ({ Storage: {
  getItem: disk.get.mockImplementation(async (key: string) => disk.values.get(key) ?? null),
  setItem: disk.set.mockImplementation(async (key: string, value: string) => { disk.values.set(key, value); }),
} }));
import { localCompatibilityPreferences } from './local-compatibility-preferences';

it('uses NSH Storage for the iOS flag without touching old brand data', async () => {
  const changes = vi.fn(), key = 'sidebar-brand-transport-v1.opaque-route';
  disk.values.set(key, '{"sidebarBrandName":"Legacy"}');
  const flag = localCompatibilityPreferences.openIosNativeUi({ current: () => true, changed: changes });
  await flag.save({ iosNativeUiEnabled: true });
  flag.dispose();
  const reopened = localCompatibilityPreferences.openIosNativeUi({ current: () => true, changed: changes });
  expect(await reopened.load()).toEqual({ iosNativeUiEnabled: true });
  expect(disk.get.mock.calls).toEqual([['ios-native-ui-compat-v1'], ['ios-native-ui-compat-v1']]);
  expect(disk.set.mock.calls).toEqual([['ios-native-ui-compat-v1', '{"iosNativeUiEnabled":true}']]);
  expect(disk.values.get(key)).toBe('{"sidebarBrandName":"Legacy"}');
  reopened.dispose();
});
