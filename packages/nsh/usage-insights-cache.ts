import { Storage } from 'nsh';
import type { UsageAnalyticsResponse } from './shared/types/usageAnalytics';
type AnalyticsEntry = [string, UsageAnalyticsResponse];
interface UsageInsightsSnapshot { analytics: AnalyticsEntry[] }

const STORAGE_PREFIX = 'gcode.mobile.usageInsights.v1.';
const AUTH_INDEX_PREFIX = `${STORAGE_PREFIX}auth.`;
const MAX_SNAPSHOTS = 16;
const MAX_ANALYTICS_ENTRIES = 6;
const WRITE_DELAY_MS = 800;

const snapshots = new Map<string, UsageInsightsSnapshot>();
const loads = new Map<string, Promise<UsageInsightsSnapshot>>();
const writeTimers = new Map<string, ReturnType<typeof setTimeout>>();
const trackedIdentityKeys = new Set<string>();

type HostIdentityLike = { id: string; url: string; authorizationID?: string | null };

export function usageHostCacheKey(identity: HostIdentityLike | null | undefined): string | null {
  return identity?.id ? JSON.stringify([identity.id, identity.url, identity.authorizationID ?? null]) : null;
}

export function usageHostCacheKeyFromLane(laneIdentityKey: string | null | undefined): string | null {
  if (!laneIdentityKey) return null;
  try {
    const parsed = JSON.parse(laneIdentityKey) as unknown;
    if (Array.isArray(parsed)) return parsed[1] == null ? usageHostCacheKey(parsed[0]) : null;
    if (parsed && typeof parsed === 'object') return usageHostCacheKey(parsed as HostIdentityLike);
  } catch {
    // Non-JSON synthetic test keys fall through verbatim.
  }
  return laneIdentityKey;
}

function hashKey(value: string): string {
  let hash = 0x811c9dc5;
  for (let i = 0; i < value.length; i++) hash = Math.imul(hash ^ value.charCodeAt(i), 0x01000193) >>> 0;
  return hash.toString(36);
}

/** The identity carries Host URLs and authorization IDs, so only its hash names the record. */
function storageKey(identityKey: string) {
  return `${STORAGE_PREFIX}${hashKey(identityKey)}`;
}

function authIndexKey(connectionID: string, authorizationID: string) {
  return `${AUTH_INDEX_PREFIX}${hashKey(JSON.stringify([connectionID, authorizationID]))}`;
}

function authTupleFromIdentity(identityKey: string): [string, string] | null {
  try {
    const parsed = JSON.parse(identityKey) as unknown;
    if (!Array.isArray(parsed)) return null;
    if (parsed[0] === 'remote') {
      return typeof parsed[1] === 'string' && typeof parsed[3] === 'string' && parsed[3]
        ? [parsed[1], parsed[3]]
        : null;
    }
    return typeof parsed[0] === 'string' && typeof parsed[2] === 'string' && parsed[2]
      ? [parsed[0], parsed[2]]
      : null;
  } catch {
    return null;
  }
}

const getSnapshot = (id: string) => snapshots.get(id);
const snapshotFor = (id: string) => {
  trackedIdentityKeys.add(id);
  const existing = snapshots.get(id);
  if (existing) {
    snapshots.delete(id);
    snapshots.set(id, existing);
    return existing;
  }
  const created: UsageInsightsSnapshot = { analytics: [] };
  snapshots.set(id, created);
  while (snapshots.size > MAX_SNAPSHOTS) {
    const oldest = snapshots.keys().next().value;
    if (oldest === undefined) break;
    snapshots.delete(oldest);
  }
  return created;
};

function parse(raw: string | null): UsageInsightsSnapshot | null {
  if (!raw) return null;
  try {
    const value = JSON.parse(raw) as Partial<UsageInsightsSnapshot>;
    const analytics = Array.isArray(value.analytics)
      ? value.analytics.filter((e): e is AnalyticsEntry => Array.isArray(e) && typeof e[0] === 'string' && !!e[1] && typeof e[1] === 'object')
      : [];
    return { analytics: analytics.slice(0, MAX_ANALYTICS_ENTRIES) };
  } catch { return null; }
}

async function recordAuthStorageKey(identityKey: string, key: string): Promise<void> {
  const tuple = authTupleFromIdentity(identityKey);
  if (!tuple || typeof Storage?.getItem !== 'function' || typeof Storage?.setItem !== 'function') return;
  const idxKey = authIndexKey(tuple[0], tuple[1]);
  try {
    const raw = await Storage.getItem(idxKey);
    const list = raw ? JSON.parse(raw) : [];
    const keys = Array.isArray(list) ? list.filter((item): item is string => typeof item === 'string') : [];
    if (!keys.includes(key)) {
      keys.push(key);
      await Storage.setItem(idxKey, JSON.stringify(keys));
    }
  } catch {
    // Best-effort durable key tracking; in-memory keys are still cleared on retirement.
  }
}

function scheduleWrite(id: string) {
  clearTimeout(writeTimers.get(id));
  writeTimers.set(id, setTimeout(() => {
    writeTimers.delete(id);
    const snapshot = getSnapshot(id);
    if (!snapshot || typeof Storage?.setItem !== 'function') return;
    const key = storageKey(id);
    void Storage.setItem(key, JSON.stringify(snapshot))
      .then(() => recordAuthStorageKey(id, key))
      .catch(() => {});
  }, WRITE_DELAY_MS));
}

export function loadUsageInsightsCache(identityKey: string | null | undefined): Promise<void> {
  if (!identityKey) return Promise.resolve();
  trackedIdentityKeys.add(identityKey);
  let load = loads.get(identityKey);
  if (!load) {
    load = (typeof Storage?.getItem === 'function' ? Storage.getItem(storageKey(identityKey)) : Promise.resolve(null))
      .then(parse, () => null)
      .then((stored) => {
        const snapshot = snapshotFor(identityKey);
        if (stored) {
          const known = new Set(snapshot.analytics.map(([key]) => key));
          snapshot.analytics = [...snapshot.analytics, ...stored.analytics.filter(([key]) => !known.has(key))].slice(0, MAX_ANALYTICS_ENTRIES);
        }
        return snapshot;
      });
    loads.set(identityKey, load);
  }
  return load.then(() => {});
}

export const readCachedUsageAnalytics = (id: string | null | undefined, requestKey: string): UsageAnalyticsResponse | null =>
  (id ? getSnapshot(id)?.analytics.find(([key]) => key === requestKey)?.[1] ?? null : null);

export function writeCachedUsageAnalytics(id: string | null | undefined, requestKey: string, analytics: UsageAnalyticsResponse) {
  if (!id) return;
  const snapshot = snapshotFor(id);
  snapshot.analytics = [[requestKey, analytics] as AnalyticsEntry, ...snapshot.analytics.filter(([key]) => key !== requestKey)].slice(0, MAX_ANALYTICS_ENTRIES);
  scheduleWrite(id);
}

/** Purges in-memory and durable usage records belonging to a retired Host authorization. */
export async function retireUsageInsightsAuthorization(connectionID: string, authorizationID: string): Promise<void> {
  const keysToRemove = new Set<string>();
  for (const id of [...trackedIdentityKeys]) {
    const tuple = authTupleFromIdentity(id);
    if (!tuple || tuple[0] !== connectionID || tuple[1] !== authorizationID) continue;
    clearTimeout(writeTimers.get(id));
    writeTimers.delete(id);
    loads.delete(id);
    snapshots.delete(id);
    trackedIdentityKeys.delete(id);
    keysToRemove.add(storageKey(id));
  }

  const idxKey = authIndexKey(connectionID, authorizationID);
  if (typeof Storage?.getItem === 'function') {
    const raw = await Storage.getItem(idxKey).catch(() => null);
    if (raw) {
      try {
        const parsed = JSON.parse(raw) as unknown;
        if (Array.isArray(parsed)) {
          for (const key of parsed) if (typeof key === 'string' && key) keysToRemove.add(key);
        }
      } catch {
        // Malformed index is removed below.
      }
    }
  }

  if (typeof Storage?.removeItem === 'function') {
    await Promise.all([...keysToRemove].map((key) => Storage.removeItem(key)));
    await Storage.removeItem(idxKey);
  }
}
