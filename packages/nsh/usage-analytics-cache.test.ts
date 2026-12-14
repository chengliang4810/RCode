import type { UsageAnalyticsResponse } from './shared/types/usageAnalytics';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createTestNshRuntime } from './kit/test-signals';

const testNsh = vi.hoisted(() => ({ rt: null as ReturnType<typeof createTestNshRuntime> | null }));

vi.mock('nsh', () => ({
  signal: (...args: unknown[]) => ((testNsh.rt ??= createTestNshRuntime()).signal as (...a: unknown[]) => unknown)(...args),
  computed: (...args: unknown[]) => ((testNsh.rt ??= createTestNshRuntime()).computed as (...a: unknown[]) => unknown)(...args),
  effect: (...args: unknown[]) => ((testNsh.rt ??= createTestNshRuntime()).effect as (...a: unknown[]) => unknown)(...args),
  batch: (...args: unknown[]) => ((testNsh.rt ??= createTestNshRuntime()).batch as (...a: unknown[]) => unknown)(...args),
  untracked: (...args: unknown[]) => ((testNsh.rt ??= createTestNshRuntime()).untracked as (...a: unknown[]) => unknown)(...args),
  cleanup: (...args: unknown[]) => ((testNsh.rt ??= createTestNshRuntime()).cleanup as (...a: unknown[]) => unknown)(...args),
  lifecycle: () => (testNsh.rt ??= createTestNshRuntime()).lifecycle(),
  host: { on: (...args: unknown[]) => ((testNsh.rt ??= createTestNshRuntime()).host.on as (...a: unknown[]) => unknown)(...args) },
  Storage: {
    getItem: (key: string) => (testNsh.rt ??= createTestNshRuntime()).Storage.getItem(key),
    setItem: (key: string, value: string) => (testNsh.rt ??= createTestNshRuntime()).Storage.setItem(key, value),
    removeItem: (key: string) => (testNsh.rt ??= createTestNshRuntime()).Storage.removeItem(key),
  },
}));
vi.mock('./state', () => ({ app: { connection: () => null, runtimeScope: () => null }, epoch: () => 0, captureHostOperation: () => ({ scope: null, generation: 0, current: () => false, request: async () => ({}) }) }));
vi.mock('./confirm-dialog', () => ({ showNativeConfirm: async () => ({ action: 'cancel' }) }));
vi.mock('./runtime', () => ({ observeRemoteEvents: () => () => {} }));

import {
  readCachedUsageAnalytics, writeCachedUsageAnalytics, retireUsageInsightsAuthorization,
  usageHostCacheKey,
  usageHostCacheKeyFromLane,
} from './usage-insights-cache';
describe('NSH usage analytics host cache', () => {
  beforeEach(() => {
    testNsh.rt = createTestNshRuntime();
  });

  it('retires only the revoked credentials’ analytics', async () => {
    const host = { id: 'workstation', url: 'http://localhost' };
    const current = usageHostCacheKey({ ...host, authorizationID: 'new' });
    const previous = usageHostCacheKey({ ...host, authorizationID: 'old' });
    const stats = { summary: { costUsd: 3.5 } } as UsageAnalyticsResponse;
    for (const key of [current, previous]) writeCachedUsageAnalytics(key, 'today', stats);
    await retireUsageInsightsAuthorization(host.id, 'old');
    expect(readCachedUsageAnalytics(previous, 'today')).toBeNull();
    expect(readCachedUsageAnalytics(current, 'today')).toBe(stats);
    await retireUsageInsightsAuthorization(host.id, 'new');
  });

  it('keeps authorized usage keys stable and rejects retired project scopes', () => {
    const conn = { id: 'host-a', url: 'http://127.0.0.1:3456', authorizationID: 'auth-1' };
    const laneKey = JSON.stringify([conn, null]);
    expect(usageHostCacheKey(conn)).toBe(usageHostCacheKeyFromLane(laneKey));

    const remote = { hubId: 'hub-1', hostId: 'remote-node', instanceId: 'inst-9', scopeGeneration: 2 };
    const remoteLaneKey = JSON.stringify([conn, remote]);
    expect(usageHostCacheKeyFromLane(remoteLaneKey)).toBeNull();
    expect(usageHostCacheKeyFromLane(JSON.stringify(conn))).toBe(usageHostCacheKey(conn));

    const connWithoutAuth = { id: 'host-a', url: 'http://127.0.0.1:3456' };
    expect(usageHostCacheKey(connWithoutAuth)).toBe(
      usageHostCacheKeyFromLane(JSON.stringify([{ id: 'host-a', url: 'http://127.0.0.1:3456', authorizationID: null }, null])),
    );
  });

});
