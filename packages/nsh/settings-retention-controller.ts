import { retentionObject, type RetentionAction, type RetentionRequest } from './settings-retention-core';
import { RETENTION_DEFAULT_DAYS, RETENTION_MAX_DAYS, RETENTION_MIN_DAYS } from './shared/lib/session-retention-policy';
import { createSettingsLaneOwner, type SettingsRequestLane } from './settings-protocol';

export type RetentionPreferences = { autoDeleteEnabled: boolean; autoDeleteAfterDays: number; sessionRetentionAction: RetentionAction };
export type RetentionResult = { id: string; directory: string; action: RetentionAction; status: 'uncertain' | 'completed' | 'failed' | 'skipped' };
export type RetentionPlan = Readonly<{ action: RetentionAction; count: number; planID: string }>;
export type RetentionSnapshot = {
  ready: boolean; busy: boolean; count: number | null; preferences: RetentionPreferences;
  hostSynced: boolean; error: '' | 'load' | 'catalog' | 'save' | 'admission';
  results: readonly RetentionResult[]; lastRunAt: number | null;
};
const base = '/api/session/retention';
const settings = '/api/config/settings';
const empty = (): RetentionSnapshot => ({
  ready: false, busy: false, count: null, hostSynced: false, error: '', results: [], lastRunAt: null,
  preferences: { autoDeleteEnabled: false, autoDeleteAfterDays: RETENTION_DEFAULT_DAYS, sessionRetentionAction: 'archive' },
});
function preferences(value: unknown): RetentionPreferences {
  const { autoDeleteEnabled, autoDeleteAfterDays, sessionRetentionAction } = retentionObject(value);
  if (typeof autoDeleteEnabled !== 'boolean' || typeof autoDeleteAfterDays !== 'number' || !Number.isInteger(autoDeleteAfterDays)
    || autoDeleteAfterDays < RETENTION_MIN_DAYS || autoDeleteAfterDays > RETENTION_MAX_DAYS
    || (sessionRetentionAction !== 'archive' && sessionRetentionAction !== 'delete')) throw new Error('invalid preferences');
  return { autoDeleteEnabled, autoDeleteAfterDays, sessionRetentionAction };
}
function receipt(value: unknown) {
  const { results, lastRunAt } = retentionObject(value);
  if (!Array.isArray(results) || (lastRunAt !== null && (typeof lastRunAt !== 'number' || !Number.isSafeInteger(lastRunAt) || lastRunAt < 0))) throw new Error('invalid receipt');
  const seen = new Set<string>();
  const rows = results.map((row): RetentionResult => {
    const { id, directory, action, status } = retentionObject(row);
    if (typeof id !== 'string' || !id.trim() || seen.has(id) || typeof directory !== 'string' || !directory.trim()
      || (action !== 'archive' && action !== 'delete')
      || (status !== 'completed' && status !== 'skipped' && status !== 'failed' && status !== 'uncertain')) throw new Error('invalid result');
    seen.add(id);
    return { id, directory, action, status };
  });
  return { results: rows, lastRunAt };
}

export function createRetentionController(options: { send: RetentionRequest; current: () => boolean; available?: () => boolean; protectedIDs: () => ReadonlySet<string> }) {
  const listeners = new Set<() => void>();
  const transport = createSettingsLaneOwner(options.send, options.current);
  let state = empty(), revision = 0;
  let ticket: RetentionPlan | null = null;
  let loadFlight: Promise<void | null> | null = null;
  const publish = (patch: Partial<RetentionSnapshot>) => {
    state = { ...state, ...patch };
    listeners.forEach(listener => listener());
  };
  const current = (lane: SettingsRequestLane) => lane.current() && (options.available?.() ?? true);
  const cancel = () => { ticket = null; revision++; };
  async function exclusive<T>(error: RetentionSnapshot['error'], work: (lane: SettingsRequestLane) => Promise<T>): Promise<T | null> {
    const lane = transport.capture();
    if (state.busy || !lane || !current(lane)) return null;
    publish({ busy: true, error: '' });
    try { return await work(lane); }
    catch (failure) {
      if (current(lane)) {
        const conflict = (failure as { status?: number })?.status === 409;
        publish({ error, count: null, ...((conflict || error === 'load') && { ready: false, hostSynced: false }) });
      }
      return null;
    } finally { if (lane.current()) publish({ busy: false }); }
  }
  const load = () => {
    if (loadFlight) return loadFlight;
    cancel();
    const flight = exclusive('load', async lane => {
      const [config, status] = await Promise.all([lane.request(settings), lane.request(base + '/status')]);
      if (!current(lane)) return;
      publish({ ...receipt(status), preferences: preferences(config), hostSynced: true, ready: true, count: null });
    }).finally(() => { if (loadFlight === flight) loadFlight = null; });
    loadFlight = flight;
    return flight;
  };
  const prepare = (retry?: RetentionResult) => exclusive('catalog', async lane => {
    cancel();
    const generation = revision;
    if (!state.ready || !state.hostSynced) throw new Error('not ready');
    const result = retentionObject(await lane.request(base + '/preview', 'POST', {
      expectedRetention: state.preferences, protectedIDs: [...options.protectedIDs()], ...(retry ? { ids: [retry.id] } : {}),
    }));
    if (revision !== generation || !current(lane)) return null;
    const { action, count, planID } = result;
    if ((action !== 'archive' && action !== 'delete') || action !== state.preferences.sessionRetentionAction || typeof count !== 'number' || !Number.isSafeInteger(count) || count < 0
      || (retry && (count > 1 || retry.action !== action || retry.status !== 'failed' || !state.results.includes(retry)))
      || typeof planID !== 'string' || !planID.trim()) throw new Error('invalid preview');
    const status = receipt(result);
    const plan = Object.freeze({ action, count, planID });
    ticket = count ? plan : null;
    publish({ ...status, count });
    return plan;
  });
  return {
    captureLane: transport.capture,
    replaceLane(next: SettingsRequestLane | null) {
      transport.replaceLane(next); cancel(); loadFlight = null; publish(empty());
    },
    snapshot: () => state,
    subscribe(listener: () => void) { listeners.add(listener); return () => { listeners.delete(listener); }; },
    load, resume: load, cancel, prepare,
    async scan() { await prepare(); cancel(); },
    save(next: RetentionPreferences) {
      cancel();
      return exclusive('save', async lane => {
        if (!state.ready) throw new Error('not ready');
        const desired = preferences(next);
        const patch = Object.fromEntries(Object.entries(desired).filter(([key, value]) => state.preferences[key as keyof RetentionPreferences] !== value));
        publish({ hostSynced: false, count: null });
        if (Object.keys(patch).length) await lane.request(settings, 'PUT', { ...patch, expectedRetention: state.preferences });
        if (!current(lane)) return;
        const saved = preferences(await lane.request(settings));
        if (current(lane)) publish({ preferences: saved, hostSynced: true, error: JSON.stringify(desired) === JSON.stringify(saved) ? '' : 'save' });
      });
    },
    confirm(plan: RetentionPlan) {
      const approved = ticket;
      cancel();
      if (!state.ready || !state.hostSynced || !approved || approved !== plan) return Promise.resolve(null);
      return exclusive('admission', async lane => {
        publish({ count: null });
        const status = await lane.request(base + '/run', 'POST', { planID: approved.planID, protectedIDs: [...options.protectedIDs()] });
        if (current(lane)) publish(receipt(status));
      });
    },
  };
}
export type RetentionController = ReturnType<typeof createRetentionController>;
