import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';
import ts from 'typescript';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createTestNshRuntime } from './kit/test-signals';

type Session = { id: string; directory: string; parentID?: string; archivedAt?: number; settledAt?: number };
type Action = { label: string; onPress: () => void };
type Toast = {
  title: string;
  kind: string;
  options?: { durationMs?: number; countdown?: boolean; action?: Action; secondaryAction?: Action };
};
type Lane = { current: () => boolean; request: (path: string, method?: string, body?: unknown) => Promise<unknown> };

type Mutations = {
  DESKTOP_SESSION_UNDO_MS: number;
  archiveDesktopSessions(lane: Lane, sessions: Session[], options?: { settle?: boolean }): Promise<void>;
  loadDeletionChildren(lane: Lane, root: Session): Promise<Session[]>;
  deleteDesktopSessions(lane: Lane, sessions: Session[]): Promise<void>;
  provideDesktopSidebarSessionOrder(read: () => Session[]): void;
  desktopPendingDeletedSessionIds(): ReadonlySet<string>;
  toggleDesktopSessionPinned(lane: Lane, sessionId: string, currentlyPinned?: boolean): Promise<void>;
};

const session = (id: string): Session => ({ id, directory: '/repo' });

function fixture() {
  const rt = createTestNshRuntime();
  const sessions = rt.signal<Session[]>([session('a'), session('b'), session('c')]);
  const pins = rt.signal<readonly string[]>([]);
  const toasts: Toast[] = [];
  const settings: unknown[] = [];
  const requests: string[] = [];
  const refreshes = { count: 0 };
  const window = {};
  const runtime = { current: {} };
  const lease = { current: true };
  const failing = new Set<string>();
  const failureStatus = new Map<string, number>();
  const deferred = new Map<string, () => void>();
  const chat: { id: string | null } = { id: null };
  const archiveWrites: unknown[] = [];
  const lane: Lane = {
    current: () => lease.current,
    request: async (url, method = 'GET', body) => {
      const archivedAt = (body as { archivedAt?: number } | undefined)?.archivedAt;
      const label = `${method} ${url.split('?')[0]}${archivedAt === 0 ? ' unarchive' : ''}`;
      if (url.endsWith('/archive')) archiveWrites.push(body);
      requests.push(label);
      if (deferred.has(label)) {
        await new Promise<void>(resolve => {
          deferred.set(label, resolve);
        });
      }
      if (failing.has(label)) {
        const err = Object.assign(new Error('failed'), {
          ...(failureStatus.has(label) ? { status: failureStatus.get(label) } : {}),
        });
        throw err;
      }
      return { success: true, id: url.split("?")[0].split("/").pop(), layout: true, worktree: "none" };
    },
  };
  const imports: Record<string, unknown> = {
    nsh: rt,
    './desktop-host-pool': {
      useHostRuntime: () => runtime.current,
      runWithHostRuntime: (host: object, work: () => void) => {
        const previous = runtime.current;
        runtime.current = host;
        try { work(); } finally { runtime.current = previous; }
      },
    },
    './desktop-state': {
      desktopOpenNewSession: () => { chat.id = null; },
      desktopOpenSession: (row: Session) => { chat.id = row.id; },
      desktopOpenSettings: (route: unknown) => settings.push(route),
      desktopShowToast: (title: string, kind: string, options?: Toast['options']) => toasts.push({ title, kind, options }),
      desktopState: { activeChat: () => (chat.id ? { kind: 'session', id: chat.id } : null) },
      useDesktopWindowState: () => window,
      runWithDesktopWindowState: (_: unknown, work: () => void) => work(),
    },
    './i18n': { t: (key: string) => key },
    './runtime': { query: () => 'directory=%2Frepo' },
    './drafts': { removeSessionDraft: async () => {} },
    './state': {
      app: { sessions, connection: () => ({ id: 'local' }) },
      invalidateSessionHistoryCache: async () => {},
      refresh: async () => { refreshes.count += 1; },
      sessionIndexPins: pins,
      sessionIndexSupportsTaskSettle: () => true,
    },
  };
  const source = readFileSync(path.join(path.dirname(fileURLToPath(import.meta.url)), 'desktop-session-mutations.ts'), 'utf8');
  const exports = {} as Mutations;
  vm.runInNewContext(
    ts.transpileModule(source, { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2023 } }).outputText,
    { exports, require: (id: string) => imports[id], setTimeout, clearTimeout, Date },
  );
  const visible = () => sessions().filter(row => !row.archivedAt).map(row => row.id).sort();
  return { ...exports, archiveWrites, runtime, chat, sessions, pins, toasts, settings, requests, refreshes, lane, lease, failing, failureStatus, deferred, visible };
}

describe('desktop session archive undo and permanent deletion', () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => { vi.useRealTimers(); });

  it('archives optimistically, offers undo and the archive page, and restores on undo', async () => {
    const f = fixture();
    const pending = f.archiveDesktopSessions(f.lane, [f.sessions()[0]]);
    expect(f.visible()).toEqual(['b', 'c']);
    await pending;
    const toast = f.toasts[0];
    expect(toast.title).toBe('sessions.sidebar.session.archive.success');
    expect(toast.options).toMatchObject({ durationMs: f.DESKTOP_SESSION_UNDO_MS, countdown: true });
    toast.options?.secondaryAction?.onPress();
    expect(f.settings).toEqual([{ page: 'archived-sessions' }]);
    toast.options?.action?.onPress();
    expect(f.visible()).toEqual(['a', 'b', 'c']);
    await vi.runAllTimersAsync();
    expect(f.requests).toContain('PUT /api/gcode/sessions/a/archive unarchive');
    const { directory, archivedAt } = f.archiveWrites[0] as Session;
    expect(archivedAt).toBeGreaterThan(0);
    expect(f.archiveWrites).toEqual([{ directory, archivedAt, expectedArchivedAt: 0 }, { directory, archivedAt: 0, expectedArchivedAt: archivedAt }]);
  });

  it('advances the active session to the row below, then above, then a new session', async () => {
    const f = fixture();
    f.provideDesktopSidebarSessionOrder(() => f.sessions().filter(row => !row.archivedAt));
    f.chat.id = 'b';
    await f.archiveDesktopSessions(f.lane, [f.sessions()[1]]);
    expect(f.chat.id).toBe('c');
    await f.archiveDesktopSessions(f.lane, [f.sessions()[2]]);
    expect(f.chat.id).toBe('a');
    await f.archiveDesktopSessions(f.lane, [f.sessions()[0]]);
    expect(f.chat.id).toBeNull();
  });

  it('restores the row when the archive request fails and reports a failed undo', async () => {
    const f = fixture();
    f.failing.add('PUT /api/gcode/sessions/a/archive');
    await f.archiveDesktopSessions(f.lane, [f.sessions()[0]]);
    expect(f.visible()).toEqual(['a', 'b', 'c']);
    expect(f.toasts[0].title).toBe('sessions.sidebar.session.archive.error');

    f.failing.add('PUT /api/gcode/sessions/b/archive unarchive');
    await f.archiveDesktopSessions(f.lane, [f.sessions()[1]]);
    f.toasts[1].options?.action?.onPress();
    await vi.runAllTimersAsync();
    expect(f.visible()).toEqual(['a', 'c']);
    expect(f.toasts[2].title).toBe('sessions.sidebar.session.archive.undoFailed');
  });

  it('never writes an undo through a retired Host lease', async () => {
    const f = fixture();
    await f.archiveDesktopSessions(f.lane, [f.sessions()[0]]);
    const before = f.requests.length;
    f.lease.current = false;
    f.toasts[0].options?.action?.onPress();
    await vi.runAllTimersAsync();
    expect(f.requests).toHaveLength(before);
  });

  it('includes archived descendants outside the visible sidebar and rejects an unrelated row', async () => {
    const f = fixture();
    f.lane.request = async url => ({ data: url.includes('parentID=a&archived=true') ? [{ ...session('b'), parentID: 'a' }] : [] });
    expect((await f.loadDeletionChildren(f.lane, session('a'))).map(row => row.id)).toEqual(['b']);
    f.lane.request = async () => ({ data: [session('other')] });
    await expect(f.loadDeletionChildren(f.lane, session('a'))).rejects.toThrow();
  });

  it('deletes immediately after confirmation without an undo action', async () => {
    const f = fixture();
    const pending = f.deleteDesktopSessions(f.lane, [session('a')]);
    expect(f.requests).toEqual(['DELETE /api/session/a']);
    const first = f.runtime.current;
    f.runtime.current = {};
    expect(f.desktopPendingDeletedSessionIds().has('a')).toBe(false);
    f.runtime.current = first;
    await pending;
    expect(f.visible()).toEqual(['b', 'c']);
    expect(f.toasts.at(-1)?.options?.action).toBeUndefined();
  });

  it('keeps the session on 404 and stops before deleting its parent', async () => {
    const f = fixture();
    f.failing.add('DELETE /api/session/a');
    f.failureStatus.set('DELETE /api/session/a', 404);
    await f.deleteDesktopSessions(f.lane, [session('a'), session('b')]);
    expect(f.requests).toEqual(['DELETE /api/session/a']);
    expect(f.visible()).toEqual(['a', 'b', 'c']);
    expect(f.toasts.at(-1)?.title).toBe('sessions.sidebar.session.delete.error');
  });

  it('does not accept a mismatched receipt and reports retained worktrees', async () => {
    const f = fixture();
    f.lane.request = async () => ({ success: true, id: 'other' });
    await f.deleteDesktopSessions(f.lane, [session('a')]);
    expect(f.visible()).toEqual(['a', 'b', 'c']);
    f.lane.request = async () => ({ success: true, id: 'a', layout: true, worktree: 'shared' });
    await f.deleteDesktopSessions(f.lane, [session('a')]);
    expect(f.visible()).toEqual(['b', 'c']);
    expect(f.toasts.at(-1)?.title).toBe('sessions.sidebar.session.delete.shared');
  });

  it('does not submit a delete on a retired lease', async () => {
    const f = fixture();
    f.lease.current = false;
    await f.deleteDesktopSessions(f.lane, [session('a')]);
    expect(f.requests).toEqual([]);
  });

  it('pins and unpins sessions against the Host session-index with optimistic updates and refresh', async () => {
    const f = fixture();
    f.pins.set(['b']);

    const pinPromise = f.toggleDesktopSessionPinned(f.lane, 'a');
    expect(f.pins()).toEqual(['a', 'b']);
    await pinPromise;
    expect(f.requests).toEqual(['POST /api/gcode/session-index/session/a/pin']);
    expect(f.refreshes.count).toBe(1);

    const unpinPromise = f.toggleDesktopSessionPinned(f.lane, 'a');
    expect(f.pins()).toEqual(['b']);
    await unpinPromise;
    expect(f.requests).toEqual([
      'POST /api/gcode/session-index/session/a/pin',
      'DELETE /api/gcode/session-index/session/a/pin',
    ]);
    expect(f.refreshes.count).toBe(2);
    expect(f.toasts).toEqual([]);
  });

  it('rolls back only the failed session pin and shows an error toast without clobbering concurrent pins', async () => {
    const f = fixture();
    f.pins.set(['c']);
    f.failing.add('POST /api/gcode/session-index/session/a/pin');
    f.deferred.set('POST /api/gcode/session-index/session/a/pin', () => {});

    const failedPin = f.toggleDesktopSessionPinned(f.lane, 'a');
    const okPin = f.toggleDesktopSessionPinned(f.lane, 'b');
    await okPin;
    expect(f.pins()).toEqual(['b', 'a', 'c']);

    f.deferred.get('POST /api/gcode/session-index/session/a/pin')?.();
    await failedPin;
    expect(f.pins()).toEqual(['b', 'c']);
    expect(f.toasts.at(-1)).toMatchObject({
      title: 'sessions.sidebar.session.pin.error',
      kind: 'error',
    });
  });

  it('treats 404 on unpin as already unpinned on another device and reconciles quietly', async () => {
    const f = fixture();
    f.pins.set(['a', 'b']);
    f.failing.add('DELETE /api/gcode/session-index/session/a/pin');
    f.failureStatus.set('DELETE /api/gcode/session-index/session/a/pin', 404);

    await f.toggleDesktopSessionPinned(f.lane, 'a');
    expect(f.pins()).toEqual(['b']);
    expect(f.toasts).toEqual([]);
    expect(f.refreshes.count).toBe(1);
  });

  it('guards against duplicate in-flight pin writes and skips rollback when Host lease retires', async () => {
    const f = fixture();
    f.deferred.set('POST /api/gcode/session-index/session/a/pin', () => {});
    f.failing.add('POST /api/gcode/session-index/session/a/pin');

    const first = f.toggleDesktopSessionPinned(f.lane, 'a');
    const second = f.toggleDesktopSessionPinned(f.lane, 'a');
    await second;
    expect(f.requests).toEqual(['POST /api/gcode/session-index/session/a/pin']);

    f.lease.current = false;
    f.deferred.get('POST /api/gcode/session-index/session/a/pin')?.();
    await first;
    expect(f.toasts).toEqual([]);
    expect(f.refreshes.count).toBe(0);
  });
});
