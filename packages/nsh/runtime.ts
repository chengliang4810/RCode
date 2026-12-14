import { host } from 'nsh';
import { record, isSupportedConnection, type Connection } from './model';
import { runtimeScopeFrom, type RuntimeScope } from './runtime-scope';

export async function native<T>(name: string, body: Record<string, unknown> = {}, options?: { timeout: number }): Promise<T> {
  if (!host.available()) throw new Error('This build requires the GCode native host');
  return await (options ? host.call(name, body, options) : host.call(name, body)) as T;
}
/**
 * SDK gap: NSH cannot bundle the runtime SDK. This narrow native boundary keeps
 * the same official v2 shallow-proxy method/path/query/JSON wire as UI sync APIs.
 * The native host owns credentials, Authorization, JSON headers and connection fencing; no
 * credential or endpoint is cached by the JS request layer.
 */
export type RawNativeResponse = { status: number; body: unknown };
export type NativeMessageStreamTransport = 'auto' | 'ws' | 'sse';
async function callRaw(name: string, payload: Record<string, unknown>, timeout?: number): Promise<RawNativeResponse> {
  const r = await native<RawNativeResponse>(name, payload, timeout === undefined ? undefined : { timeout });
  if (!r || !Number.isInteger(r.status) || r.status < 100 || r.status > 599 || !Object.prototype.hasOwnProperty.call(r, 'body')) throw new Error('Invalid native response');
  return r;
}
const unwrapRaw = (raw: (path: string, method?: string, body?: unknown) => Promise<RawNativeResponse>) => async (path: string, method = 'GET', body?: unknown): Promise<unknown> => {
  const r = await raw(path, method, body);
  if (r.status >= 200 && r.status < 300) return r.body;
  const b = record(r.body);
  throw Object.assign(new Error(`HTTP ${r.status}: ${String(b.message || b.error || '')}`), { status: r.status, ...(typeof b.code === 'string' ? { code: b.code } : {}) });
};

const COALESCEABLE_READ_PREFIXES = [
  '/api/config/catalog/providers',
  '/api/agent',
  '/api/session/active',
  '/api/config/settings',
  '/api/git/status',
  '/api/gcode/assistants/snapshot',
];
const inFlightSafeReads = new Map<string, Promise<RawNativeResponse>>();

function isCoalesceableReadPath(path: string): boolean {
  const q = path.indexOf('?');
  const pathname = q >= 0 ? path.slice(0, q) : path;
  return COALESCEABLE_READ_PREFIXES.includes(pathname);
}

/** Capture once at owner creation; every continuation keeps this same immutable lease. */
export function bindRawRequest(scope: RuntimeScope | null) {
  const expectedHost = runtimeScopeFrom(scope);
  return async (path: string, method = 'GET', body?: unknown): Promise<RawNativeResponse> => {
    const verb = method.toUpperCase();
    if (!/^[A-Z]+$/.test(verb)) throw new Error('invalid_http_method');
    if (verb !== 'GET' && !expectedHost) throw new Error('scope_required');
    let timeout: number | undefined;
    if (verb === 'POST') {
      if (/^\/api\/session\/[^/?]+\/generate(?:\?|$)/.test(path)) timeout = 0;
    }
    if (verb === 'GET' && expectedHost && body === undefined && isCoalesceableReadPath(path)) {
      const key = `${expectedHost.hostID}\0${expectedHost.lease}\0${path}`;
      const existing = inFlightSafeReads.get(key);
      if (existing) return existing;
      const flight = callRaw('runtime.request', { path, method: verb, expectedHost }, timeout);
      const clear = () => { if (inFlightSafeReads.get(key) === flight) inFlightSafeReads.delete(key); };
      void flight.then(clear, clear);
      inFlightSafeReads.set(key, flight);
      return flight;
    }
    return callRaw('runtime.request', { path, method: verb, ...(body === undefined ? {} : { body }), ...(expectedHost ? { expectedHost } : {}) }, timeout);
  };
}
export const bindRequest = (scope: RuntimeScope | null) => unwrapRaw(bindRawRequest(scope));

/** Legacy unbound reads only. Never infer current write authority here. */
export const request = bindRequest(null);
export type ConnectionSnapshot = { connections: Connection[]; selected: string | null; runtimeScope: RuntimeScope | null };
const isSafeToken = (v: unknown) => typeof v === 'string' && /^[a-zA-Z0-9_-]{1,128}$/.test(v);

export function connectionSnapshotFrom(value: unknown): ConnectionSnapshot {
  const f = record(value);
  if (!Array.isArray(f.connections) || !(f.selected === null || typeof f.selected === 'string')) throw new Error('Invalid connection snapshot');
  const entries = f.connections.map(entry => {
    const c = record(entry);
    if (typeof c.id !== 'string' || !c.id || typeof c.url !== 'string' || !c.url) throw new Error('Invalid connection snapshot');
    if (c.authorizationID !== undefined && !isSafeToken(c.authorizationID)) throw new Error('Invalid connection authorization');
    if (c.transportID !== undefined && !isSafeToken(c.transportID)) throw new Error('Invalid connection transport identity');
    return c as Connection;
  });
  if (f.selected !== null && !entries.some(e => e.id === f.selected)) throw new Error('Invalid connection selection');
  const runtimeScope = runtimeScopeFrom(f.runtimeScope);
  if (runtimeScope && runtimeScope.hostID !== f.selected) throw new Error('Invalid connection runtime scope');
  const connections = entries.filter(isSupportedConnection);
  const selected = connections.some(entry => entry.id === f.selected) ? f.selected : null;
  return { connections, selected, runtimeScope: selected ? runtimeScope : null };
}
export const connections = async (): Promise<ConnectionSnapshot> => connectionSnapshotFrom(await native('connection.list'));
export const query = (directory: string) => `directory=${encodeURIComponent(directory)}`;
export const sessionPath = (sessionID: string, suffix: string) => `/api/session/${encodeURIComponent(sessionID)}/${suffix}`;
export const assistantPath = (assistantID: string, suffix: string) => `/api/gcode/assistants/${encodeURIComponent(assistantID)}/${suffix}`;
