import { orderProjectsById, sortProjectEntries } from './shared/lib/projectOrder';
import { sessionActivityAt, type Project, type ProjectSortOrder, type Row, type Session } from './model';
import {
  orderPinnedSessions,
  orderTaskSessions,
  PINNED_SESSION_ORDER_SCOPE,
  TASK_SESSION_ORDER_SCOPE,
  type SessionOrderSnapshot,
} from './session-order';
export function localSessionEntityKey(sessionId: string): string {
  return `local:${sessionId}`;
}

export type UnifiedProjectOrigin = Readonly<{ kind: 'local'; project: Project }>;

export type UnifiedProjectRecord = Readonly<{
  id: string;
  label: string;
  path: string;
  addedAt?: number;
  lastOpenedAt?: number;
  sessionCount: number;
  origin: UnifiedProjectOrigin;
}>;

export type UnifiedSessionOrigin = Readonly<{ kind: 'local'; session: Session }>;

/**
 * Unified sidebar session record consumed by both Projects tree rows and Tasks cards.
 * High-frequency status flags (active/busy/unread/pinned/runStartAt) are subscribed
 * via O(1) leaf key-sets/maps keyed by `entityKey`, so live status ticks never force
 * structural sidebar row rebuilds.
 */
export type DesktopSidebarSessionSubtitle = Readonly<
  | { kind: 'branch'; label: string }
  | { kind: 'worktree'; label: string }
>;

function normalizeSidebarDir(value?: string | null): string {
  const trimmed = typeof value === 'string' ? value.trim() : '';
  if (!trimmed) return '';
  return trimmed.replace(/\\/g, '/').replace(/\/+$/, '') || '/';
}

function sidebarDirBasename(value?: string | null): string {
  const normalized = normalizeSidebarDir(value);
  if (!normalized || normalized === '/') return '';
  const segments = normalized.split('/').filter(Boolean);
  return segments[segments.length - 1] ?? '';
}

/**
 * Formats the directory label for a branchless linked worktree (e.g. Detached HEAD):
 * shows the worktree directory name (plus relative subpath if nested inside a monorepo worktree).
 */
export function formatWorktreeDirectorySubtitle(
  checkoutPath?: string | null,
  sessionDirectory?: string | null,
  preferredName?: string | null,
): string {
  const normCheckout = normalizeSidebarDir(checkoutPath);
  const normSession = normalizeSidebarDir(sessionDirectory);
  const base =
    preferredName?.trim() ||
    sidebarDirBasename(normCheckout) ||
    sidebarDirBasename(normSession);
  if (!base) return '';
  if (normCheckout && normSession && normSession !== normCheckout) {
    const prefix = normCheckout === '/' ? '/' : `${normCheckout}/`;
    if (normSession.startsWith(prefix)) {
      const relative = normSession.slice(prefix.length).replace(/^\/+|\/+$/g, '');
      if (relative) return `${base}/${relative}`;
    }
  }
  return base;
}

export type UnifiedSessionRecord = Readonly<{
  entityKey: string;
  orderId: string;
  sessionId: string;
  directory: string;
  title: string;
  activityAt: number;
  createdAt: number;
  metadata?: Row;
  branch?: string;
  worktreeLabel?: string;
  projectLabel?: string;
  origin: UnifiedSessionOrigin;
}>;

/**
 * Unified 6-kind flat virtualized row schema for DesktopSidebar `<List>`.
 */
export type UnifiedSidebarRow =
  | Readonly<{ kind: 'section-header'; key: string; label: string }>
  | Readonly<{ kind: 'project-header'; key: string; project: UnifiedProjectRecord }>
  | Readonly<{ kind: 'session-row'; key: string; item: UnifiedSessionRecord; depth: number; dragScope: string }>
  | Readonly<{ kind: 'task-card'; key: string; item: UnifiedSessionRecord; dragScope: string }>
  | Readonly<{
      kind: 'project-footer';
      key: string;
      projectId: string;
      mode: 'show-more' | 'show-fewer';
      remaining: number;
      project: UnifiedProjectRecord;
    }>
  | Readonly<{ kind: 'empty-state'; key: 'empty-projects' | 'empty-tasks'; view: 'projects' | 'tasks' }>;

export type LocalProjectSourceInput = Readonly<{
  project: Project;
  sessions: readonly Session[];
  allSessions: readonly Session[];
}>;

export function toLocalSessionRecord(session: Session): UnifiedSessionRecord {
  return {
    entityKey: localSessionEntityKey(session.id),
    orderId: session.id,
    sessionId: session.id,
    directory: session.directory,
    title: session.title,
    activityAt: sessionActivityAt(session),
    createdAt: session.created ?? 0,
    metadata: session.metadata,
    origin: { kind: 'local', session },
  };
}

export function projectUnifiedProjects(input: {
  activityAt?: (id: string) => number;
  localGroups: readonly LocalProjectSourceInput[];
  layoutOrder?: readonly string[];
  sortOrder?: ProjectSortOrder;
}): UnifiedProjectRecord[] {
  const combined: UnifiedProjectRecord[] = [
    ...input.localGroups.map(group => ({
      id: group.project.id,
      label: group.project.label || group.project.name,
      path: group.project.path,
      ...(group.project.addedAt !== undefined ? { addedAt: group.project.addedAt } : {}),
      ...(group.project.lastOpenedAt !== undefined ? { lastOpenedAt: group.project.lastOpenedAt } : {}),
      sessionCount: group.sessions.length,
      origin: { kind: 'local' as const, project: group.project },
    })),
  ];

  const byLayout = orderProjectsById(combined, input.layoutOrder);
  if (!input.sortOrder || input.sortOrder === 'manual') return byLayout;
  if (input.sortOrder === 'recent' && input.activityAt) {
    return sortProjectEntries(byLayout.map(p => ({ ...p, lastOpenedAt: Math.max(p.lastOpenedAt ?? 0, input.activityAt!(p.id)) })), 'recent');
  }
  return sortProjectEntries(byLayout, input.sortOrder);
}

export function projectUnifiedPinned(input: {
  localPinned: readonly Session[];
  sessionOrder: SessionOrderSnapshot | null | undefined;
}): UnifiedSessionRecord[] {
  type Orderable = {
    id: string;
    updated: number;
    created: number;
    metadata?: Row;
    record: UnifiedSessionRecord;
  };

  const items: Orderable[] = [];

  for (const session of input.localPinned) {
    const rec = toLocalSessionRecord(session);
    items.push({
      id: rec.orderId,
      updated: rec.activityAt,
      created: rec.createdAt,
      metadata: rec.metadata,
      record: rec,
    });
  }

  return orderPinnedSessions(items, input.sessionOrder).map(item => item.record);
}

export function projectUnifiedActiveTasks(input: {
  localActive: readonly Session[];
  pendingRequestSessionIds: ReadonlySet<string>;
  sessionOrder: SessionOrderSnapshot | null | undefined;
}): UnifiedSessionRecord[] {
  type Orderable = {
    id: string;
    updated: number;
    created: number;
    attention: number;
    metadata?: Row;
    record: UnifiedSessionRecord;
  };

  const combined: Orderable[] = [];

  for (const session of input.localActive) {
    const rec = toLocalSessionRecord(session);
    combined.push({
      id: rec.orderId,
      updated: rec.activityAt,
      created: rec.createdAt,
      attention: input.pendingRequestSessionIds.has(session.id) ? 0 : 1,
      metadata: rec.metadata,
      record: rec,
    });
  }

  combined.sort((a, b) => a.attention - b.attention || b.updated - a.updated);
  return orderTaskSessions(combined, input.sessionOrder, item => item.updated).map(item => item.record);
}

function selectVisibleSlice<T>(
  items: readonly T[],
  limit: number,
  isAlwaysVisible: (item: T) => boolean,
): T[] {
  const boundary = Math.min(items.length, Math.max(0, limit));
  const visible = items.slice(0, boundary);
  for (let i = boundary; i < items.length; i++) {
    const item = items[i];
    if (item && isAlwaysVisible(item)) visible.push(item);
  }
  return visible;
}

export type LocalDirectoryPaginationCandidate = Readonly<{
  directory: string;
  hasMore: boolean;
  loading: boolean;
  oldestLoadedAt: number | null;
}>;

/**
 * Selects up to `maxDirectories` local directories to fetch the next cursor page for when
 * expanding a local project in the sidebar. Prioritizes the directory with the freshest
 * loaded tail boundary (K-way merge order) so newer unpaged sessions appear before older ones.
 */
export function selectLocalDirectoriesToPaginate(input: {
  candidates: readonly LocalDirectoryPaginationCandidate[];
  loadedSessions: readonly Session[];
  nextVisibleLimit: number;
  maxDirectories?: number;
}): string[] {
  const maxDirs = Math.max(1, input.maxDirectories ?? 2);
  const eligible = input.candidates.filter(c => c.hasMore && !c.loading);
  if (eligible.length === 0) return [];
  const needByCount = input.loadedSessions.length < input.nextVisibleLimit;
  const boundarySession =
    !needByCount && input.nextVisibleLimit > 0
      ? input.loadedSessions[input.nextVisibleLimit - 1]
      : undefined;
  const boundaryAt = boundarySession ? sessionActivityAt(boundarySession) : null;
  const needed = needByCount
    ? eligible
    : eligible.filter(c => c.oldestLoadedAt === null || (boundaryAt !== null && c.oldestLoadedAt >= boundaryAt));
  if (needed.length === 0) return [];
  const sorted = [...needed].sort((a, b) => {
    const aKnown = a.oldestLoadedAt !== null;
    const bKnown = b.oldestLoadedAt !== null;
    if (aKnown && bKnown) return b.oldestLoadedAt! - a.oldestLoadedAt!;
    if (aKnown !== bKnown) return aKnown ? -1 : 1;
    return 0;
  });
  return sorted.slice(0, maxDirs).map(c => c.directory);
}

/**
 * Pure projection from unified projects/pinned/tasks into the flat 6-kind row list
 * rendered by DesktopSidebar's single virtualized `<List>`.
 */
export function buildUnifiedSidebarRows(input: {
  view: 'projects' | 'tasks';
  pinnedLabel: string;
  searchQuery: string;
  pinned: readonly UnifiedSessionRecord[];
  activeTasks: readonly UnifiedSessionRecord[];
  projects: readonly UnifiedProjectRecord[];
  localSessionsByProjectId: ReadonlyMap<string, readonly Session[]>;
  localHasMoreByProjectId?: ReadonlyMap<string, boolean>;
  collapsedProjects: ReadonlySet<string>;
  localVisibleLimits: Readonly<Record<string, number>>;
  alwaysVisibleLocalIds: ReadonlySet<string> | null;
  defaultVisibleLimit?: number;
}): UnifiedSidebarRow[] {
  const defaultLimit = input.defaultVisibleLimit ?? 5;
  const rows: UnifiedSidebarRow[] = [];
  const q = input.searchQuery;

  if (input.view === 'tasks') {
    if (input.pinned.length === 0 && input.activeTasks.length === 0) {
      rows.push({ kind: 'empty-state', key: 'empty-tasks', view: 'tasks' });
      return rows;
    }
    for (const item of input.pinned) {
      rows.push({
        kind: 'task-card',
        key: `pin:${item.orderId}`,
        item,
        dragScope: PINNED_SESSION_ORDER_SCOPE,
      });
    }
    for (const item of input.activeTasks) {
      rows.push({
        kind: 'task-card',
        key: `task:${item.orderId}`,
        item,
        dragScope: TASK_SESSION_ORDER_SCOPE,
      });
    }
    return rows;
  }

  if (input.pinned.length > 0) {
    rows.push({ kind: 'section-header', key: 'hdr:pinned', label: input.pinnedLabel });
    for (const item of input.pinned) {
      rows.push({
        kind: 'session-row',
        key: `pin:${item.orderId}`,
        item,
        depth: 0,
        dragScope: PINNED_SESSION_ORDER_SCOPE,
      });
    }
  }

  if (input.projects.length === 0) {
    rows.push({ kind: 'empty-state', key: 'empty-projects', view: 'projects' });
    return rows;
  }

  for (const project of input.projects) {
    rows.push({ kind: 'project-header', key: `proj:${project.id}`, project });
    if (input.collapsedProjects.has(project.id)) continue;

    if (project.origin.kind === 'local') {
      const sessions = input.localSessionsByProjectId.get(project.id) ?? [];
      const limit = input.localVisibleLimits[project.id] ?? defaultLimit;
      const visible = q
        ? sessions
        : selectVisibleSlice(
            sessions,
            limit,
            s => Boolean(input.alwaysVisibleLocalIds?.has(s.id)),
          );
      const scopeId = `project:${project.id}`;
      for (const s of visible) {
        rows.push({
          kind: 'session-row',
          key: `ses:${s.id}`,
          item: toLocalSessionRecord(s),
          depth: 1,
          dragScope: scopeId,
        });
      }
      const remaining = q ? 0 : sessions.length - visible.length;
      const hasMore = !q && Boolean(input.localHasMoreByProjectId?.get(project.id));
      const canShowMore = !q && (remaining > 0 || hasMore);
      const canShowFewer = !q && limit > defaultLimit && sessions.length > defaultLimit;
      if (canShowFewer) {
        rows.push({
          kind: 'project-footer',
          key: `fewer:${project.id}`,
          projectId: project.id,
          mode: 'show-fewer',
          remaining: 0,
          project,
        });
      }
      if (canShowMore) {
        rows.push({
          kind: 'project-footer',
          key: `more:${project.id}`,
          projectId: project.id,
          mode: 'show-more',
          remaining,
          project,
        });
      }
    }
  }

  return rows;
}

function sameUnifiedProjectRecord(a: UnifiedProjectRecord, b: UnifiedProjectRecord): boolean {
  if (a === b) return true;
  if (
    a.id !== b.id ||
    a.label !== b.label ||
    a.path !== b.path ||
    a.sessionCount !== b.sessionCount ||
    a.origin.kind !== b.origin.kind
  ) {
    return false;
  }
    return a.origin.project === b.origin.project;
}

function sameUnifiedSessionRecord(a: UnifiedSessionRecord, b: UnifiedSessionRecord): boolean {
  if (a === b) return true;
  if (
    a.entityKey !== b.entityKey ||
    a.orderId !== b.orderId ||
    a.title !== b.title ||
    a.activityAt !== b.activityAt ||
    a.branch !== b.branch ||
    a.worktreeLabel !== b.worktreeLabel ||
    a.projectLabel !== b.projectLabel ||
    a.origin.kind !== b.origin.kind
  ) {
    return false;
  }
    return a.origin.session === b.origin.session;
}

export function sameUnifiedSidebarRow(a: UnifiedSidebarRow, b: UnifiedSidebarRow): boolean {
  if (a === b) return true;
  if (a.kind !== b.kind || a.key !== b.key) return false;
  switch (a.kind) {
    case 'section-header':
      return a.label === (b as typeof a).label;
    case 'project-header':
      return sameUnifiedProjectRecord(a.project, (b as typeof a).project);
    case 'session-row': {
      const other = b as typeof a;
      return a.depth === other.depth && a.dragScope === other.dragScope && sameUnifiedSessionRecord(a.item, other.item);
    }
    case 'task-card': {
      const other = b as typeof a;
      return a.dragScope === other.dragScope && sameUnifiedSessionRecord(a.item, other.item);
    }
    case 'project-footer': {
      const other = b as typeof a;
      return (
        a.projectId === other.projectId &&
        a.mode === other.mode &&
        a.remaining === other.remaining &&
        sameUnifiedProjectRecord(a.project, other.project)
      );
    }
    case 'empty-state':
      return a.view === (b as typeof a).view;
  }
}

/**
 * O(N) structural sharing over `UnifiedSidebarRow[]` so unchanged `<List>` cells
 * keep identical references and skip downstream re-evaluation.
 */
export function stabilizeUnifiedSidebarRows(
  prevRows: readonly UnifiedSidebarRow[],
  prevByKey: ReadonlyMap<string, UnifiedSidebarRow>,
  rawRows: UnifiedSidebarRow[],
): { rows: UnifiedSidebarRow[]; byKey: Map<string, UnifiedSidebarRow>; unchanged: boolean } {
  let allSame = rawRows.length === prevRows.length;
  const nextByKey = new Map<string, UnifiedSidebarRow>();
  for (let i = 0; i < rawRows.length; i++) {
    const candidate = rawRows[i]!;
    const prev = prevByKey.get(candidate.key);
    const chosen = prev && sameUnifiedSidebarRow(prev, candidate) ? prev : candidate;
    rawRows[i] = chosen;
    nextByKey.set(chosen.key, chosen);
    if (allSame && prevRows[i] !== chosen) allSame = false;
  }
  if (allSame) {
    return { rows: prevRows as UnifiedSidebarRow[], byKey: prevByKey as Map<string, UnifiedSidebarRow>, unchanged: true };
  }
  return { rows: rawRows, byKey: nextByKey, unchanged: false };
}

export function estimateUnifiedRowHeight(
  row: UnifiedSidebarRow,
  hasLocalBranch?: (session: Session) => boolean,
): number {
  switch (row.kind) {
    case 'section-header':
      return 22;
    case 'project-header':
      return 32;
    case 'project-footer':
      return 28;
    case 'task-card':
      return 58;
    case 'session-row':
      if (row.dragScope === PINNED_SESSION_ORDER_SCOPE) return 49;
      if (row.item.origin.kind === 'local') {
        return hasLocalBranch?.(row.item.origin.session) ? 49 : 35;
      }
      return row.item.branch || row.item.worktreeLabel ? 49 : 35;
    case 'empty-state':
      return 96;
  }
}


export const UNIFIED_PROJECTS_DRAG_SCOPE = '__projects__';

/** `pinned`/`tasks` order by canonical `orderId`; project scopes order by bare session id. */
export type UnifiedDragScopeKind = 'projects' | 'pinned' | 'tasks' | 'project';

export function parseUnifiedDragScope(
  scopeKey: string,
): Readonly<{ kind: UnifiedDragScopeKind; projectId?: string }> | null {
  if (scopeKey === UNIFIED_PROJECTS_DRAG_SCOPE) return { kind: 'projects' };
  if (scopeKey === PINNED_SESSION_ORDER_SCOPE) return { kind: 'pinned' };
  if (scopeKey === TASK_SESSION_ORDER_SCOPE) return { kind: 'tasks' };
  if (scopeKey.startsWith('project:')) return { kind: 'project', projectId: scopeKey.slice('project:'.length) };
  return null;
}

/** Rows (in visual order) that participate in the drag scope. */
export function unifiedRowsForDragScope(
  rows: readonly UnifiedSidebarRow[],
  scopeKey: string,
): UnifiedSidebarRow[] {
  if (scopeKey === UNIFIED_PROJECTS_DRAG_SCOPE) return rows.filter(row => row.kind === 'project-header');
  return rows.filter(
    row => (row.kind === 'session-row' || row.kind === 'task-card') && row.dragScope === scopeKey,
  );
}

/**
 * Persistent identity a row contributes to its scope's order:
 */
export function unifiedDragRowIdentity(row: UnifiedSidebarRow, scopeKey: string): string | null {
  const scope = parseUnifiedDragScope(scopeKey);
  if (!scope) return null;
  if (scope.kind === 'projects') return row.kind === 'project-header' ? row.project.id : null;
  if (row.kind !== 'session-row' && row.kind !== 'task-card') return null;
  return scope.kind === 'pinned' || scope.kind === 'tasks' ? row.item.orderId : row.item.sessionId;
}

/** Translates drag row keys into scope identities by looking rows up in the current `UnifiedSidebarRow` list. */
export function resolveUnifiedDragCommit(
  rows: readonly UnifiedSidebarRow[],
  scopeKey: string,
  activeKey: string,
  overKey: string,
  visibleKeys: readonly string[],
): Readonly<{ activeId: string; overId: string; visibleIds: string[] }> | null {
  const byKey = new Map<string, UnifiedSidebarRow>();
  for (const row of unifiedRowsForDragScope(rows, scopeKey)) byKey.set(row.key, row);
  const identity = (key: string) => {
    const row = byKey.get(key);
    return row ? unifiedDragRowIdentity(row, scopeKey) : null;
  };
  const activeId = identity(activeKey);
  const overId = identity(overKey);
  if (!activeId || !overId) return null;
  const visibleIds = visibleKeys.map(identity).filter((id): id is string => id !== null);
  return { activeId, overId, visibleIds };
}

/** Orderable shape consumed by `buildSessionReorderMutation` for `__pinned__` / `__tasks__` commits. */
export function unifiedOrderableItems(
  items: readonly UnifiedSessionRecord[],
): Array<{ id: string; updated: number }> {
  return items.map(item => ({ id: item.orderId, updated: item.activityAt }));
}
