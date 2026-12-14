import { BUILTIN_STARTERS, DEFAULT_GLOBAL_STARTERS, getBuiltInStarter, normalizeStarterLabel, sanitizeStarterRefs, starterKey, type DraftStarterRef } from './shared/lib/draftStarters';
import { createProjectIdFromPath } from './shared/lib/projectId';
import { rawModelVariants } from './chat-models-helpers';
import { list, record, text, type Row } from './model';
import type { NativeNewSessionSelection } from './new-session';

export { BUILTIN_STARTERS, DEFAULT_GLOBAL_STARTERS, getBuiltInStarter, normalizeStarterLabel, sanitizeStarterRefs, starterKey };
export type { DraftStarterRef };
export type StarterGroup = 'global' | 'project';
export type StarterItem = { ref: DraftStarterRef; group: StarterGroup; id: string; label: string; icon: typeof BUILTIN_STARTERS[number]['icon'] | 'terminal-box' | 'book-open'; submitText: string };
export type StarterRect = { id: string; x: number; y: number; width: number; height: number };
export const STARTER_TRASH = '__draft-starter-trash__';
export const starterID = (group: StarterGroup, ref: DraftStarterRef) => `${group}:${starterKey(ref)}`;
export const globalStarterRefs = (settings: Row): DraftStarterRef[] => sanitizeStarterRefs(Array.isArray(settings.draftStarters) ? settings.draftStarters : DEFAULT_GLOBAL_STARTERS);

export const resolveStarters = (refs: DraftStarterRef[], group: StarterGroup, commands: Row[], skills: Row[], label: (key: typeof BUILTIN_STARTERS[number]['labelKey']) => string): StarterItem[] =>
  refs.flatMap(ref => {
    const builtin = ref.type === 'command' ? getBuiltInStarter(ref.name) : undefined;
    if (!builtin && !(ref.type === 'command' ? commands : skills).some(row => row.name === ref.name)) return [];
    return [{ ref, group, id: starterID(group, ref), label: builtin ? label(builtin.labelKey) : normalizeStarterLabel(ref.name), icon: builtin?.icon ?? (ref.type === 'command' ? 'terminal-box' : 'book-open'), submitText: builtin?.command ?? `${ref.type === 'command' ? '/' : '@'}${ref.name}` }];
  });

export function moveStarter(refs: DraftStarterRef[], group: StarterGroup, fromID: string, toID: string): DraftStarterRef[] {
  const from = refs.findIndex(r => starterID(group, r) === fromID), to = refs.findIndex(r => starterID(group, r) === toID);
  if (from < 0 || to < 0 || from === to) return refs;
  const next = [...refs], [item] = next.splice(from, 1); next.splice(to, 0, item); return next;
}
export function closestStarter(rects: StarterRect[], active: StarterRect, dx: number, dy: number): string | null {
  const x = active.x + active.width / 2 + dx, y = active.y + active.height / 2 + dy;
  let nearest: string | null = null, distance = Infinity;
  for (const r of rects) {
    if (r.id === STARTER_TRASH) { if (x >= r.x && x <= r.x + r.width && y >= r.y && y <= r.y + r.height) return r.id; continue; }
    const next = Math.hypot(x - r.x - r.width / 2, y - r.y - r.height / 2);
    if (next < distance) { nearest = r.id; distance = next; }
  }
  return nearest;
}
/** Translation-only rect sorting, within the source group; never live-write ordering. */
export function starterShifts(activeID: string, overID: string | null, rects: StarterRect[]): Map<string, { x: number; y: number }> {
  const shifts = new Map<string, { x: number; y: number }>();
  if (!overID || overID === STARTER_TRASH || activeID === overID) return shifts;
  const members = rects.filter(r => r.id.startsWith(`${activeID.split(':')[0]}:`));
  const from = members.findIndex(r => r.id === activeID), to = members.findIndex(r => r.id === overID);
  if (from < 0 || to < 0) return shifts;
  for (let i = Math.min(from, to); i <= Math.max(from, to); i++) if (i !== from) { const own = members[i], target = members[from < to ? i - 1 : i + 1]; shifts.set(own.id, { x: target.x - own.x, y: target.y - own.y }); }
  return shifts;
}
export const starterTranslation = (id: string, activeID: string, overID: string | null, rects: StarterRect[]) => starterShifts(activeID, overID, rects).get(id) ?? { x: 0, y: 0 };

export function projectStarterLocation(home: string, projectPath: string) {
  const norm = (p: string) => p.replace(/\\/g, '/').replace(/\/+$/, ''), root = norm(projectPath), directory = `${norm(home)}/.config/gcode/projects`;
  if (!home.trim() || !root) throw new Error('new-session-invalid-project-scope');
  return { directory, path: `${directory}/${createProjectIdFromPath(root)}.json`, root };
}
export function projectStarterConfig(raw: unknown): Row {
  if (typeof raw !== 'string') throw new Error('new-session-invalid-project-config');
  if (!raw.trim()) return {};
  const value: unknown = JSON.parse(raw);
  if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error('new-session-invalid-project-config');
  return record(value);
}
const providerModels = (p: Row) => (Array.isArray(p.models) ? list(p.models) : Object.values(record(p.models)).map(record));

export function defaultDraftSelection(providers: Row[], last?: NativeNewSessionSelection['model']): NativeNewSessionSelection {
  if (last) {
    const provider = providers.find(p => p.id === last.providerID);
    const entry = provider && providerModels(provider).find(model => model.id === last.id);
    if (entry) {
      const { providerID, id, variant } = last;
      return { model: { providerID, id, ...(variant && rawModelVariants(entry.variants).includes(variant) ? { variant } : {}) } };
    }
  }
  for (const provider of providers) {
    const providerID = text(provider.id);
    const id = text(providerModels(provider).find(model => text(model.id))?.id);
    if (providerID && id) return { model: { providerID, id } };
  }
  return {};
}
