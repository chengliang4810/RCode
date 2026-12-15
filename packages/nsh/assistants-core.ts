import { list, record, text, type Row } from './model';
import { getAssistantMessagePreview } from './shared/components/assistants/assistantMessagePreview';

export type AssistantWire = (path: string, method?: string, body?: unknown) => Promise<unknown>;
export type AssistantFence = { current: () => boolean; request: AssistantWire };
const base = '/api/gcode/assistants';
export const assistantURL = (id: string, suffix = '') => `${base}/${encodeURIComponent(id)}${suffix}`;
export const assertAssistantScope = (fence: AssistantFence) => { if (!fence.current()) throw new Error('runtime_stale'); };
export const snapshotBots = (snapshot: Row) => list(snapshot.assistants);

export async function assistantRequest(fence: AssistantFence, path: string, method = 'GET', body?: unknown): Promise<Row> {
  assertAssistantScope(fence);
  const value = record(await fence.request(path, method, body));
  assertAssistantScope(fence);
  if (value.ok === false || value.failed === true || value.partial === true) throw new Error(text(value.message) || text(value.error) || 'invalid_response');
  return value;
}

/** Admission is checked in the operation, not merely by disabling a control. Host permissions remain authoritative. */
export async function admitAssistantMutation(fence: AssistantFence) {
  const cap = await assistantRequest(fence, `${base}/capability`);
  if (cap.supported !== true || cap.enabled !== true) throw new Error('assistant_disabled');
  return cap;
}

export async function readAssistantSnapshot(fence: AssistantFence) {
  const snap = await assistantRequest(fence, `${base}/snapshot`);
  if (!Array.isArray(snap.assistants) || !Number.isSafeInteger(snap.revision) || typeof snap.enabled !== 'boolean'
    || snap.assistants.some(v => !text(record(v).id) || !Number.isSafeInteger(record(v).revision))
    || new Set(snap.assistants.map(v => text(record(v).id))).size !== snap.assistants.length) throw new Error('invalid_response');
  return snap;
}

export async function mutateAssistant(fence: AssistantFence, bot: Row, patch: Row | null) {
  if (!patch && bot.builtIn === true) throw new Error('builtin_assistant');
  if (!text(bot.id) || !Number.isSafeInteger(bot.revision)) throw new Error('revision_conflict');
  await admitAssistantMutation(fence);
  const res = await assistantRequest(fence, assistantURL(text(bot.id)), patch ? 'PATCH' : 'DELETE', { ...patch, expectedRevision: bot.revision });
  if (patch ? res.id !== bot.id || !Number.isSafeInteger(res.revision) : res.assistantID !== bot.id || typeof res.tombstoneAt !== 'number') throw new Error('invalid_response');
  return res;
}

export async function toggleAssistantPin(fence: AssistantFence, bot: Row, contacts: Row[], now: number) {
  const pinned = assistantContacts(contacts).pinned;
  const target = contacts.find(item => item.id === bot.id);
  if (!target || target.revision !== bot.revision) throw new Error('revision_conflict');
  const update = async (item: Row, pinnedAt: number | null) => {
    const saved = await mutateAssistant(fence, item, { pinnedAt });
    if (saved.pinnedAt !== pinnedAt || Number(saved.revision) <= Number(item.revision)) throw new Error('invalid_response');
    return saved;
  };
  const unpin = pinned?.id === bot.id;
  const next = Math.max(now, Number(pinned?.pinnedAt ?? 0) + 1);
  if (!unpin && !Number.isSafeInteger(next)) throw new Error('invalid_response');
  const saved = unpin ? undefined : await update(target, next);
  for (const previous of contacts) {
    if (previous.id !== bot.id && typeof previous.pinnedAt === 'number') await update(previous, null);
  }
  return saved ?? await update(target, null);
}

/** Explicit transcript wipe, not a new runtime session and not a memory reset. */
export async function clearAssistantHistory(fence: AssistantFence, bot: Row) {
  if (!text(bot.id)) throw new Error('invalid_response');
  await admitAssistantMutation(fence);
  const res = await assistantRequest(fence, assistantURL(text(bot.id), '/contact/reset'), 'POST');
  if (res.assistantID !== bot.id || res.reset !== true || res.historyCleared !== true || !Number.isSafeInteger(res.generation) || Number(res.generation) < 0) throw new Error('invalid_response');
  return res;
}

const fallbackKinds = new Set(['image', 'file', 'session', 'assistant', 'schedule']);
export function assistantPreview(bot: Row, label: Parameters<typeof getAssistantMessagePreview>[1]) {
  const preview = record(bot.latestMessagePreview), kind = preview.fallbackKind;
  return getAssistantMessagePreview({ text: text(preview.text), fallbackKind: typeof kind === 'string' && fallbackKinds.has(kind) ? kind as 'image' | 'file' | 'session' | 'assistant' | 'schedule' : null }, label);
}

export function assistantContacts(bots: Row[]) {
  let pinned: Row | undefined;
  for (const bot of bots) if (typeof bot.pinnedAt === 'number' && (!pinned || bot.pinnedAt > Number(pinned.pinnedAt))) pinned = bot;
  const time = (bot: Row) => typeof record(bot.latestMessagePreview).createdAt === 'number' ? Number(record(bot.latestMessagePreview).createdAt) : -Infinity;
  return { pinned, others: bots.filter(b => b !== pinned).sort((a, b) => time(b) - time(a)) };
}

/** Catalog order as rendered; positional shortcuts must index into this, not the raw snapshot. */
export function orderedAssistants(bots: Row[]) {
  const { pinned, others } = assistantContacts(bots);
  return pinned ? [pinned, ...others] : others;
}

// Opening a contact acknowledges its current tip. Later arrivals require following the transcript.
export function createContactReadGate() {
  let previous: number | undefined;
  return (active: boolean, selection: number, following: () => boolean) => {
    const opened = active && previous !== selection;
    previous = active ? selection : undefined;
    return active && (opened || following());
  };
}

export async function markAssistantCatalogRead(fence: AssistantFence, bots: Row[]) {
  await admitAssistantMutation(fence);
  const targets = bots.filter(b => Number(b.unreadCount) > 0 && typeof record(b.readTip).generation === 'number');
  let failed = 0;
  for (let i = 0; i < targets.length; i += 4) {
    assertAssistantScope(fence);
    const results = await Promise.allSettled(targets.slice(i, i + 4).map(b => assistantRequest(fence, assistantURL(text(b.id), '/contact/read'), 'POST', { ...record(b.readTip) })));
    assertAssistantScope(fence);
    failed += results.filter(r => r.status === 'rejected').length;
  }
  return failed;
}

const pairKey = (projectId: unknown, taskId: unknown) => JSON.stringify([projectId, taskId]);

/** Unresolved mapped tasks are not authoritative empty success. Keep prior valid rows visible. */
export function assistantScheduledTasks(page: Row, previous: Row[] = []) {
  if (!Array.isArray(page.tasks)) throw new Error('invalid_response');
  const rows: Row[] = list(page.tasks).map(e => ({ ...e, projectId: typeof e.projectID === 'string' ? e.projectID : e.projectId }));
  const valid = rows.filter(e => {
    const task = record(e.task), exec = record(task.execution), schedule = record(task.schedule);
    if (schedule.kind === 'interval') {
      const seconds = schedule.seconds;
      if (typeof seconds !== 'number' || !Number.isInteger(seconds) || seconds < 60 || seconds > 366 * 86400) return false;
    } else if (!['daily', 'weekly', 'once', 'cron'].includes(text(schedule.kind))) return false;
    // projectId '' identifies a global script task.
    return typeof e.projectId === 'string' && !!text(task.id) && typeof task.name === 'string' && typeof task.enabled === 'boolean' && (exec.kind === 'script' ? typeof exec.source === 'string' : ['prompt', 'providerID', 'modelID'].every(k => typeof exec[k] === 'string'));
  });
  const incomplete = valid.length !== rows.length, idOf = (e: Row) => pairKey(e.projectId, record(e.task).id), known = new Set(valid.map(idOf));
  const tasks = [...valid, ...(incomplete ? previous.filter(e => !known.has(idOf(e))) : [])].sort((l, r) => {
    const a = record(l.task), b = record(r.task);
    return a.enabled !== b.enabled ? (a.enabled ? -1 : 1) : text(a.name).localeCompare(text(b.name));
  });
  return { tasks, incomplete };
}

export function hasScheduleAssistant(item: Row): boolean {
  const execution = record(record(item.task).execution);
  return 'assistantID' in execution || 'assistantId' in execution;
}

export function scheduleAssistant(snapshot: Row, item?: Row) {
  const execution = record(record(item?.task).execution);
  if ('assistantId' in execution) return null;
  const owner = execution.assistantID;
  const bots = snapshot.enabled ? snapshotBots(snapshot) : [];
  if (!('assistantID' in execution)) {
    const first = orderedAssistants(bots)[0];
    return first && first.enabled !== false && !first.tombstoneAt ? first : null;
  }
  if (typeof owner !== 'string' || !owner.trim()) return null;
  return bots.find(bot => bot.id === owner && bot.enabled === true && !bot.tombstoneAt) ?? null;
}
