import { strictRecord } from './model';
const resourceKeys = ['client', 'host', 'diagnostics'] as const;
export type AboutClient = { version: string | null; build: string | null; update: 'supported' | 'unsupported' };
export type AboutHost = { version: string | null };
type AboutDiagnostics = { enabled: boolean; mode: 'event-recorder' };
export type AboutResource<T> = { value: T | null; status: 'unknown' | 'ready' | 'failed'; refreshing: boolean };
export type AboutState = {
  client: AboutResource<AboutClient>; host: AboutResource<AboutHost>;
  diagnostics: AboutResource<AboutDiagnostics>;
  exporting: boolean; diagnosticsBusy: boolean; exportOutcome: 'shared' | 'cancelled' | 'failed' | null;
  diagnosticsFailed: boolean; exportEventCount: number | null;
};

const object = (value: unknown) => strictRecord(value, 'about_invalid_snapshot');
/** Opaque strings (URLs, paths, exception messages) never become diagnostic versions. */
export const aboutVersion = (v: unknown): string | null => typeof v === 'string' && v.trim().length <= 96 && /^v?\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/.test(v.trim()) ? v.trim() : null;
export const aboutBuild = (v: unknown): string | null => typeof v === 'string' && v.trim() === v && /^\d{1,18}(?:\.\d{1,6}){0,2}$/.test(v) ? v : null;
export const parseAboutHost = (value: unknown): AboutHost => ({ version: aboutVersion(object(value).gcodeVersion) });
export const parseAboutClient = (value: unknown): AboutClient => { const r = object(value), update = object(r.updates).status; if (r.schemaVersion !== 1 || (update !== 'supported' && update !== 'unsupported')) throw new Error('about_invalid_metadata'); return { version: aboutVersion(r.version), build: aboutBuild(r.build), update }; };
export function aboutReadResponse(value: unknown): unknown {
  const r = object(value), s = r.status;
  if (typeof s !== 'number' || !Number.isInteger(s)) throw new Error('about_invalid_response');
  if (s < 200 || s >= 300) throw Object.assign(new Error('about_read_failed'), { status: s });
  return r.body;
}
const parseAboutDiagnostics = (v: unknown): AboutDiagnostics => { const r = object(v); if (r.schemaVersion !== 2 || r.mode !== 'event-recorder' || typeof r.enabled !== 'boolean') throw new Error('about_invalid_diagnostics'); return { enabled: r.enabled, mode: 'event-recorder' }; };
/** Closed projection, never a recursive redactor over private server objects. */
export const aboutSafeSnapshot = (state: AboutState) => ({
  schemaVersion: 1, host: { version: aboutVersion(state.host.value?.version), status: state.host.status },
});

export type AboutDependencies = {
  read: (path: '/api/system/info') => Promise<unknown>;
  call: (name: string, input?: Record<string, unknown>) => Promise<unknown>;
  current: () => boolean; deviceCurrent?: () => boolean; hostID: string | null; changed?: (state: AboutState) => void;
};

export function createSettingsAbout(initialDeps: AboutDependencies) {
  let deps = initialDeps, laneGen = 0, alive = true;
  const empty = <T>(): AboutResource<T> => ({ value: null, status: 'unknown', refreshing: false });
  let state: AboutState = { client: empty(), host: empty(), diagnostics: empty(), exporting: false, diagnosticsBusy: false, exportOutcome: null, exportEventCount: null, diagnosticsFailed: false };
  const laneGuard = (gen: number, device = false) => () => alive && gen === laneGen && (device ? (deps.deviceCurrent ?? deps.current)() : deps.current());
  const patch = (next: Partial<AboutState>, guard: () => boolean) => { if (guard()) { state = { ...state, ...next }; deps.changed?.(state); } };

  async function load<K extends typeof resourceKeys[number]>(key: K, read: (d: AboutDependencies) => Promise<unknown>, parse: (value: unknown) => NonNullable<AboutState[K]['value']>) {
    const gen = laneGen, d = deps;
    const guard = laneGuard(gen, key !== 'host');
    if (!guard() || state[key].refreshing || key === 'diagnostics' && (state.diagnosticsBusy || state.exporting)) return;
    patch({ [key]: { ...state[key], refreshing: true } } as Partial<AboutState>, guard);
    try {
      const value = parse(await read(d));
      patch({ [key]: { value, status: 'ready', refreshing: false } } as Partial<AboutState>, guard);
    } catch {
      patch({ [key]: { ...state[key], status: 'failed', refreshing: false } } as Partial<AboutState>, guard);
    }
  }

  const client = () => load('client', d => d.call('native.clientMetadata'), parseAboutClient);
  const host = () => load('host', d => d.read('/api/system/info'), parseAboutHost);
  const diagnostics = () => load('diagnostics', d => d.call('native.diagnostics.status'), parseAboutDiagnostics);

  return {
    state: () => state, client, host, diagnostics,
    refresh: () => Promise.all([client(), host(), diagnostics()]),
    dispose: () => { alive = false; },
    replaceLane(next: AboutDependencies) {
      laneGen++; deps = next;
      const cleared = Object.fromEntries(resourceKeys.map(k => [k, { ...state[k], refreshing: false }]));
      state = { ...state, ...cleared, diagnosticsBusy: false, exporting: false };
      next.changed?.(state);
    },
    async setDiagnostics(enabled: boolean) {
      const gen = laneGen, d = deps, g = laneGuard(gen, true);
      if (!g() || state.diagnosticsBusy || state.exporting || state.diagnostics.refreshing) return;
      patch({ diagnosticsBusy: true, diagnosticsFailed: false, exportOutcome: null }, g);
      try {
        const value = parseAboutDiagnostics(await d.call('native.diagnostics.setEnabled', { enabled }));
        if (value.enabled !== enabled) throw new Error('about_preference_not_saved');
        patch({ diagnostics: { value, status: 'ready', refreshing: false } }, g);
      } catch { patch({ diagnosticsFailed: true }, g); }
      finally { patch({ diagnosticsBusy: false }, g); }
    },
    async exportDiagnostics() {
      const gen = laneGen, d = deps, g = laneGuard(gen);
      if (!g() || !state.diagnostics.value?.enabled || state.diagnosticsBusy || state.exporting || !d.hostID) return;
      patch({ exporting: true, exportOutcome: null, exportEventCount: null }, g);
      try {
        const result = object(await d.call('native.diagnostics.export', { hostID: d.hostID, snapshot: aboutSafeSnapshot(state) }));
        if (!['shared', 'cancelled', 'failed'].includes(String(result.outcome))) throw new Error('about_invalid_export');
        patch({ exportOutcome: result.outcome as 'shared' | 'cancelled' | 'failed', exportEventCount: typeof result.eventCount === 'number' && Number.isInteger(result.eventCount) && result.eventCount >= 0 && result.eventCount <= 500 ? result.eventCount : null }, g);
      } catch { patch({ exportOutcome: 'failed' }, g); }
      finally { patch({ exporting: false }, g); }
    },
  };
}
