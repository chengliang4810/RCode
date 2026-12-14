import { batch, computed, effect, signal, untracked, type Signal } from 'nsh';
import type { ToastMessage } from './error-notice';
import { t } from './i18n';
import { createDebouncedCallback, createRuntimeEvent, createScopeLane } from './kit';
import { record, text } from './model';
import { orderProjectsById, sortProjectEntries, type ProjectSortOrder } from './shared/lib/projectOrder';
import type { ProjectEntry } from './shared/lib/api/types';

type Layout = { hubId: string; order: string[]; collapsed: Record<string, boolean> };
const settingsPath = '/api/config/settings';

export function createProjectsLayout(active: () => boolean, options?: { requireLifecycleActive?: boolean }) {
  const lane = createScopeLane({ active, ...options });
  const layout = signal<Layout | null>(null), sortOrder = signal<ProjectSortOrder | undefined>(undefined);
  const layoutError = signal<ToastMessage | null>(null), ready = signal(false);
  const orderIds = signal<string[]>([]);
  const activity = signal<Record<string, number>>({});
  let version = 0, since = 0, sequence = 0, writes = Promise.resolve();
  const slots = new Map<string, Signal<boolean | undefined>>();
  const optimistic = new Map<string, { value: boolean; seq: number }>();
  const resolved = (id: string) => optimistic.get(id)?.value ?? layout()?.collapsed[id];
  function collapsed(id: string) {
    let slot = slots.get(id);
    if (!slot) { slot = signal<boolean | undefined>(untracked(() => resolved(id))); slots.set(id, slot); }
    return slot();
  }
  function sync() {
    batch(() => { for (const [id, slot] of slots) if (untracked(slot) !== resolved(id)) slot.set(resolved(id)); });
  }
  function accept(value: unknown, hubId: string, write: boolean) {
    const settings = record(value), raw = record(settings.hubProjectLayout), order = raw.order;
    if (write || settings.hubProjectLayout != null) {
      if (!text(raw.hubId) || !Array.isArray(order) || !order.every(id => typeof id === 'string') ||
          Object.values(record(raw.collapsed)).some(v => typeof v !== 'boolean')) throw new Error('Invalid project layout');
    }
    const rank = record(settings.projectOrderActivity), mode = text(settings.projectSortOrder);
    const ids = Array.isArray(order) ? order as string[] : [];
    const prev = orderIds();
    if (!write || 'projectOrderActivity' in settings) since = typeof rank.since === 'number' ? rank.since : 0;
    batch(() => {
      if (!write || 'projectOrderActivity' in settings) activity.set(record(rank.byId) as Record<string, number>);
      if (prev.length !== ids.length || ids.some((id, i) => prev[i] !== id)) orderIds.set(ids);
      if (!write || 'projectSortOrder' in settings) sortOrder.set(['manual', 'recent', 'a-z', 'z-a', 'date-added'].includes(mode) ? mode as ProjectSortOrder : undefined);
      layout.set({ hubId: text(raw.hubId) || hubId, order: orderIds(), collapsed: record(raw.collapsed) as Record<string, boolean> });
      ready.set(true);
      layoutError.set(null);
      sync();
    });
  }
  const fail = () => layoutError.set({ kind: 'error', title: t('common.unavailable') });
  async function refresh() {
    const op = lane.lane();
    if (!op?.current()) return;
    const rev = ++version;
    try {
      const value = await op.request(settingsPath);
      if (op.current() && rev === version) accept(value, op.scope?.hostID || 'local', false);
    } catch { if (op.current() && rev === version) fail(); }
  }
  const schedule = createDebouncedCallback(() => { void refresh(); }, 150);
  createRuntimeEvent({ events: ['reconnected', 'gcode:event-stream-ready', 'gcode:projects-changed', 'gcode:project-order-changed'], active: lane.displayCurrent }, schedule.run);
  effect(() => {
    const op = lane.lane();
    untracked(() => {
      schedule.cancel(); version++; optimistic.clear(); writes = Promise.resolve();
      batch(() => { ready.set(false); layout.set(null); orderIds.set([]); layoutError.set(null); sortOrder.set(undefined); activity.set({}); sync(); });
      if (op?.current()) void refresh();
    });
  });
  function enqueue(body: unknown, changes: Record<string, boolean>) {
    const op = lane.lane(), hubId = layout()?.hubId;
    if (!hubId || !op?.current()) return;
    const seq = ++sequence;
    for (const [id, value] of Object.entries(changes)) optimistic.set(id, { value, seq });
    sync();
    const result = writes.then(async () => {
      if (!op.current()) return false;
      try {
        const value = await op.request(settingsPath, 'PUT', body);
        if (!op.current()) return false;
        version++;
        accept(value, hubId, true);
        return true;
      } catch { if (op.current()) fail(); return false; }
      finally {
        for (const id of Object.keys(changes)) if (optimistic.get(id)?.seq === seq) optimistic.delete(id);
        sync();
      }
    });
    writes = result.then(() => {});
    return result;
  }
  const save = (order: string[], changes: Record<string, boolean>) => enqueue({ hubProjectLayout: { hubId: layout()?.hubId, order, collapsed: changes } }, changes);
  const activityAt = (id: string) => activity()[id] ?? 0;
  const promote = (updates: Map<string, number>) => {
    if (!since || !layout()?.order.length || (sortOrder() && !['manual', 'recent'].includes(sortOrder()!))) return;
    const entries = [...updates].filter(([id, at]) => Number.isFinite(at) && at > (activity()[id] ?? since));
    if (entries.length) return enqueue({ promoteProjects: { activity: Object.fromEntries(entries) } }, {});
  };
  function orderProjects<T extends ProjectEntry>(projects: T[]) {
    const ordered = orderProjectsById(projects, orderIds());
    return sortProjectEntries(sortOrder() === 'recent' ? ordered.map(p => ({ ...p, lastOpenedAt: Math.max(p.lastOpenedAt ?? 0, activityAt(p.id)) })) : ordered, sortOrder());
  }
  return {
    layout, sortOrder, layoutError, ready, refresh, collapsed, activityAt, promote, orderProjects,
    current: computed(() => lane.current() && ready()),
    canOrder: () => ready() && lane.current() && (!sortOrder() || sortOrder() === 'manual'),
    saveOrder: (order: string[]) => save(order, {}) ?? Promise.resolve(false),
    setCollapsed: (id: string, value: boolean) => !!save([], { [id]: value }),
    setCollapsedBatch: (changes: Record<string, boolean>) => save([], changes),
  };
}

