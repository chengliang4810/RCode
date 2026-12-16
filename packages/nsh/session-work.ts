import { createSessionStatusEventFence, eventBusy, eventSessionID, record, text, unwrap, type RuntimeEvent, type Session } from './model';

type Identity = Pick<Session, 'id' | 'title' | 'directory' | 'parentID'>;
type Snapshot = { waitingShell?: ReadonlySet<string>; authoritative: boolean; executing: ReadonlySet<string>; running: ReadonlySet<string>; executionStartedAt: ReadonlyMap<string, number>; runStartedAt: ReadonlyMap<string, number>; identities: ReadonlyMap<string, Identity> };
export const emptySessionWork: Snapshot = { waitingShell: new Set(), authoritative: false, executing: new Set(), running: new Set(), executionStartedAt: new Map(), runStartedAt: new Map(), identities: new Map() };

const workRecheckMs = 15_000, indexRecheckMs = 750, minRecheckGapMs = 3_000;
const workTimestamp = (v: unknown): number | undefined => typeof v === 'number' && Number.isFinite(v) && v > 0 ? v : undefined;
const sameSet = <T>(a: ReadonlySet<T>, b: ReadonlySet<T>) => a.size === b.size && [...a].every(v => b.has(v));
const sameMap = <K, V>(a: ReadonlyMap<K, V>, b: ReadonlyMap<K, V>) => a.size === b.size && [...a].every(([k, v]) => b.get(k) === v);

/** One owner per foreground Host lease. Its projection serves navigation, never send or queue admission. */
export function createSessionWork(input: { current: () => boolean; request: (path: string) => Promise<unknown>; publish: (snapshot: Snapshot) => void; previous?: Snapshot }) {
  let last = input.previous ?? emptySessionWork, catalog = new Map<string, Identity>();
  const waitingShell = new Set(last.waitingShell);
  const executing = new Set(last.executing), executionStartedAt = new Map(last.executionStartedAt), identities = new Map(last.identities);
  const identityFlights = new Set<string>(), retryIdentityAt = new Map<string, number>();
  let activeRead: Map<string, boolean> | undefined;
  let activeRefreshPending = false, queued = false, liveEvents = false, loadedActive = false, identitiesDirty = false;
  let recheckTimer: ReturnType<typeof setTimeout> | undefined, recheckDue = 0, lastRecheckAt = -Infinity;
  const acceptStatus = createSessionStatusEventFence();
  const identity = (id: string) => identities.get(id) ?? catalog.get(id);
  const cancelRecheck = () => { clearTimeout(recheckTimer); recheckTimer = undefined; };

  function scheduleRecheck(delay: number) {
    if (!input.current() || !last.running.size) { cancelRecheck(); return; }
    const now = Date.now(), due = Math.max(now + delay, lastRecheckAt + minRecheckGapMs);
    if (recheckTimer !== undefined && recheckDue <= due) return;
    cancelRecheck(); recheckDue = due;
    recheckTimer = setTimeout(() => {
      recheckTimer = undefined;
      if (!input.current() || !last.running.size) return;
      lastRecheckAt = Date.now();
      // Product events apply immediately. These reads repair gaps without
      // reloading the project catalog or each session's transcript.
      if (executing.size && !activeRead) void refreshActive();
      scheduleRecheck(workRecheckMs);
    }, due - now);
  }

  function schedule() {
    if (queued) return;
    queued = true;
    queueMicrotask(() => {
      queued = false;
      if (!input.current()) return;
      const running = new Set<string>(), missing = new Set<string>(), starts = new Map<string, number>();
      const addRunning = (id: string, startedAt: number | undefined) => {
        for (let cur: string | undefined = id; cur; ) {
          const prev = starts.get(cur), earlier = startedAt !== undefined && (prev === undefined || startedAt < prev);
          if (running.has(cur) && !earlier) break;
          running.add(cur); if (earlier) starts.set(cur, startedAt);
          const row = identity(cur);
          if (!row) missing.add(cur);
          else if (!identities.has(cur) && row.parentID) { identities.set(cur, row); identitiesDirty = true; }
          cur = row?.parentID;
        }
      };
      for (const id of executing) addRunning(id, executionStartedAt.get(id));
      for (const id of retryIdentityAt.keys()) if (!missing.has(id)) retryIdentityAt.delete(id);
      const next: Snapshot = {
        waitingShell: last.waitingShell && sameSet(waitingShell, last.waitingShell) ? last.waitingShell : new Set(waitingShell),
        authoritative: liveEvents && loadedActive,
        executing: sameSet(executing, last.executing) ? last.executing : new Set(executing),
        running: sameSet(running, last.running) ? last.running : running,
        executionStartedAt: sameMap(executionStartedAt, last.executionStartedAt) ? last.executionStartedAt : new Map(executionStartedAt),
        runStartedAt: sameMap(starts, last.runStartedAt) ? last.runStartedAt : starts,
        identities: identitiesDirty ? (identitiesDirty = false, new Map(identities)) : last.identities,
      };
      if ((Object.keys(next) as Array<keyof Snapshot>).some(k => next[k] !== last[k])) { last = next; input.publish(last); }
      scheduleRecheck(workRecheckMs);
      for (const id of missing) {
        if (identityFlights.size >= 2) break;
        if (identityFlights.has(id) || (retryIdentityAt.get(id) ?? 0) > Date.now()) continue;
        identityFlights.add(id);
        void input.request(`/api/session/${encodeURIComponent(id)}`).then(value => {
          const row = record(unwrap(value)), dir = text(row.directory) || text(record(row.location).directory) || catalog.get(id)?.directory || '';
          if (row.id !== id || !dir) throw new Error('Invalid work session identity');
          if (input.current() && !identities.has(id)) remember(row, dir);
        }).catch(() => { if (input.current()) retryIdentityAt.set(id, Date.now() + 30_000); })
          .finally(() => { identityFlights.delete(id); if (input.current()) schedule(); });
      }
    });
  }

  function remember(row: Record<string, unknown>, directory = '') {
    const id = text(row.id), prev = identities.get(id) ?? catalog.get(id), path = text(row.directory) || directory || prev?.directory || '';
    if (!id || !path) return;
    const next = { id, directory: path, parentID: text(row.parentID) || prev?.parentID || undefined, title: text(row.title) || prev?.title || '' }, stored = identities.get(id);
    if (stored?.parentID === next.parentID && stored?.title === next.title && stored?.directory === next.directory) return;
    identities.delete(id); identities.set(id, next);
    if (identities.size > 2048) { const oldest = [...identities.keys()].find(k => !executing.has(k) && !last.running.has(k)); if (oldest) identities.delete(oldest); }
    identitiesDirty = true; schedule();
  }

  async function refreshActive() {
    if (activeRead) { activeRefreshPending = true; return; }
    while (input.current()) {
      activeRefreshPending = false;
      const touched = activeRead = new Map<string, boolean>();
      try {
        const data = unwrap(await input.request('/api/session/active'));
        if (!data || typeof data !== 'object' || Array.isArray(data) || Object.values(data).some(r => record(r).type !== 'running')) throw new Error('Invalid active membership');
        if (!input.current()) return;
        // A readiness or reconnect signal can cover events the earlier read missed.
        if (activeRefreshPending) continue;
        const next = new Set(Object.keys(data));
        for (const [id, busy] of touched) busy ? next.add(id) : next.delete(id);
        waitingShell.clear();
        for (const [id, status] of Object.entries(data)) {
          if (next.has(id) && !touched.has(id) && record(status).waitingShell === true) waitingShell.add(id);
        }
        executing.clear(); next.forEach(id => executing.add(id));
        for (const id of executionStartedAt.keys()) if (!next.has(id)) executionStartedAt.delete(id);
        loadedActive = true; schedule();
      } catch { /* Keep the last live membership until the Host can confirm a replacement. */ }
      finally { activeRead = undefined; }
      if (!activeRefreshPending) return;
    }
  }


  return {
    setCatalog(sessions: readonly Identity[]) { catalog = new Map(sessions.map(r => [r.id, r])); for (const r of sessions) if (r.parentID) remember(r, r.directory); schedule(); },
    enableLiveEvents() { if (!liveEvents) { liveEvents = true; schedule(); } },
    refresh: refreshActive, dispose: cancelRecheck,
    event(event: RuntimeEvent) {
      if (event.type === 'gcode:session-index-changed') { scheduleRecheck(indexRecheckMs); return; }
      const busy = eventBusy(event), id = eventSessionID(event);
      const child = event.type === 'gcode:session-child';
      if (id && busy !== undefined && (event.type.startsWith('session.') || event.type === 'gcode:session-status' || child)) {
        if (!acceptStatus(id, event)) return;
        const created = workTimestamp(event.created), prev = executionStartedAt.get(id);
        activeRead?.set(id, busy);
        if ((!busy || event.type === 'session.execution.started') && waitingShell.delete(id)) schedule();
        if ((event.type === 'session.execution.started' || child && event.body.status === 'running' && prev === undefined) && created !== undefined && created !== prev) { executionStartedAt.set(id, created); schedule(); }
        else if (!busy && prev !== undefined) { executionStartedAt.delete(id); schedule(); }
        if (executing.has(id) !== busy) { busy ? executing.add(id) : executing.delete(id); schedule(); }
      } else if (event.type === 'session.created' || event.type === 'session.updated') {
        const row = record(event.body.info ?? event.body.session ?? event.body), rowID = text(row.id) || text(row.sessionID), prev = identity(rowID);
        if (event.type === 'session.created' || text(row.parentID) || prev || executing.has(rowID)) remember({ ...row, id: rowID }, event.directory || text(record(row.location).directory));
      } else if (event.type === 'session.moved') {
        const movedID = id || text(event.body.sessionID) || text(event.body.sessionId) || text(event.body.id);
        const targetDir = text(record(event.body.location).directory) || text(event.body.directory) || event.directory;
        if (movedID && targetDir) {
          const prev = identity(movedID);
          remember({ ...prev, id: movedID, directory: targetDir }, targetDir);
        }
      }
    },
  };
}
