import type { Row } from './model';
import { isVisibleGlobalSession } from './shared/lib/session-retention-policy';

export type SettingsRequest = (path: string, method?: string, body?: unknown) => Promise<unknown>;
export type SettingsRequestLane = Readonly<{ request: SettingsRequest; current: () => boolean }>;
export const asRecord = (value: unknown): Row => value && typeof value === 'object' && !Array.isArray(value) ? value as Row : {};

/** Retained controllers replace authority explicitly and capture it per operation. */
export function createSettingsLaneOwner(send: SettingsRequest, current: () => boolean) {
  let assigned: SettingsRequestLane | null = null;
  function replaceLane(next: SettingsRequestLane | null) {
    assigned = null;
    if (!next) return;
    const valid = () => assigned === lane && next.current();
    const request: SettingsRequest = async (...args) => {
      if (!valid()) throw new Error('Runtime changed');
      const value = await next.request(...args);
      if (!valid()) throw new Error('Runtime changed');
      return value;
    };
    const lane: SettingsRequestLane = Object.freeze({ request, current: valid });
    assigned = lane;
  }
  replaceLane({ request: send, current });
  return { capture: () => assigned, replaceLane };
}

export const scopedSettingsPath = (path: string, directory?: string) => directory ? `${path}${path.includes('?') ? '&' : '?'}directory=${encodeURIComponent(directory)}` : path;

export function visibleArchivedSettingsSession(value: Row): boolean {
  if (!(Number(asRecord(value.time).archived) > 0) || value.parentID) return false;
  return isVisibleGlobalSession({ title: typeof value.title === 'string' ? value.title : '', metadata: asRecord(value.metadata) });
}

export function createSettingsArchiveRestore(send: SettingsRequest, current: () => boolean) {
  const transport = createSettingsLaneOwner(send, current);
  const pending = new Map<string, number>(), flights = new Map<string, object>();
  const dirOf = (session: Row) => asRecord(session.location).directory || session.directory;
  const restore = async (session: Row): Promise<void> => {
    const lane = transport.capture();
    if (!lane?.current()) throw new Error('Runtime changed');
    const id = session.id, directory = dirOf(session);
    if (typeof id !== 'string' || !id.trim() || typeof directory !== 'string' || !directory.trim()) throw new Error('Invalid archived session identity');
    const expectedArchivedAt = asRecord(session.time).archived ?? session.archivedAt;
    const key = JSON.stringify([id, directory]);
    if (flights.has(key)) throw new Error('Archive restore already pending');
    const flight = {}; flights.set(key, flight);
    const verify = (value: unknown) => {
      const result = settingsObject(value);
      if (result.id !== id || dirOf(result) !== directory || !result.time || typeof result.time !== 'object' || Array.isArray(result.time)) throw new Error('Invalid restored session identity');
      const archived = asRecord(result.time).archived;
      if (archived !== undefined && archived !== null && (typeof archived !== 'number' || !Number.isFinite(archived) || archived < 0)) throw new Error('Invalid restored archive state');
      return !(typeof archived === 'number' && archived > 0);
    };
    try {
      const previous = pending.get(key);
      const archived = typeof expectedArchivedAt === 'number' && Number.isSafeInteger(expectedArchivedAt) && expectedArchivedAt > 0;
      if (!archived && previous === undefined) throw new Error('Invalid archive timestamp');
      if (archived && previous !== expectedArchivedAt) {
        pending.set(key, expectedArchivedAt);
        const response = await lane.request(`/api/gcode/sessions/${encodeURIComponent(id)}/archive`, 'PUT', { archivedAt: 0, directory, expectedArchivedAt });
        if (!lane.current()) throw new Error('Runtime changed');
        const value = asRecord(response).session;
        if (value !== undefined && verify(value)) { pending.delete(key); return; }
      }
      // A confirmed or uncertain write is reconciled, never blindly replayed after a failed read.
      const response = settingsObject(await lane.request(scopedSettingsPath(`/api/session/${encodeURIComponent(id)}`, directory)));
      if (!lane.current()) throw new Error('Runtime changed');
      const restored = verify(response.data ?? response);
      pending.delete(key);
      if (!restored) throw new Error('Session is still archived');
    } finally { if (flights.get(key) === flight) flights.delete(key); }
  };
  return Object.assign(restore, { replaceLane(next: SettingsRequestLane | null) { transport.replaceLane(next); flights.clear(); } });
}

export function settingsObject(value: unknown): Row {
  if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error('Invalid settings response');
  const body = value as Row;
  if (body.ok === false || body.success === false) throw new Error(typeof body.error === 'string' ? body.error : 'Settings request failed');
  return body;
}

export function settingsRows(value: unknown): Row[] {
  if (!Array.isArray(value) || value.some(item => !item || typeof item !== 'object' || Array.isArray(item))) throw new Error('Invalid settings collection');
  return value as Row[];
}

export type SettingsDomain = 'agents' | 'commands' | 'mcp' | 'skills.installed' | 'providers';
export const settingsSkillReadOnly = (value: Row) => value.path === '<built-in>' || value.targetPath === '<built-in>';

/** Same Host hiddenModels preference consumed by the native and Web model pickers. */
export function settingsProviderModelsPatch(snapshot: unknown, providerID: string, modelIDs: readonly string[], added: boolean): { hiddenModels: Row[] } {
  const settings = settingsObject(snapshot);
  const hidden = settings.hiddenModels === undefined ? [] : settingsRows(settings.hiddenModels);
  if (hidden.some(item => typeof item.providerID !== 'string' || typeof item.modelID !== 'string')) throw new Error('Invalid hidden model preference');
  const ids = new Set(modelIDs);
  const retained = hidden.filter(item => item.providerID !== providerID || !ids.has(String(item.modelID)));
  return { hiddenModels: added ? retained : [...retained, ...[...ids].map(modelID => ({ providerID, modelID }))] };
}

export function subagentScope(value: unknown): 'user' | 'project' | 'builtin' {
  if (value !== 'user' && value !== 'project' && value !== 'builtin') throw new Error('Invalid subagent scope');
  return value;
}

function subagentRows(value: unknown): Row[] {
  const rows = settingsRows(value);
  for (const row of rows) {
    const scope = subagentScope(row.scope);
    if (!row.name || typeof row.name !== 'string' || row.id !== row.name || row.native !== true || (scope === 'builtin') !== (row.builtin === true)) throw new Error('Invalid subagent identity');
  }
  return rows;
}

export async function readSettingsAgentCatalog(send: SettingsRequest, directory?: string): Promise<Row[]> {
  return subagentRows(await send(`/api/agent${directory ? `?location%5Bdirectory%5D=${encodeURIComponent(directory)}` : ''}`));
}

export async function readSettingsCollection(send: SettingsRequest, domain: SettingsDomain, directory?: string): Promise<Row[]> {
  const scoped = (value: string) => scopedSettingsPath(value, directory);
  if (domain === 'providers') {
    const data = settingsObject(await send(scoped('/api/config/catalog/providers')));
    if (data.schemaVersion !== 1) throw new Error('Invalid provider catalog');
    return settingsRows(data.providers);
  }
  if (domain === 'mcp') return settingsRows(await send(scoped('/api/config/mcp')));
  if (domain === 'skills.installed') return settingsRows(settingsObject(await send(scoped('/api/config/skills?summary=true'))).skills);
  if (domain === 'commands') {
    const raw = await send(`/api/command${directory ? `?location%5Bdirectory%5D=${encodeURIComponent(directory)}` : ''}`);
    return settingsRows(Array.isArray(raw) ? raw : settingsObject(raw).data);
  }
  const rows = await readSettingsAgentCatalog(send, directory);
  const metadata = settingsObject(await send(scoped('/api/config/agents/metadata'), 'POST', { names: rows.map(item => item.name) }));
  const agents = settingsObject(metadata.agents);
  const names = new Set<string>();
  for (const item of rows) {
    const name = String(item.name);
    if (names.has(name) || settingsObject(agents[name]).scope !== item.scope) throw new Error('Inconsistent subagent metadata');
    names.add(name);
  }
  return rows;
}

const MUTATION_KEYS = {
  agents: ['description', 'model', 'prompt', 'steps', 'loadProjectAgents', 'color'],
  mcp: ['type', 'command', 'url', 'environment', 'headers', 'description', 'timeout', 'enabled'],
} as const;

/** Only documented domain fields cross the wire; never serialize a whole catalog row. */
export function settingsMutation(domain: SettingsDomain, name: string, draft: Row, create: boolean, directory?: string) {
  if (domain === 'agents' && subagentScope(draft.scope) === 'builtin' &&
      (create || (draft.model === undefined && draft.loadProjectAgents === undefined) ||
       (draft.model !== undefined && draft.model !== null && typeof draft.model !== 'string') ||
       (draft.loadProjectAgents !== undefined && typeof draft.loadProjectAgents !== 'boolean') ||
       Object.keys(draft).some(key => !['scope', 'model', 'loadProjectAgents'].includes(key)))) {
    throw new Error('Built-in subagents are read-only except for model and project instructions');
  }
  if (domain === 'skills.installed' && settingsSkillReadOnly(draft)) throw new Error('Built-in skills are read-only');
  const pick = (keys: readonly string[]) => Object.fromEntries(keys.filter(key => draft[key] !== undefined).map(key => [key, draft[key]]));
  let path = `/api/config/${domain === 'skills.installed' ? 'skills' : domain}/${encodeURIComponent(name)}`;
  let body: Row;
  if (domain === 'agents') body = { native: pick(MUTATION_KEYS.agents), scope: draft.scope };
  else if (domain === 'commands') body = pick(create ? ['description', 'template', 'model', 'scope'] : ['description', 'template', 'model']);
  else if (domain === 'mcp') body = { ...pick(MUTATION_KEYS.mcp), scope: 'user' };
  else if (domain === 'skills.installed') body = pick(create ? ['name', 'description', 'instructions', 'scope', 'source', 'supportingFiles'] : ['description', 'instructions', 'supportingFiles', 'targetPath']);
  else throw new Error('Provider models use their dedicated mutation');
  return { path: scopedSettingsPath(path, directory), method: create ? 'POST' : 'PATCH', body };
}

/** A failed write keeps the draft and loaded revision. A successful write is not repeated after refresh failure. */
export function createSettingsTransaction(send: SettingsRequest, current: () => boolean) {
  let pending = false;
  return async (path: string, method: string, body?: unknown): Promise<Row> => {
    if (pending) throw new Error('Settings write already pending');
    if (!current()) throw new Error('Runtime changed');
    pending = true;
    try {
      const result = await send(path, method, body);
      if (!current()) throw new Error('Runtime changed');
      return result === null || result === undefined || result === true ? {} : settingsObject(result);
    } finally { pending = false; }
  };
}
