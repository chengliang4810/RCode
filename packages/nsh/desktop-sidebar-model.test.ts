import { describe, expect, it } from 'vitest';
import {
  buildUnifiedSidebarRows,
  estimateUnifiedRowHeight,
  formatWorktreeDirectorySubtitle,
  parseUnifiedDragScope,
  projectUnifiedActiveTasks,
  projectUnifiedPinned,
  projectUnifiedProjects,
  resolveUnifiedDragCommit,
  selectLocalDirectoriesToPaginate,
  stabilizeUnifiedSidebarRows,
  unifiedDragRowIdentity,
  unifiedOrderableItems,
  unifiedRowsForDragScope,
  toLocalSessionRecord,
  type UnifiedSidebarRow,
} from './desktop-sidebar-model';
import { type Project, type Session } from './model';
import {
  PINNED_SESSION_ORDER_SCOPE,
  TASK_SESSION_ORDER_SCOPE,
  type SessionOrderSnapshot,
} from './session-order';

const makeLocalProject = (id: string, name: string, pathValue: string, extra: Partial<Project> = {}): Project => ({
  id,
  name,
  label: name,
  path: pathValue,
  ...extra,
});

const makeLocalSession = (id: string, title: string, updated: number, created = updated): Session => ({
  id,
  title,
  directory: '/local/repo',
  updated,
  created,
});

const ids = (items: ReadonlyArray<{ origin: { kind: string }; sessionId: string }>) => items.map(item => `${item.origin.kind}:${item.sessionId}`);

describe('desktop-sidebar-model projections (Electron unified interleaving parity)', () => {
  const localA = makeLocalProject('local-gcode', 'gcode', '/Users/dev/gcode', { addedAt: 100, lastOpenedAt: 700 });
  const localB = makeLocalProject('local-alpha', 'alpha', '/Users/dev/alpha', { addedAt: 300, lastOpenedAt: 300 });
  const localGroups = [
    { project: localA, sessions: [], allSessions: [] },
    { project: localB, sessions: [], allSessions: [] },
  ];
    it('respects manual and alphabetical ordering while ignoring stale project ids', () => {
    expect(projectUnifiedProjects({ localGroups, layoutOrder: ['missing', localB.id] }).map(p => p.id)).toEqual([localB.id, localA.id]);
    expect(projectUnifiedProjects({ localGroups, sortOrder: 'a-z' }).map(p => p.id)).toEqual([localB.id, localA.id]);
  });

  it('prioritizes pending requests and honors manual task ordering', () => {
    const localNew = makeLocalSession('local-1', 'Local recent', 500);
    const localOld = makeLocalSession('local-2', 'Local older', 100);
    const localPending = makeLocalSession('local-pending', 'Needs approval', 50);

    const natural = projectUnifiedActiveTasks({
      localActive: [localNew, localOld, localPending],
      pendingRequestSessionIds: new Set(['local-pending']),
      sessionOrder: null,
    });

    expect(ids(natural)).toEqual(['local:local-pending', 'local:local-1', 'local:local-2']);
    const snapshot: SessionOrderSnapshot = {
      revision: 3,
      sessionOrderByScope: {
        [TASK_SESSION_ORDER_SCOPE]: [localOld.id, localNew.id],
      },
      sessionOrderActivityByScope: {
        [TASK_SESSION_ORDER_SCOPE]: {
          [localOld.id]: 100,
          [localNew.id]: 500,
        },
      },
    };
    const ordered = projectUnifiedActiveTasks({
      localActive: [localNew, localOld],
      pendingRequestSessionIds: new Set(),
      sessionOrder: snapshot,
    });
    expect(ids(ordered)).toEqual(['local:local-2', 'local:local-1']);
  });
});

describe('unified rows, structural sharing and drag scopes', () => {
  const projectA = makeLocalProject('proj-a', 'A', '/a');
  const sessionsA = [makeLocalSession('a1', 'A one', 300), makeLocalSession('a2', 'A two', 200), makeLocalSession('a3', 'A three', 100)];
  const build = (overrides: Partial<Parameters<typeof buildUnifiedSidebarRows>[0]> = {}) => {
    const projects = projectUnifiedProjects({
      localGroups: [{ project: projectA, sessions: sessionsA, allSessions: sessionsA }],
    });
    const pinned = projectUnifiedPinned({
      localPinned: [sessionsA[0]!],
      sessionOrder: null,
    });
    return buildUnifiedSidebarRows({
      view: 'projects',
      pinnedLabel: 'Pinned',
      searchQuery: '',
      pinned,
      activeTasks: [],
      projects,
      localSessionsByProjectId: new Map([['proj-a', sessionsA]]),
      collapsedProjects: new Set(),
      localVisibleLimits: {},
      alwaysVisibleLocalIds: null,
      ...overrides,
    });
  };

  it('renders pinned rows and hides collapsed project sessions', () => {
    expect(build({ collapsedProjects: new Set(['proj-a']) }).map(r => r.kind)).toEqual(['section-header', 'session-row', 'project-header']);
    const rows = build();
    expect(rows.map(r => r.kind)).toEqual([
      'section-header',
      'session-row', // pinned local
      'project-header',
      'session-row',
      'session-row',
      'session-row',
    ]);
  });

  it('emits task cards (pinned first) and empty states per view', () => {
    const pinned = projectUnifiedPinned({ localPinned: [sessionsA[0]!], sessionOrder: null });
    const active = projectUnifiedActiveTasks({
      localActive: [sessionsA[1]!],
      pendingRequestSessionIds: new Set(),
      sessionOrder: null,
    });
    const rows = build({ view: 'tasks', pinned, activeTasks: active });
    expect(rows.map(r => r.key)).toEqual([
      'pin:a1',
      'task:a2',
    ]);
    expect(build({ view: 'tasks', pinned: [], activeTasks: [] })).toEqual([{ kind: 'empty-state', key: 'empty-tasks', view: 'tasks' }]);
    expect(build({ projects: [] }).at(-1)).toEqual({ kind: 'empty-state', key: 'empty-projects', view: 'projects' });
  });

  it('structural sharing keeps identical row references across equal rebuilds and swaps only changed rows', () => {
    const first = build();
    const s1 = stabilizeUnifiedSidebarRows([], new Map(), first);
    const s2 = stabilizeUnifiedSidebarRows(s1.rows, s1.byKey, build());
    expect(s2.unchanged).toBe(true);
    expect(s2.rows).toBe(s1.rows);

    const renamed = [sessionsA[0]!, { ...sessionsA[1]!, title: 'renamed' }, sessionsA[2]!];
    const s3 = stabilizeUnifiedSidebarRows(
      s2.rows,
      s2.byKey,
      build({ localSessionsByProjectId: new Map([['proj-a', renamed]]) }),
    );
    expect(s3.unchanged).toBe(false);
    const prevByKey = s2.byKey;
    for (const row of s3.rows) {
      if (row.key === 'ses:a2') expect(row).not.toBe(prevByKey.get(row.key));
      else expect(row).toBe(prevByKey.get(row.key));
    }
  });

  it('estimates row heights for each kind', () => {
    const rows = build();
    const heights = new Set(rows.map(r => estimateUnifiedRowHeight(r)));
    expect(heights.has(22)).toBe(true);
    expect(heights.has(32)).toBe(true);
    expect(estimateUnifiedRowHeight({ kind: 'empty-state', key: 'empty-tasks', view: 'tasks' })).toBe(96);
    const pinnedRows = rows.filter(r => r.kind === 'session-row' && r.dragScope === PINNED_SESSION_ORDER_SCOPE);
    expect(pinnedRows.map(row => estimateUnifiedRowHeight(row))).toEqual([49]);
    const local = rows.find(r => r.kind === 'session-row' && r.dragScope !== PINNED_SESSION_ORDER_SCOPE && r.item.origin.kind === 'local')!;
    expect(estimateUnifiedRowHeight(local)).toBe(35);
    expect(estimateUnifiedRowHeight(local, () => true)).toBe(49);
  });

  it('shows local show-more footer when server hasMore is true even after all loaded rows are visible', () => {
    const rows = build({
      localVisibleLimits: { 'proj-a': 20 },
      localHasMoreByProjectId: new Map([['proj-a', true]]),
    });
    expect(rows.some(r => r.kind === 'project-footer' && r.key === 'more:proj-a' && r.mode === 'show-more')).toBe(true);
    const exhausted = build({
      localVisibleLimits: { 'proj-a': 20 },
      localHasMoreByProjectId: new Map([['proj-a', false]]),
    });
    expect(exhausted.some(r => r.kind === 'project-footer' && r.key === 'more:proj-a')).toBe(false);
  });

  it('emits show-fewer alongside or instead of show-more for expanded local projects', () => {
    const manyLocal = Array.from({ length: 12 }, (_, i) => makeLocalSession(`l${i}`, `Local ${i}`, 2000 - i));
    const projects = projectUnifiedProjects({
      localGroups: [{ project: projectA, sessions: manyLocal, allSessions: manyLocal }],
    });
    const baseInput = {
      view: 'projects' as const,
      pinnedLabel: 'Pinned',
      searchQuery: '',
      pinned: [],
      activeTasks: [],
      projects,
      localSessionsByProjectId: new Map([['proj-a', manyLocal]]),
      collapsedProjects: new Set<string>(),
      alwaysVisibleLocalIds: null,
    };
    const footers = (rows: UnifiedSidebarRow[], projectId: string) =>
      rows.filter(row => row.kind === 'project-footer' && row.projectId === projectId);

    // Default limit (5): only show-more, never show-fewer.
    const initial = buildUnifiedSidebarRows({
      ...baseInput,
      localVisibleLimits: {},
    });
    for (const id of ['proj-a']) {
      expect(footers(initial, id)).toMatchObject([{ mode: 'show-more', remaining: 7 }]);
    }

    // Partially expanded (limit 8 < 12): both show-more and show-fewer.
    const partial = buildUnifiedSidebarRows({
      ...baseInput,
      localVisibleLimits: { 'proj-a': 8 },
    });
    for (const id of ['proj-a']) {
      expect(footers(partial, id)).toMatchObject([{ mode: 'show-fewer' }, { mode: 'show-more', remaining: 4 }]);
    }

    // Fully expanded (limit 15 >= 12, no hasMore): only show-fewer.
    const full = buildUnifiedSidebarRows({
      ...baseInput,
      localVisibleLimits: { 'proj-a': 15 },
    });
    const localFooters = footers(full, 'proj-a');
    expect(localFooters).toMatchObject([{ key: 'fewer:proj-a', mode: 'show-fewer' }]);
    const localFullFooter = localFooters[0]!;
    expect(estimateUnifiedRowHeight(localFullFooter)).toBe(28);

    // Structural sharing swaps the More row reference when its remaining count changes.
    const s1 = stabilizeUnifiedSidebarRows([], new Map(), initial);
    const s2 = stabilizeUnifiedSidebarRows(s1.rows, s1.byKey, partial);
    expect(s2.unchanged).toBe(false);
    expect(s2.byKey.get('more:proj-a')).not.toBe(s1.byKey.get('more:proj-a'));

    // Search query hides both show-more and show-fewer.
    const searched = buildUnifiedSidebarRows({
      ...baseInput,
      searchQuery: 'Local',
      localVisibleLimits: { 'proj-a': 15 },
    });
    expect(searched.some(r => r.kind === 'project-footer')).toBe(false);
  });

  it('selects local directories to paginate in K-way merge boundary order and skips unnecessary fetches', () => {
    const loaded = [
      makeLocalSession('s1', 'New', 1000),
      makeLocalSession('s2', 'Mid', 800),
      makeLocalSession('s3', 'Old', 400),
    ];
    // Enough loaded sessions and every hasMore directory is already below the 2nd item boundary (800): no fetch needed.
    expect(
      selectLocalDirectoriesToPaginate({
        candidates: [
          { directory: '/wt-a', hasMore: true, loading: false, oldestLoadedAt: 500 },
          { directory: '/wt-b', hasMore: true, loading: false, oldestLoadedAt: 300 },
        ],
        loadedSessions: loaded,
        nextVisibleLimit: 2,
      }),
    ).toEqual([]);

    // Directory /wt-hot still has unpaged sessions newer than the 3rd visible item (400): pick freshest tail first, capped at 2.
    expect(
      selectLocalDirectoriesToPaginate({
        candidates: [
          { directory: '/wt-old', hasMore: true, loading: false, oldestLoadedAt: 450 },
          { directory: '/wt-hot', hasMore: true, loading: false, oldestLoadedAt: 900 },
          { directory: '/wt-mid', hasMore: true, loading: false, oldestLoadedAt: 700 },
          { directory: '/wt-busy', hasMore: true, loading: true, oldestLoadedAt: 950 },
          { directory: '/wt-done', hasMore: false, loading: false, oldestLoadedAt: 990 },
        ],
        loadedSessions: loaded,
        nextVisibleLimit: 3,
        maxDirectories: 2,
      }),
    ).toEqual(['/wt-hot', '/wt-mid']);
  });

  it('formats branchless worktree directory subtitles cleanly', () => {
    expect(
      formatWorktreeDirectorySubtitle('/Users/dev/.local/share/gcode/worktree/f0a194/kf-reports'),
    ).toBe('kf-reports');
    expect(
      formatWorktreeDirectorySubtitle(
        '/Users/dev/.local/share/gcode/worktree/f0a194/kf-reports',
        '/Users/dev/.local/share/gcode/worktree/f0a194/kf-reports/packages/web',
      ),
    ).toBe('kf-reports/packages/web');
    expect(
      formatWorktreeDirectorySubtitle('C:\\worktrees\\exp-1', 'C:\\worktrees\\exp-1\\apps\\api'),
    ).toBe('exp-1/apps/api');
    expect(formatWorktreeDirectorySubtitle('/worktrees/wt', '/worktrees/wt', 'custom-name')).toBe('custom-name');
  });

  describe('drag scopes', () => {
    const tasksView = () => {
      const pinned = projectUnifiedPinned({
        localPinned: [sessionsA[0]!],
        sessionOrder: null,
      });
      const active = projectUnifiedActiveTasks({
        localActive: [sessionsA[1]!, sessionsA[2]!],
        pendingRequestSessionIds: new Set(),
        sessionOrder: null,
      });
      return { rows: build({ view: 'tasks', pinned, activeTasks: active }), pinned, active };
    };

    it('parses the four scopes', () => {
      expect(parseUnifiedDragScope('__projects__')).toEqual({ kind: 'projects' });
      expect(parseUnifiedDragScope(PINNED_SESSION_ORDER_SCOPE)).toEqual({ kind: 'pinned' });
      expect(parseUnifiedDragScope(TASK_SESSION_ORDER_SCOPE)).toEqual({ kind: 'tasks' });
      expect(parseUnifiedDragScope('project:proj-a')).toEqual({ kind: 'project', projectId: 'proj-a' });
      expect(parseUnifiedDragScope('unknown')).toBeNull();
    });

    it('keeps project and pinned drag scopes independent', () => {
      const projectB = makeLocalProject('proj-b', 'B', '/b');
      const projects = projectUnifiedProjects({
        localGroups: [projectA, projectB].map(project => ({ project, sessions: [], allSessions: [] })),
      });
      const pinned = projectUnifiedPinned({ localPinned: sessionsA.slice(0, 2), sessionOrder: null });
      const rows = build({ projects, pinned });
      for (const [scope, expected] of [
        ['__projects__', ['proj-a', 'proj-b']],
        [PINNED_SESSION_ORDER_SCOPE, ['a1', 'a2']],
      ] as const) {
        const keys = unifiedRowsForDragScope(rows, scope).map(r => r.key);
        expect(resolveUnifiedDragCommit(rows, scope, keys[0]!, keys[1]!, keys)?.visibleIds).toEqual(expected);
      }
    });

    it('project:<id> resolves bare local session ids', () => {
      const rows = build();
      const keys = unifiedRowsForDragScope(rows, 'project:proj-a').map(r => r.key);
      expect(keys).toEqual(['ses:a1', 'ses:a2', 'ses:a3']);
      expect(resolveUnifiedDragCommit(rows, 'project:proj-a', 'ses:a1', 'ses:a3', keys)).toEqual({
        activeId: 'a1',
        overId: 'a3',
        visibleIds: ['a1', 'a2', 'a3'],
      });
    });

    it('__tasks__ preserves task orderIds and exposes orderable items', () => {
      const { rows, active } = tasksView();
      const keys = unifiedRowsForDragScope(rows, TASK_SESSION_ORDER_SCOPE).map(r => r.key);
      const resolved = resolveUnifiedDragCommit(rows, TASK_SESSION_ORDER_SCOPE, keys[0]!, keys[1]!, keys);
      expect(resolved?.visibleIds).toEqual(['a2', 'a3']);
      expect(unifiedOrderableItems(active)).toEqual([
        { id: 'a2', updated: 200 },
        { id: 'a3', updated: 100 },
      ]);
    });

    it('returns null for unknown keys or scopes and never maps a non-participating row', () => {
      const rows = build();
      expect(resolveUnifiedDragCommit(rows, 'project:proj-a', 'nope', 'ses:a1', ['ses:a1'])).toBeNull();
      expect(resolveUnifiedDragCommit(rows, 'bogus', 'ses:a1', 'ses:a2', [])).toBeNull();
      const header = rows.find(r => r.kind === 'project-header') as UnifiedSidebarRow;
      expect(unifiedDragRowIdentity(header, 'project:proj-a')).toBeNull();
      const local = toLocalSessionRecord(sessionsA[0]!);
      expect(unifiedOrderableItems([local])).toEqual([{ id: 'a1', updated: 300 }]);
    });
  });
});
