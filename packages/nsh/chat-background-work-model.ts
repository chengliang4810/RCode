import { cleanup, computed, effect, lifecycle, signal, untracked } from 'nsh';
import { collectBackgroundWorkScope } from './shared/components/chat/message/parts/sessionBackgroundModel';
import { mergeWorkStatusSubagents, projectTranscriptSubagents, type WorkStatusSubagent } from './shared/components/chat/work-status/workStatusSubagents';
import { createQueryClient, createTimeout } from './kit';
import { record, text, unwrap, type ChatTarget, type Message } from './model';
import type { PageOperation } from './page-operations';
import { sessionWork } from './state';
import { nativeMessageEntry, type NativeBodyRow } from './transcript-body-model';

export type BackgroundWorkChild = { id: string; title: string; directory: string };
export type BackgroundWorkChildrenState = 'idle' | 'loading' | 'ready' | 'error';

const CHILDREN_STALE_MS = 10_000;
const workParts = new WeakMap<Message, { tasks: ReturnType<typeof projectTranscriptSubagents> }>();

export function messageWork(message: Message) {
  const cached = workParts.get(message); if (cached) return cached;
  const { parts } = nativeMessageEntry(message);
  const result = {
    tasks: projectTranscriptSubagents({ messageOrder: [message.id], partsByMessageID: { [message.id]: parts } }),
  };
  workParts.set(message, result); return result;
}

function readChildren(payload: unknown, parent: ChatTarget): BackgroundWorkChild[] {
  const rows = unwrap(payload);
  if (!Array.isArray(rows)) throw new Error('Invalid child session list');
  return rows.flatMap(v => {
    const r = record(v), id = text(r.id);
    return !id || id === parent.id || r.parentID !== parent.id
      ? []
      : [{ id, title: text(r.title), directory: text(record(r.location).directory) || text(r.directory) || parent.directory }];
  });
}

/**
 * Shared SWR owner for a session's background subagents.
 * One instance serves the bottom capsule, the title info sheet, and transcript footer hints so all
 * three stay consistent and reuse one 10s SWR cache without duplicate Relay requests.
 */
export function createChatBackgroundWork(input: {
  target: ChatTarget;
  current: () => boolean;
  operation: () => PageOperation | null;
  messages?: () => readonly Message[];
  historyReady?: () => boolean;
  busy?: () => boolean;
  /** Disable automatic background child fetches (used when owned privately by an unopened sheet). */
  autoFetch?: boolean;
}) {
  const children = signal<readonly BackgroundWorkChild[]>([]);
  const childrenState = signal<BackgroundWorkChildrenState>('idle');
  const settled = signal<ReadonlySet<string>>(new Set());
  const cache = createQueryClient({ maxEntries: 4, now: () => Date.now() });
  let assigned: PageOperation | null = null, initializedSettled = false;

  const ensureLane = () => {
    const lane = input.operation();
    if (lane !== assigned) {
      cache.clear();
      assigned = lane;
      children.set([]);
      childrenState.set('idle');
      settled.set(new Set());
      initializedSettled = false;
    }
    return lane;
  };
  cleanup(() => { cache.clear(); });

  const refreshChildren = () => {
    const lane = ensureLane();
    const authorized = () => input.operation() === lane && input.current() && lane?.current() === true;
    if (!authorized()) return Promise.resolve();
    if (untracked(childrenState) === 'idle' || untracked(childrenState) === 'error') childrenState.set('loading');
    const parentID = encodeURIComponent(input.target.id);
    return cache.fetch(['children'], async () => {
      const value = await lane!.request(`/api/session?parentID=${parentID}&limit=200`);
      if (!authorized()) throw new Error('stale');
      const next = readChildren(value, input.target);
      children.set(next);
      childrenState.set('ready');
      return next;
    }, { staleTime: CHILDREN_STALE_MS }).then(() => undefined, () => {
      if (authorized() && untracked(childrenState) !== 'ready') childrenState.set('error');
    });
  };

  effect(() => {
    ensureLane();
    if (input.autoFetch === false) return;
    const lane = input.operation();
    if (!lane?.current() || !input.current() || lifecycle() !== 'active') return;
    const w = sessionWork();
    const hasActiveDescendant = w.running.has(input.target.id) || [...w.executing].some(id => id !== input.target.id);
    if (!hasActiveDescendant && untracked(children).length === 0) return;
    void refreshChildren();
  });

  const work = () => sessionWork();
  const childByID = computed(() => {
    const map = new Map(children().map(r => [r.id, r]));
    for (const r of work()?.identities.values() ?? []) {
      if (r.parentID !== input.target.id) continue;
      const existing = map.get(r.id);
      map.set(r.id, { id: r.id, title: r.title || existing?.title || '', directory: r.directory || existing?.directory || input.target.directory });
    }
    return map;
  });

  const projectedMessages = computed(() => {
    const tasks: Array<ReturnType<typeof projectTranscriptSubagents>[number]> = [];
    const rows = input.messages?.() ?? [];
    const activeTurn = input.busy?.() === true;
    for (let i = 0; i < rows.length; i++) {
      const m = rows[i]!;
      const w = messageWork(m);
      const isTailMessage = i === rows.length - 1;
      for (const task of w.tasks) {
        // An orphaned running task (without sessionID) in an older settled message must never
        // trigger unlinkedBlocking and hide real background subagents from earlier turns.
        if (task.running && !task.sessionID && !isTailMessage && !activeTurn) tasks.push({ ...task, running: false });
        else tasks.push(task);
      }
    }
    return { tasks };
  });

  const busyIDs = () => work()?.running;
  const allSubagents = computed<WorkStatusSubagent[]>(() => {
    const { tasks } = projectedMessages();
    const live = busyIDs();
    const directChildren = [...childByID().values()].map(c => ({ id: c.id, title: c.title, busy: live?.has(c.id) === true }));
    return mergeWorkStatusSubagents(tasks, directChildren, live);
  });
  const workingSubagents = computed(() => allSubagents().filter(a => a.phase === 'working'));
  const historyReady = () => input.historyReady ? input.historyReady() : true;
  const capsuleKeys = computed(() => {
    if (!input.current() || !historyReady() || lifecycle() !== 'active') return '';
    return [...workingSubagents().map(a => `agent:${a.key}`)].join('\n');
  });
  const addTimer = createTimeout(), removeTimer = createTimeout();
  effect(() => {
    const ready = historyReady(), active = input.current() && lifecycle() === 'active';
    const next = new Set(capsuleKeys().split('\n').filter(Boolean)), prev = untracked(settled);
    if (!initializedSettled && ready && active) {
      initializedSettled = true;
      if (next.size) { addTimer.clear(); removeTimer.clear(); settled.set(next); return; }
    }
    const appeared = [...next].filter(k => !prev.has(k)), left = [...prev].filter(k => !next.has(k));
    if (appeared.length) addTimer.schedule(() => settled.set(new Set([...settled(), ...appeared])), 600); else addTimer.clear();
    if (left.length) removeTimer.schedule(() => settled.set(new Set([...settled()].filter(k => next.has(k)))), 1500); else removeTimer.clear();
  });

  const settledAgents = computed(() => workingSubagents().filter(a => settled().has(`agent:${a.key}`)));
  const workingCount = computed(() => workingSubagents().length);

  function countForRow(row: NativeBodyRow): number {
    if (!input.current()) return 0;
    if (row.isLastTurn) return workingCount();
    const parts = row.turn?.activityParts?.map(a => a.part);
    if (!parts?.length) return 0;
    const scope = collectBackgroundWorkScope(parts);
    if (scope.childSessionIDs.size === 0) return 0;
    const workingAgentIDs = new Set(workingSubagents().flatMap(a => a.sessionID ? [a.sessionID] : []));
    const live = work()?.running;
    let count = 0;
    for (const childID of scope.childSessionIDs) {
      if (childID === input.target.id) continue;
      if (workingAgentIDs.has(childID) || live?.has(childID)) count++;
    }
    return count;
  }

  return {
    childByID,
    childrenState,
    allSubagents,
    workingSubagents,
    settledAgents,
    workingCount,
    countForRow,
    refreshChildren,
  };
}

export type ChatBackgroundWork = ReturnType<typeof createChatBackgroundWork>;
