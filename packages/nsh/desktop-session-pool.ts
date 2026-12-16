import type { ChatTarget, Session } from './model';
import { normalizePath } from './shared/lib/pathNormalization';

/** Use authoritative project IDs across worktrees. Missing IDs require an exact directory match. */
export function canSplitDesktopSession(owner: ChatTarget | null, projectID: string | undefined, row: Session): boolean {
  if (owner?.kind !== 'session' || row.id === owner.id || row.parentID || row.archivedAt || row.settledAt) return false;
  if (projectID && row.projectID) return projectID === row.projectID;
  const directory = normalizePath(owner.directory);
  return !!directory && directory === normalizePath(row.directory);
}

/** Maximum number of DesktopChat native view subtrees kept warm per window (aligned with Electron). */
export const DESKTOP_RETAINED_CHAT_MAX_ENTRIES = 3;

export type DesktopRetainedChatEntry = Readonly<{
  sessionKey: string;
  target: ChatTarget;
}>;

export type DesktopRetainedChatPoolState = Readonly<{
  /** Stable-order list rendered by `<Each>` so cache hits never reorder native sibling views. */
  rendered: readonly DesktopRetainedChatEntry[];
  /** LRU order of `sessionKey`s (oldest first, most recently used last). */
  lruKeys: readonly string[];
}>;

export const EMPTY_DESKTOP_RETAINED_CHAT_POOL: DesktopRetainedChatPoolState = Object.freeze({
  rendered: Object.freeze([]),
  lruKeys: Object.freeze([]),
});

export function desktopChatSessionKey(target: Pick<ChatTarget, 'kind' | 'id' | 'directory'>): string {
  return `${target.kind}:${target.id}:${target.directory}`;
}

/**
 * Reconciles the bounded LRU pool of warm `DesktopChat` views.
 *
 * - Cache hit (same `sessionKey`): keeps `rendered` array reference and order identical
 *   so `<Each>` performs zero native view reordering and only toggles `display`.
 * - Eviction: drops the least-recently-used inactive entry once size exceeds `maxEntries`.
 */
export function reconcileDesktopRetainedChats(
  current: DesktopRetainedChatPoolState,
  activeEntry: DesktopRetainedChatEntry | null,
  maxEntries = DESKTOP_RETAINED_CHAT_MAX_ENTRIES,
): DesktopRetainedChatPoolState {
  const limit = Math.max(1, Math.floor(maxEntries));
  if (!activeEntry) {
    if (current.rendered.length <= limit) return current;
    const keepKeys = new Set(current.lruKeys.slice(-limit));
    return {
      rendered: current.rendered.filter(entry => keepKeys.has(entry.sessionKey)),
      lruKeys: current.lruKeys.filter(key => keepKeys.has(key)),
    };
  }

  const existingIndex = current.rendered.findIndex(entry => entry.sessionKey === activeEntry.sessionKey);
  if (existingIndex >= 0) {
    const alreadyMostRecent =
      current.lruKeys.length > 0 && current.lruKeys[current.lruKeys.length - 1] === activeEntry.sessionKey;
    const nextLru = alreadyMostRecent
      ? current.lruKeys
      : [...current.lruKeys.filter(key => key !== activeEntry.sessionKey), activeEntry.sessionKey];
    if (current.rendered.length <= limit) {
      return alreadyMostRecent ? current : { rendered: current.rendered, lruKeys: nextLru };
    }
    const keepKeys = new Set(nextLru.slice(-limit));
    keepKeys.add(activeEntry.sessionKey);
    return {
      rendered: current.rendered.filter(entry => keepKeys.has(entry.sessionKey)),
      lruKeys: nextLru.filter(key => keepKeys.has(key)),
    };
  }

  const isSameLogicalSession = (entry: DesktopRetainedChatEntry) =>
    (entry.target.kind === 'session' &&
      activeEntry.target.kind === 'session' &&
      entry.target.id === activeEntry.target.id);
  const replaced = current.rendered.filter(entry => !isSameLogicalSession(entry));
  const removedKeys = new Set(
    current.rendered
      .filter(entry => isSameLogicalSession(entry))
      .map(entry => entry.sessionKey),
  );
  const nextLru = [
    ...current.lruKeys.filter(key => !removedKeys.has(key) && key !== activeEntry.sessionKey),
    activeEntry.sessionKey,
  ];
  const nextRendered = [...replaced, activeEntry];

  if (nextRendered.length <= limit) {
    nextRendered.sort((left, right) => left.sessionKey.localeCompare(right.sessionKey));
    return { rendered: nextRendered, lruKeys: nextLru };
  }

  const evictedKeys = new Set<string>();
  const trimmedLru = [...nextLru];
  while (trimmedLru.length > limit) {
    const evictIdx = trimmedLru.findIndex(key => key !== activeEntry.sessionKey);
    if (evictIdx < 0) break;
    const [evicted] = trimmedLru.splice(evictIdx, 1);
    if (evicted !== undefined) evictedKeys.add(evicted);
  }
  const trimmedRendered = nextRendered
    .filter(entry => !evictedKeys.has(entry.sessionKey))
    .sort((left, right) => left.sessionKey.localeCompare(right.sessionKey));

  return {
    rendered: trimmedRendered,
    lruKeys: trimmedLru,
  };
}
