import { formatDuration } from './shared/lib/formatDuration';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';
import ts from 'typescript';
import { beforeEach, describe, expect, it, vi } from 'vitest';

const env = vi.hoisted(() => {
  const state = {
    scheme: 'dark' as 'dark' | 'light',
    os: 'macos' as 'macos' | 'windows' | 'linux' | 'ios' | 'android',
  };
  return {
    state,
    nsh: {
      computed: <T>(fn: () => T) => fn,
      colorScheme: () => state.scheme,
      setColorScheme: (next: 'dark' | 'light' | 'system') => {
        if (next === 'dark' || next === 'light') state.scheme = next;
      },
      token: () => '',
      platform: {
        get os() {
          return state.os;
        },
        desktop: true,
      },
    },
  };
});

vi.mock('nsh', () => env.nsh);
vi.mock('./glass-surface', () => ({ hasMacGlass: () => false }));
vi.mock('./appearance', () => ({
  nativeAgentPaletteTokens: () => ({}),
  nativeAppearance: { current: () => null },
  resolveBuiltInNativeTheme: () => undefined,
}));

import { createSessionOwnershipIndex } from './shared/components/session/sidebar/sessionOwnership';
import { orderProjectsById, sortProjectEntries } from './shared/lib/projectOrder';
import {
  readSessionWorktreeMetadata,
  type SessionCheckout,
} from './shared/lib/worktrees/sessionWorktreeMetadata';
import { formatWorktreeDirectorySubtitle, type DesktopSidebarSessionSubtitle } from './desktop-sidebar-model';
import { desktopGlassTaskCardHoverBg, desktopGlassTaskCardStyle } from './desktop-theme';
import { projectOrderFrom, record, text, type Project, type ProjectSortOrder, type Session } from './model';

const root = path.dirname(fileURLToPath(import.meta.url));

function loadSidebarFunction<T extends (...args: never[]) => unknown>(
  name: string,
  context: Record<string, unknown> = {},
): T {
  const filename = path.join(root, 'desktop-sidebar.tsx');
  const source = ts.createSourceFile(
    filename,
    readFileSync(filename, 'utf8'),
    ts.ScriptTarget.Latest,
    true,
    ts.ScriptKind.TSX,
  );
  let declaration = '';
  const visit = (node: ts.Node) => {
    if (ts.isFunctionDeclaration(node) && node.name?.text === name) {
      declaration = node.getText(source);
    }
    ts.forEachChild(node, visit);
  };
  visit(source);
  if (!declaration) throw new Error(`Missing declaration ${name} in desktop-sidebar.tsx`);

  const compiled = ts.transpileModule(declaration, {
    fileName: filename,
    compilerOptions: {
      module: ts.ModuleKind.CommonJS,
      target: ts.ScriptTarget.ES2023,
    },
  }).outputText;

  const exportsObj: Record<string, unknown> = {};
  const sandbox: Record<string, unknown> = { exports: exportsObj, ...context };
  vm.runInNewContext(compiled, sandbox);
  return (exportsObj[name] ?? sandbox[name]) as T;
}

describe('desktop sidebar running duration', () => {
  const format = (ms: number) => formatDuration(ms, undefined, 'sidebar');
  const delay = loadSidebarFunction<(elapsedMs: number) => number>('desktopRunElapsedRefreshMs');

  it.each([
    [9_911, '9s', 89, '10s'],
    [59_999, '59s', 1, '1m'],
    [60_000, '1m', 60_000, '2m'],
    [91_500, '1m', 28_500, '2m'],
    [3_599_600, '59m', 400, '1h'],
    [3_600_000, '1h', 60_000, '1h1m'],
  ] as const)('refreshes at the next visible change from %i ms', (elapsed, before, wait, after) => {
    expect(format(elapsed)).toBe(before);
    expect(delay(elapsed)).toBe(wait);
    expect(format(elapsed + wait)).toBe(after);
  });
});

const formatDesktopTaskBranchLabel = loadSidebarFunction<
  (branch: string, projectLabel?: string) => string
>('formatDesktopTaskBranchLabel');

beforeEach(() => {
  env.state.scheme = 'dark';
  env.state.os = 'macos';
});

describe('formatDesktopTaskBranchLabel', () => {
  it('returns only the trimmed branch name without appending a folder suffix', () => {
    expect(formatDesktopTaskBranchLabel('feat/nsh-desktop', 'gcode')).toBe('feat/nsh-desktop');
    expect(formatDesktopTaskBranchLabel('  main  ', 'gcode')).toBe('main');
    expect(formatDesktopTaskBranchLabel('feat/nsh-desktop')).toBe('feat/nsh-desktop');
    expect(formatDesktopTaskBranchLabel('feat/nsh-desktop', 's_rpmi64k3_01m97y')).not.toContain('·');
  });

  it('returns empty string for blank input, detached HEAD, or branch matching projectLabel', () => {
    expect(formatDesktopTaskBranchLabel('', 'gcode')).toBe('');
    expect(formatDesktopTaskBranchLabel('   ', 'gcode')).toBe('');
    expect(formatDesktopTaskBranchLabel('HEAD', 'gcode')).toBe('');
    expect(formatDesktopTaskBranchLabel('  HEAD  ', 'gcode')).toBe('');
    expect(formatDesktopTaskBranchLabel('gcode', 'gcode')).toBe('');
    expect(formatDesktopTaskBranchLabel(' gcode ', '  gcode  ')).toBe('');
  });
});

describe('desktopGlassTaskCardStyle & desktopGlassTaskCardHoverBg', () => {
  it('uses 8px default radius, borderless flat neutral fill, and no gradient or shadow in dark mode', () => {
    env.state.scheme = 'dark';
    const idle = desktopGlassTaskCardStyle(false);
    expect(idle.borderRadius).toBe(8);
    expect(idle.borderWidth).toBe(0);
    expect(idle.backgroundColor).toBe('transparent');
    expect(idle.backgroundImage).toBeUndefined();
    expect(idle.boxShadow).toBeUndefined();

    const active = desktopGlassTaskCardStyle(true);
    expect(active.borderRadius).toBe(8);
    expect(active.borderWidth).toBe(0);
    expect(active.backgroundColor).toBe('rgba(241, 241, 241, 0.06)');
    expect(active.backgroundImage).toBeUndefined();
    expect(active.boxShadow).toBeUndefined();

    expect(desktopGlassTaskCardHoverBg(false)).toBe('rgba(241, 241, 241, 0.04)');
    expect(desktopGlassTaskCardHoverBg(true)).toBe('rgba(241, 241, 241, 0.08)');
  });

  it('uses flat neutral fill without gradient or shadow in light mode', () => {
    env.state.os = 'macos';
    env.state.scheme = 'light';
    const idle = desktopGlassTaskCardStyle(false);
    expect(idle.borderRadius).toBe(8);
    expect(idle.borderWidth).toBe(0);
    expect(idle.backgroundColor).toBe('transparent');
    expect(idle.backgroundImage).toBeUndefined();
    expect(idle.boxShadow).toBeUndefined();

    const active = desktopGlassTaskCardStyle(true);
    expect(active.borderRadius).toBe(8);
    expect(active.borderWidth).toBe(0);
    expect(active.backgroundColor).toBe('rgba(33, 33, 33, 0.06)');
    expect(active.backgroundImage).toBeUndefined();
    expect(active.boxShadow).toBeUndefined();

    expect(desktopGlassTaskCardHoverBg(false)).toBe('rgba(33, 33, 33, 0.04)');
    expect(desktopGlassTaskCardHoverBg(true)).toBe('rgba(33, 33, 33, 0.075)');
  });

  it('respects custom radius overrides and omits borderCurve on Android', () => {
    env.state.os = 'android';
    const active = desktopGlassTaskCardStyle(true, 9);
    expect(active.borderRadius).toBe(9);
    expect(active.borderCurve).toBeUndefined();
    expect(active.backgroundColor).toBe('rgba(241, 241, 241, 0.06)');
  });
});

describe('worktree session ownership resolution', () => {
  it('maps a worktree slug directory back to its registered project via canonical runtime project roots', () => {
    const worktreeSession = {
      id: 'ses_wt_1',
      directory: '/worktrees/s_rpmi64k3_01m97y6nkm6j4k0wn0fcwm694e',
      projectID: 'oc_proj_gcode',
    };
    const projects = [{ id: 'proj_gcode', normalizedPath: '/repos/gcode' }];

    const base = createSessionOwnershipIndex([worktreeSession], projects, new Map(), false);
    expect(base.bySessionId.get('ses_wt_1')).toBeUndefined();
    expect(base.unresolvedRuntimeProjectIds).toEqual(['oc_proj_gcode']);

    const resolved = createSessionOwnershipIndex(
      [worktreeSession],
      projects,
      new Map(),
      false,
      [],
      new Map([['oc_proj_gcode', '/repos/gcode']]),
    );
    expect(resolved.bySessionId.get('ses_wt_1')?.projectId).toBe('proj_gcode');
  });
});

describe('project ordering and worktree footer labels', () => {
  const normalizePath = (value: string) => value.replace(/\\/g, '/').replace(/\/+$/, '') || '/';
  const readSessionBranch = loadSidebarFunction<(session: Session) => string>('readSessionBranch', {
    readSessionWorktreeMetadata,
    normalizePath,
    record,
    text,
  });
  const orderDesktopProjects = loadSidebarFunction<
    (projects: readonly Project[], layoutOrder?: readonly string[], sortOrder?: ProjectSortOrder) => Project[]
  >('orderDesktopProjects', {
    orderProjectsById,
    sortProjectEntries,
  });
  const resolveDesktopProjectSessionSubtitle = loadSidebarFunction<
    (input: {
      session: Session;
      projectPath?: string | null;
      projectPaths?: readonly string[] | null;
      projectLabel?: string | null;
      ownerKind?: 'project' | 'worktree';
      indexedCheckout?: SessionCheckout;
      liveBranch?: string | null;
    }) => DesktopSidebarSessionSubtitle | null
  >('resolveDesktopProjectSessionSubtitle', {
    formatDesktopTaskBranchLabel,
    formatWorktreeDirectorySubtitle,
    readSessionWorktreeMetadata,
    normalizePath,
    readSessionBranch,
  });
  const resolveDesktopTaskSessionSubtitle = loadSidebarFunction<
    (input: {
      session: Session;
      projectPath?: string | null;
      projectPaths?: readonly string[] | null;
      projectLabel?: string | null;
      ownerKind?: 'project' | 'worktree';
      indexedCheckout?: SessionCheckout;
      liveBranch?: string | null;
    }) => DesktopSidebarSessionSubtitle | null
  >('resolveDesktopTaskSessionSubtitle', {
    formatDesktopTaskBranchLabel,
    formatWorktreeDirectorySubtitle,
    resolveDesktopProjectSessionSubtitle,
    readSessionBranch,
  });
  const resolveDesktopProjectSessionWorktreeLabel = loadSidebarFunction<
    (input: {
      session: Session;
      projectPath?: string | null;
      projectPaths?: readonly string[] | null;
      projectLabel?: string | null;
      ownerKind?: 'project' | 'worktree';
      indexedCheckout?: SessionCheckout;
      liveBranch?: string | null;
    }) => string
  >('resolveDesktopProjectSessionWorktreeLabel', {
    resolveDesktopProjectSessionSubtitle,
  });

  it('extracts hubProjectLayout.order and projectSortOrder from settings payload', () => {
    expect(
      projectOrderFrom({
        hubProjectLayout: { hubId: 'hub-1', order: ['p2', 'p1', 'p2'], collapsed: {} },
        projectSortOrder: 'a-z',
      }),
    ).toEqual({
      layoutOrder: ['p2', 'p1'],
      sortOrder: 'a-z',
    });
    expect(projectOrderFrom({ projectSortOrder: 'invalid' })).toEqual({
      layoutOrder: undefined,
      sortOrder: undefined,
    });
  });

  it('applies hubProjectLayout.order and projectSortOrder matching Electron', () => {
    const projects: Project[] = [
      { id: 'p_gcode', name: 'gcode', path: '/repos/gcode', label: 'gcode' },
      { id: 'p_nsh', name: 'gcode-nsh', path: '/repos/gcode-nsh', label: 'gcode-nsh' },
      { id: 'p_wxa', name: 'wxaaiagentnodelogicsvr', path: '/repos/wxaaiagentnodelogicsvr' },
    ];
    expect(
      orderDesktopProjects(projects, ['p_wxa', 'p_gcode', 'p_nsh'], 'manual').map(p => p.id),
    ).toEqual(['p_wxa', 'p_gcode', 'p_nsh']);
    expect(
      orderDesktopProjects(projects, ['p_wxa', 'p_gcode', 'p_nsh'], 'a-z').map(p => p.id),
    ).toEqual(['p_gcode', 'p_nsh', 'p_wxa']);
    expect(
      orderDesktopProjects(projects, ['p_wxa', 'p_gcode', 'p_nsh'], 'z-a').map(p => p.id),
    ).toEqual(['p_wxa', 'p_nsh', 'p_gcode']);
  });

  it('shows branch for branched worktrees, special worktree directory subtitle for branchless worktrees, and omits subtitle on main checkout', () => {
    const wtSession: Session = {
      id: 'ses_wt',
      title: '合并 NSH 后端',
      directory: '/worktrees/s_rpmi64k3_01m97y6nkm6j4k0wn0fcwm694e',
      updated: 1,
    };
    const detachedWtSession: Session = {
      id: 'ses_detached_wt',
      title: '微信样式案例',
      directory: '/Users/dev/.local/share/gcode/worktree/f0a194/kf-reports',
      updated: 1,
    };
    const detachedSubdirWtSession: Session = {
      id: 'ses_detached_wt_subdir',
      title: '子目录工作树',
      directory: '/Users/dev/.local/share/gcode/worktree/f0a194/kf-reports/packages/api',
      updated: 1,
    };
    const wtWithMetaSession: Session = {
      id: 'ses_wt_meta',
      title: 'Worktree 元数据会话',
      directory: '/worktrees/s_rpmi64k3_01m97y6nkm6j4k0wn0fcwm694e',
      updated: 1,
      metadata: {
        gcode: {
          worktree: {
            projectDirectory: '/repos/gcode',
            worktreeRoot: '/worktrees/s_rpmi64k3_01m97y6nkm6j4k0wn0fcwm694e',
            path: '/worktrees/s_rpmi64k3_01m97y6nkm6j4k0wn0fcwm694e',
            name: 's_rpmi64k3_01m97y6nkm6j4k0wn0fcwm694e',
            branch: 'refs/heads/feat/nsh-desktop',
          },
        },
      },
    };
    const wtWithDetachedMetaSession: Session = {
      id: 'ses_wt_meta_detached',
      title: '无分支 Worktree 元数据',
      directory: '/repos/gcode/.worktrees/kf-reports',
      updated: 1,
      metadata: {
        gcode: {
          worktree: {
            projectDirectory: '/repos/gcode',
            worktreeRoot: '/repos/gcode/.worktrees/kf-reports',
            path: '/repos/gcode/.worktrees/kf-reports',
            name: 'kf-reports',
          },
        },
      },
    };
    const mainSession: Session = {
      id: 'ses_main',
      title: '密钥泄露排查',
      directory: '/repos/gcode',
      updated: 1,
    };
    const subdirSession: Session = {
      id: 'ses_subdir',
      title: '子目录普通会话',
      directory: '/repos/gcode/packages/nsh',
      updated: 1,
    };

    expect(
      resolveDesktopProjectSessionSubtitle({
        session: wtSession,
        projectPath: '/repos/gcode',
        projectLabel: 'gcode',
        indexedCheckout: {
          path: '/worktrees/s_rpmi64k3_01m97y6nkm6j4k0wn0fcwm694e',
          linked: true,
          branch: 'feat/nsh-desktop',
        },
      }),
    ).toEqual({ kind: 'branch', label: 'feat/nsh-desktop' });

    // Detached HEAD linked worktree shows distinct worktree directory subtitle.
    expect(
      resolveDesktopProjectSessionSubtitle({
        session: detachedWtSession,
        projectPath: '/repos/wxaaiagentnodelogicsvr',
        projectLabel: 'wxaaiagentnodelogicsvr',
        indexedCheckout: {
          path: '/Users/dev/.local/share/gcode/worktree/f0a194/kf-reports',
          linked: true,
          branch: null,
        },
      }),
    ).toEqual({ kind: 'worktree', label: 'kf-reports' });

    expect(
      resolveDesktopProjectSessionSubtitle({
        session: detachedSubdirWtSession,
        projectPath: '/repos/wxaaiagentnodelogicsvr',
        projectLabel: 'wxaaiagentnodelogicsvr',
        indexedCheckout: {
          path: '/Users/dev/.local/share/gcode/worktree/f0a194/kf-reports',
          linked: true,
          branch: null,
        },
      }),
    ).toEqual({ kind: 'worktree', label: 'kf-reports/packages/api' });

    expect(
      resolveDesktopProjectSessionWorktreeLabel({
        session: wtSession,
        projectPath: '/repos/gcode',
        projectLabel: 'gcode',
        indexedCheckout: {
          path: '/worktrees/s_rpmi64k3_01m97y6nkm6j4k0wn0fcwm694e',
          linked: true,
          branch: null,
        },
      }),
    ).toBe('s_rpmi64k3_01m97y6nkm6j4k0wn0fcwm694e');

    // Main repository checkout stays single-line even when detached.
    expect(
      resolveDesktopProjectSessionSubtitle({
        session: mainSession,
        projectPath: '/repos/gcode',
        projectLabel: 'gcode',
        indexedCheckout: {
          path: '/repos/gcode',
          linked: false,
          branch: 'main',
        },
      }),
    ).toBeNull();
    expect(
      resolveDesktopProjectSessionSubtitle({
        session: mainSession,
        projectPath: '/repos/gcode',
        projectLabel: 'gcode',
        indexedCheckout: {
          path: '/repos/gcode',
          linked: false,
          branch: null,
        },
      }),
    ).toBeNull();

    // Multi-path workspace member roots and plain subdirectories are not treated as branchless worktrees.
    expect(
      resolveDesktopProjectSessionSubtitle({
        session: { id: 'ses_member', title: 'Member', directory: '/repos/member-b', updated: 1 },
        projectPath: '/repos/gcode',
        projectPaths: ['/repos/gcode', '/repos/member-b'],
        projectLabel: 'combo',
      }),
    ).toBeNull();
    expect(
      resolveDesktopProjectSessionSubtitle({
        session: subdirSession,
        projectPath: '/repos/gcode',
        projectLabel: 'gcode',
        ownerKind: 'project',
      }),
    ).toBeNull();

    // External worktree directory before indexedCheckout arrives still renders worktree subtitle.
    expect(
      resolveDesktopProjectSessionSubtitle({
        session: wtSession,
        projectPath: '/repos/gcode',
        projectLabel: 'gcode',
        liveBranch: 'feat/nsh-desktop',
      }),
    ).toEqual({ kind: 'branch', label: 'feat/nsh-desktop' });
    expect(
      resolveDesktopProjectSessionSubtitle({
        session: wtSession,
        projectPath: '/repos/gcode',
        projectLabel: 'gcode',
      }),
    ).toEqual({ kind: 'worktree', label: 's_rpmi64k3_01m97y6nkm6j4k0wn0fcwm694e' });

    // Worktree metadata with and without branch.
    expect(
      resolveDesktopProjectSessionSubtitle({
        session: wtWithMetaSession,
        projectPath: '/repos/gcode',
        projectLabel: 'gcode',
      }),
    ).toEqual({ kind: 'branch', label: 'feat/nsh-desktop' });
    expect(
      resolveDesktopProjectSessionSubtitle({
        session: wtWithMetaSession,
        projectPath: '/repos/gcode',
        projectLabel: 'gcode',
        liveBranch: 'feat/live-override',
      }),
    ).toEqual({ kind: 'branch', label: 'feat/live-override' });
    expect(
      resolveDesktopProjectSessionSubtitle({
        session: wtWithDetachedMetaSession,
        projectPath: '/repos/gcode',
        projectLabel: 'gcode',
      }),
    ).toEqual({ kind: 'worktree', label: 'kf-reports' });

    // If branch matches projectLabel on a linked worktree, still fall back to worktree directory so it remains recognizable.
    expect(
      resolveDesktopProjectSessionSubtitle({
        session: wtSession,
        projectPath: '/repos/gcode',
        projectLabel: 'gcode',
        liveBranch: 'gcode',
      }),
    ).toEqual({ kind: 'worktree', label: 's_rpmi64k3_01m97y6nkm6j4k0wn0fcwm694e' });

    // Tasks sidebar: branchless linked worktree shows worktree subtitle; detached main repo returns null (falls back to shortPath).
    expect(
      resolveDesktopTaskSessionSubtitle({
        session: detachedWtSession,
        projectPath: '/repos/wxaaiagentnodelogicsvr',
        projectLabel: 'wxaaiagentnodelogicsvr',
        indexedCheckout: {
          path: '/Users/dev/.local/share/gcode/worktree/f0a194/kf-reports',
          linked: true,
          branch: null,
        },
      }),
    ).toEqual({ kind: 'worktree', label: 'kf-reports' });
    expect(
      resolveDesktopTaskSessionSubtitle({
        session: mainSession,
        projectPath: '/repos/gcode',
        projectLabel: 'gcode',
        indexedCheckout: {
          path: '/repos/gcode',
          linked: false,
          branch: null,
        },
      }),
    ).toBeNull();
    expect(
      resolveDesktopTaskSessionSubtitle({
        session: mainSession,
        projectPath: '/repos/gcode',
        projectLabel: 'gcode',
        indexedCheckout: {
          path: '/repos/gcode',
          linked: false,
          branch: 'main',
        },
      }),
    ).toEqual({ kind: 'branch', label: 'main' });
  });
});
