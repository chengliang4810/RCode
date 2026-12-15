import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';
import ts from 'typescript';
import { describe, expect, test, vi } from 'vitest';
import { inChangeGroup } from './chat-changes-model';

type Element = { type: unknown; props: Record<string, unknown>; children: unknown[] };

const settle = () => new Promise(resolve => setTimeout(resolve, 0));

function renderWorkStatus(options: {
  sessionId?: string;
  gitResponse: Record<string, unknown> | Error;
  busy?: boolean;
  active?: boolean;

  overlayOpen?: boolean;
  commands?: {background: boolean; status: string; id: string; command: string; output: string; stopping: boolean; seconds: number}[];
  subagents?: readonly { key: string; sessionID?: string; label: string; seed: string; phase: 'working' | 'done' }[];
  sharedQueryCache?: Map<string, unknown>;
  deferRequests?: boolean;
}) {
  const cleanups: Array<() => void> = [];
  const allSubs: Array<Set<() => void>> = [];
  let activeEffect: (() => void) | null = null;
  const signal = <T>(initial: T) => {
    let value = initial;
    const subs = new Set<() => void>();
    allSubs.push(subs);
    return Object.assign(
      () => {
        if (activeEffect) subs.add(activeEffect);
        return value;
      },
      {
        set: (next: T) => {
          if (Object.is(value, next)) return;
          value = next;
          for (const run of [...subs]) run();
        },
      },
    );
  };
  const h = (type: unknown, props: Element['props'] | null, ...children: unknown[]): Element => ({
    type,
    props: props ?? {},
    children,
  });

  const openWorkingDiff = vi.fn();
  const requests: string[] = [];
  const gitStatusRevision = signal(0);
  const busy = signal(options.busy ?? false);
  const active = signal(options.active ?? true);
  const workStatusOverlayOpen = signal(options.overlayOpen ?? true);
  const messages = signal<readonly unknown[]>([]);
  const subagents = signal<readonly { key: string; sessionID?: string; label: string; seed: string; phase: 'working' | 'done' }[]>(options.subagents ?? []);
  let queryData: unknown = null;

  let sharedStore: [Record<string, ReturnType<typeof signal>>, (keyOrPatch: string | Record<string, unknown>, value?: unknown) => void] | null = null;
  const createStore = <T extends Record<string, unknown>>(initial: T) => {
    if (sharedStore) return sharedStore;
    const entries = Object.fromEntries(
      Object.keys(initial).map(key => [key, signal(initial[key])]),
    ) as Record<string, ReturnType<typeof signal>>;
    const set = (keyOrPatch: string | Partial<T>, value?: unknown) => {
      if (typeof keyOrPatch === 'string') {
        const current = entries[keyOrPatch]?.();
        entries[keyOrPatch]?.set(typeof value === 'function' ? (value as (prev: unknown) => unknown)(current) : value);
      } else {
        for (const [k, v] of Object.entries(keyOrPatch)) entries[k]?.set(v);
      }
    };
    sharedStore = [entries, set];
    return sharedStore;
  };

  const request = async (requestPath: string) => {
    requests.push(requestPath);
    if (requestPath.endsWith('/commands/status')) return { commands: options.commands ?? [] };
    if (requestPath.endsWith('/commands')) return { commands: options.commands ?? [] };
    if (requestPath.endsWith('/commands/stop')) return { stopping: true };
    if (requestPath.startsWith('/api/git/status?')) {
      if (options.gitResponse instanceof Error) throw options.gitResponse;
      return options.gitResponse;
    }
    if (requestPath.startsWith('/api/git/worktrees?')) return [];
    if (requestPath.startsWith('/api/session?')) return [];
    return {};
  };

  const queryRefetches: string[] = [];
  const queryCache = options.sharedQueryCache ?? new Map<string, unknown>();
  const querySignals = new Map<string, ReturnType<typeof signal<unknown>>>();
  const mountedQueries = new Set<string>();
  const createQuery = <T>(config: {
    key: () => readonly unknown[] | null;
    initialData?: T;
    queryFn: (ctx: { current: () => boolean; request: typeof request; previous: T | undefined }) => Promise<T>;
  }) => {
    const rawKey = config.key();
    const slotKey = rawKey ? JSON.stringify(rawKey) : `null:${querySignals.size}`;
    let data = querySignals.get(slotKey) as ReturnType<typeof signal<T | undefined>> | undefined;
    if (!data) {
      const initial = rawKey && queryCache.has(slotKey) ? (queryCache.get(slotKey) as T) : config.initialData;
      data = signal<T | undefined>(initial);
      querySignals.set(slotKey, data as ReturnType<typeof signal<unknown>>);
    }
    const run = async () => {
      if (options.deferRequests) return;
      const next = await config.queryFn({ request, previous: data!(), current: () => true });
      queryData = next;
      if (rawKey) queryCache.set(slotKey, next);
      data!.set(next);
    };
    if (rawKey && !mountedQueries.has(slotKey)) {
      mountedQueries.add(slotKey);
      void run();
    }
    return {
      data,
      error: () => '',
      isFetching: () => false,
      refetch: async () => {
        queryRefetches.push(slotKey);
        await run();
      },
    };
  };

  const palette = {
    dark: true,
    background: '#151515',
    elevated: '#242424',
    foreground: '#f0f0f0',
    mutedForeground: '#888888',
    hover: '#222222',
    success: '#74b6a5',
    successForeground: '#000000',
    error: '#c66767',
    warning: '#d9a05b',
  };

  const avatarFile = path.join(path.dirname(fileURLToPath(import.meta.url)), 'agent-avatar.tsx');
  const avatarJs = ts.transpileModule(readFileSync(avatarFile, 'utf8'), {
    compilerOptions: { target: ts.ScriptTarget.ES2023, module: ts.ModuleKind.CommonJS, jsx: ts.JsxEmit.React, jsxFactory: 'h', jsxFragmentFactory: 'Fragment' },
  }).outputText;
  const avatarExports: { NativeAgentAvatarStack?: (props: Record<string, unknown>) => Element } = {};
  vm.runInNewContext(avatarJs, {
    exports: avatarExports,
    require: (name: string) => {
      if (name === 'nsh') return { computed: (read: () => unknown) => read, Image: 'Image', View: 'View' };
      if (name === './appearance') return { nativeAgentPaletteTokens: () => ({}) };
      if (name === './chat-identity-core') return { nativeAgentAvatarDataUri: (seed: string) => `data:image/svg+xml,${seed}` };
      throw new Error(`Unbound agent-avatar import: ${name}`);
    },
    h: (type: unknown, props: Element['props'] | null, ...children: unknown[]): Element => ({
      type: type === avatarExports.NativeAgentAvatar ? 'NativeAgentAvatar' : type,
      props: props ?? {},
      children,
    }),
    Fragment: 'Fragment',
    If: 'If',
    Each: 'Each',
  });

  const imports: Record<string, unknown> = {
    './desktop-window-keyboard': { desktopWindowAcceptsKeys: () => true },
    nsh: {
      cleanup: (work: () => void) => cleanups.push(work),
      Clipboard: { writeText: async () => {} },
      computed: (read: () => unknown) => read,
      effect: (fn: () => void) => {
        const run = () => {
          const prev = activeEffect;
          activeEffect = run;
          try { fn(); } finally { activeEffect = prev; }
        };
        run();
      },
      keymap: { bind: () => () => {} },
      Scroll: 'Scroll',
      Text: 'Text',
      untracked: (work: () => unknown) => {
        const prev = activeEffect;
        activeEffect = null;
        try { return work(); } finally { activeEffect = prev; }
      },
      View: 'View',
      windowSize: () => ({ width: 1440, height: 900 }),
    },
    'nsh/base': { Button: 'Button' },
    './shared/components/chat/work-status/workStatusSubagents': {
      mergeWorkStatusSubagents: () => subagents(),
    },
    './shared/lib/pathNormalization': {
      normalizeDirectoryKey: (p: string) => p.replace(/\/+$/, ''),
    },
    './chat-changes-model': { inChangeGroup },
    './chat-background-work': { messageWork: () => ({ tasks: [] }) },
    './chat-identity': {
      NativeAgentAvatar: 'NativeAgentAvatar',
      NativeAgentAvatarStack: avatarExports.NativeAgentAvatarStack,
    },
    './desktop-motion': { DESKTOP_BTN_TRANSITION: {} },
    './desktop-state': {
      useDesktopWindowActions: () => imports['./desktop-state'],
      desktopOpenWorkingDiff: openWorkingDiff,
      desktopOpenSession: () => {},
      desktopOpenSubagentTab: () => {},
      desktopState: {
        workStatusOverlayOpen,
        gitStatusRevision,
      },

    },
    './desktop-theme': {
      DESKTOP_GEOMETRY: { headerHeight: 48 },
      desktopColorWithAlpha: (c: string) => c,
      desktopGlassHoverFill: () => '#222222',
      desktopGlassPopoverStyle: () => ({}),
      desktopPalette: () => palette,
    },
    './Icon': { Icon: 'Icon' },
    './i18n': {
      t: (key: string, params?: Record<string, unknown>) =>
        params?.count !== undefined ? `${key}:${params.count}` : key,
    },
    './kit': {
      createActive: () => () => true,
      createQueryClient: () => ({ clear() {} }),
      createQuery,
      createScopeLane: (opts?: { active?: () => boolean }) => ({
        lane: () => ({ request, current: () => true }),
        active: () => opts?.active?.() ?? true,
      }),
      createStore,
      createTimeout: () => ({ schedule: () => {} }),
    },
    './model': {
      nameOf: (p: string) => p.split('/').pop() ?? p,
      record: (v: unknown) => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, unknown>) : {}),
      text: (v: unknown) => (typeof v === 'string' ? v : ''),
      unwrap: (v: unknown) => v,
    },
    './state': {
      app: { projects: () => [{ path: '/workspace/gcode', name: 'gcode' }] },
      sessionWork: () => ({ executing: new Set(), identities: new Map() }),
    },
    './text-motion': {
      NativeShimmerText: 'NativeShimmerText',
    },
  };

  const file = path.join(path.dirname(fileURLToPath(import.meta.url)), 'desktop-work-status.tsx');
  const lazyIf: ts.TransformerFactory<ts.SourceFile> = context => sourceFile => {
    const visit = (node: ts.Node): ts.Node => {
      if (ts.isJsxElement(node) && ts.isIdentifier(node.openingElement.tagName) && node.openingElement.tagName.text === 'If') {
        const props = node.openingElement.attributes.properties.map(attr => {
          if (ts.isJsxAttribute(attr) && ts.isIdentifier(attr.name) && attr.name.text === 'when' && attr.initializer && ts.isJsxExpression(attr.initializer) && attr.initializer.expression) {
            const body = ts.visitNode(attr.initializer.expression, visit) as ts.Expression;
            return context.factory.updateJsxAttribute(
              attr,
              attr.name,
              context.factory.createJsxExpression(undefined, context.factory.createArrowFunction(undefined, undefined, [], undefined, undefined, body)),
            );
          }
          return ts.visitNode(attr, visit) as ts.JsxAttributeLike;
        });
        const opening = context.factory.updateJsxOpeningElement(node.openingElement, node.openingElement.tagName, node.openingElement.typeArguments, context.factory.createJsxAttributes(props));
        const children = node.children.map(child => ts.visitNode(child, visit) as ts.JsxChild);
        return context.factory.updateJsxElement(node, opening, children, node.closingElement);
      }
      return ts.visitEachChild(node, visit, context);
    };
    return ts.visitNode(sourceFile, visit) as ts.SourceFile;
  };

  const javascript = ts.transpileModule(readFileSync(file, 'utf8'), {
    compilerOptions: { target: ts.ScriptTarget.ES2023, module: ts.ModuleKind.CommonJS, jsx: ts.JsxEmit.React, jsxFactory: 'h', jsxFragmentFactory: 'Fragment' },
    transformers: { before: [lazyIf] },
  }).outputText;

  const exports: { DesktopWorkStatusPanel?: (props: Record<string, unknown>) => Element } = {};
  const expand = (value: unknown): Element[] => {
    if (Array.isArray(value)) return value.flatMap(expand);
    if (typeof value === 'function') return expand((value as () => unknown)());
    if (!value || typeof value !== 'object' || !('type' in value)) return [];
    const element = value as Element;
    if (element.type === 'If') {
      const when = typeof element.props.when === 'function' ? (element.props.when as () => unknown)() : element.props.when;
      return when ? element.children.flatMap(expand) : expand(element.props.else);
    }
    if (element.type === 'Each') {
      const list = Array.isArray(element.props.of) ? element.props.of : [];
      const render = element.children[0] as ((item: () => unknown, index: () => number) => unknown) | undefined;
      return render ? list.flatMap((item, idx) => expand(render(() => item, () => idx))) : [];
    }
    if (typeof element.type === 'function') {
      return expand((element.type as (props: Record<string, unknown>) => unknown)({ ...element.props, children: element.children }));
    }
    return [element, ...element.children.flatMap(expand)];
  };

  vm.runInNewContext(javascript, {
    exports,
    require: (name: string) => {
      if (!(name in imports)) throw new Error(`Unbound work-status import: ${name}`);
      return imports[name];
    },
    h,
    Fragment: 'Fragment',
    If: 'If',
    Each: 'Each',
  });

  const renderTree = () => {
    for (const s of allSubs) s.clear();
    return expand(
      exports.DesktopWorkStatusPanel!({
        target: {
          kind: 'session',
          id: options.sessionId ?? 'ses_1',
          directory: '/workspace/gcode',
          title: 'Test',
        },
        messages,
        busy,
        active,
      }),
    );
  };

  return {
    requests,
    openWorkingDiff,
    renderTree,
    bumpGitRevision: () => gitStatusRevision.set(gitStatusRevision() + 1),
    setBusy: (next: boolean) => busy.set(next),
    setActive: (next: boolean) => active.set(next),
    setOverlayOpen: (next: boolean) => workStatusOverlayOpen.set(next),
    setMessages: (next: readonly unknown[]) => messages.set(next),
    setSubagents: (next: readonly { key: string; sessionID?: string; label: string; seed: string; phase: 'working' | 'done' }[]) => subagents.set(next),
    refetchCount: () => queryRefetches.length,
    refetchedKeys: () => [...queryRefetches],
    lastSnapshot: () => queryData,
    dispose: () => cleanups.splice(0).reverse().forEach(work => work()),
  };
}

describe('DesktopWorkStatusPanel git diff stats parity', () => {
  test.each([
    ['M', ' ', true], [' ', 'M', false], ['M', 'M', false], ['?', '?', false],
  ] as const)('opens the workspace diff for status %s%s', async (index, working_dir, staged) => {
    const f = renderWorkStatus({ gitResponse: { isGitRepository: true, files: [{ path: 'a.ts', index, working_dir }] } });
    try {
      f.renderTree();
      await settle();
      const changes = f.renderTree().find(node => node.props.testID === 'desktop-work-status-changes')!;
      (changes.props.onPress as () => void)();
      expect(f.openWorkingDiff).toHaveBeenCalledWith('/workspace/gcode', 'chat.workStatus.compact.changes', staged);
      expect(f.renderTree().some(node => node.props.testID === 'desktop-work-status-backdrop')).toBe(false);
    } finally { f.dispose(); }
  });

  test('keeps the last branch on failure and retries from the overlay', async () => {
    const options: Parameters<typeof renderWorkStatus>[0] = {

      overlayOpen: true,
      gitResponse: { isGitRepository: true, current: 'main', files: [] },
    };
    const f = renderWorkStatus(options);
    const retry = () => f.renderTree().find(node => node.props.testID === 'desktop-work-status-git-retry');
    try {
      f.renderTree();
      await settle();
      options.gitResponse = new Error('Git unavailable');
      f.bumpGitRevision();
      await settle();
      expect(f.renderTree().some(node => node.children.join('') === 'main')).toBe(true);
      options.gitResponse = { isGitRepository: false };
      (retry()!.props.onPress as () => void)();
      await settle();
      expect(retry()).toBeUndefined();
      expect(f.renderTree().some(node => node.children.join('') === 'main')).toBe(false);
    } finally {
      f.dispose();
    }
  });

  test('fetches full git status (not mode=light) and renders +additions and −deletions with tabular alignment', async () => {
    const f = renderWorkStatus({
      gitResponse: {
        isGitRepository: true,
        current: 'feat/nsh-desktop',
        files: [
          { path: 'a.ts', index: ' ', working_dir: 'M' },
          { path: 'b.ts', index: 'M', working_dir: ' ' },
        ],
        diffStats: {
          'a.ts': { insertions: 10000, deletions: 800 },
          'b.ts': { insertions: 117, deletions: 77 },
        },
      },
    });
    try {
      f.renderTree();
      await settle();

      const statusCalls = f.requests.filter(r => r.startsWith('/api/git/status?'));
      expect(statusCalls).toEqual(['/api/git/status?directory=%2Fworkspace%2Fgcode']);
      expect(statusCalls.some(r => r.includes('mode=light'))).toBe(false);

      const nodes = f.renderTree();
      const texts = nodes.filter(node => node.type === 'Text');
      const addNode = texts.find(node => node.children.join('') === '+10117');
      const delNode = texts.find(node => node.children.join('') === '−877');
      expect(addNode).toBeDefined();
      expect(delNode).toBeDefined();
      expect(addNode?.props.style).toMatchObject({ fontVariant: ['tabular-nums'], numberOfLines: 1 });
      expect(delNode?.props.style).toMatchObject({ fontVariant: ['tabular-nums'], numberOfLines: 1 });

      // Bumping gitStatusRevision triggers a fresh status refetch.
      f.bumpGitRevision();
      await settle();
      expect(f.refetchCount()).toBe(1);
    } finally {
      f.dispose();
    }
  });

  test('falls back to changed file count when diffStats are empty and refreshes when busy transitions to idle', async () => {
    const f = renderWorkStatus({
      busy: true,
      gitResponse: {
        isGitRepository: true,
        current: 'feat/nsh-desktop',
        files: [{ path: 'untracked.txt', index: '?', working_dir: '?' }],
      },
    });
    try {
      f.renderTree();
      await settle();

      const nodes = f.renderTree();
      const texts = nodes.filter(node => node.type === 'Text').map(node => node.children.join(''));
      expect(texts).toContain('1');
      expect(texts.some(v => v.startsWith('+'))).toBe(false);

      f.setBusy(false);
      await settle();
      expect(f.refetchedKeys()).toEqual([
        JSON.stringify(['shell-status', 'ses_1']),
        JSON.stringify(['desktop-work-status-dir', '/workspace/gcode']),
        JSON.stringify(['desktop-work-status-children', '/workspace/gcode', 'ses_1']),
      ]);
    } finally {
      f.dispose();
    }
  });


  test('warms overlay panel on first open, hides with display:none on close while backgrounded', async () => {
    const f = renderWorkStatus({

      overlayOpen: false,
      gitResponse: { isGitRepository: true, current: 'main', files: [] },
    });
    try {
      expect(f.renderTree()).toEqual([]);

      f.setOverlayOpen(true);
      await settle();
      let nodes = f.renderTree();
      let panel = nodes.find(node => node.props.testID === 'desktop-work-status-panel');
      expect(nodes.some(node => node.props.testID === 'desktop-work-status-backdrop')).toBe(true);
      expect(panel?.props.style).toMatchObject({ display: 'flex', pointerEvents: 'auto' });

      f.setOverlayOpen(false);
      await settle();
      nodes = f.renderTree();
      panel = nodes.find(node => node.props.testID === 'desktop-work-status-panel');
      expect(nodes.some(node => node.props.testID === 'desktop-work-status-backdrop')).toBe(false);
      expect(panel?.props.style).toMatchObject({ display: 'none', pointerEvents: 'none' });

      // Backgrounding the chat in the warm LRU pool keeps panel hidden (display:none, visible=false)
      f.setActive(false);
      nodes = f.renderTree();
      panel = nodes.find(node => node.props.testID === 'desktop-work-status-panel');
      expect(panel?.props.style).toMatchObject({ display: 'none', pointerEvents: 'none' });

      // Re-opening after returning restores display:flex immediately without remounting.
      f.setActive(true);
      f.setOverlayOpen(true);
      nodes = f.renderTree();
      panel = nodes.find(node => node.props.testID === 'desktop-work-status-panel');
      expect(panel?.props.style).toMatchObject({ display: 'flex', pointerEvents: 'auto' });
    } finally {
      f.dispose();
    }
  });

  test('keeps active agents visible and groups inactive agents under completed', () => {
    const f = renderWorkStatus({ gitResponse: {}, subagents: [
      { key: 'a', label: 'Active', seed: 'a', phase: 'working' },
      { key: 'b', label: 'Finished', seed: 'b', phase: 'done' },
    ] });
    try {
      const names = () => f.renderTree().filter(n => n.type === 'Text').map(n => n.children.join(''));
      expect(names()).toContain('Active');
      expect(names()).toContain('Finished');
      (f.renderTree().find(n => n.props.testID === 'desktop-work-status-completed-toggle')!.props.onPress as () => void)();
      expect(names()).not.toContain('Finished');
      f.setOverlayOpen(false);
      f.renderTree();
      f.setOverlayOpen(true);
      expect(names()).toContain('Finished');
    } finally { f.dispose(); }
  });

  test('shows live commands before subagents without duplicating composer tasks and removes completed commands', async () => {
    const commands = [{background: true, status: 'running', id: 'cmd1', command: 'cargo build', seconds: 71, output: 'Compiling', stopping: false}];
    const f = renderWorkStatus({
      busy: true, commands, gitResponse: { isGitRepository: false },
      subagents: [{ key: 'a', sessionID: 'child', label: 'Reviewer', seed: 'a', phase: 'working' }],
    });
    try {
      f.renderTree();
      await settle();
      const nodes = f.renderTree();
      const labels = nodes.filter(n => n.type === 'Text').map(n => n.children.join(''));
      expect(labels.filter(l => ['chat.overview.todos', 'chat.workStatus.section.background', 'chat.workStatus.section.subagents'].includes(l)))
        .toEqual(['chat.workStatus.section.background', 'chat.workStatus.section.subagents']);
      expect(labels).not.toContain('chat.workStatus.ariaLabel');
      expect(labels).toContain('1:11');
      const press = (id: string) => (nodes.find(n => n.props.testID === id)!.props.onPress as () => void)();
      press('desktop-work-status-commands-toggle');
      press('desktop-work-status-subagents-toggle');
      const collapsed = f.renderTree();
      expect(collapsed.some(n => n.props.testID === 'desktop-work-status-command-cmd1')).toBe(false);
      expect(collapsed.some(n => n.type === 'Text' && n.children.join('') === 'Reviewer')).toBe(false);
      f.setOverlayOpen(false);
      f.setOverlayOpen(true);
      const reopened = f.renderTree();
      expect(reopened.some(n => n.props.testID === 'desktop-work-status-command-cmd1')).toBe(true);
      expect(reopened.some(n => n.type === 'Text' && n.children.join('') === 'Reviewer')).toBe(true);
      press('desktop-work-status-command-cmd1');
      expect(f.renderTree().some(n => n.type === 'Text' && n.children.join('') === 'Compiling')).toBe(true);
      commands.length = 0;
      press('desktop-work-status-stop-cmd1');
      await settle();
      expect(f.requests).toContain('/api/session/ses_1/commands/stop');
      expect(f.renderTree().some(n => n.props.testID === 'desktop-work-status-commands')).toBe(false);
    } finally { f.dispose(); }
  });

  test('shows only running detached commands after the chat turn ends', async () => {
    const item = { background: true, status: 'running', id: 'a', command: 'server', seconds: 8, output: '', stopping: false };
    const f = renderWorkStatus({busy: false, gitResponse: {}, commands: [
      item, {...item, id:'b', background:false, command:'foreground'}, {...item, id:'c', status:'failed', command:'ended'},
    ]});
    try {
      f.renderTree();
      await settle();
      const rows = f.renderTree().filter(n => n.type === 'Text').map(n => n.children.join(''));
      expect(rows).toContain('server');
      expect(rows).not.toContain('foreground');
      expect(rows).not.toContain('ended');
    } finally { f.dispose(); }
  });

  test('excludes historical background shells', async () => {
    const f = renderWorkStatus({
      gitResponse: { isGitRepository: true, current: 'main', files: [] },
    });
    try {
      f.setMessages([
        {
          id: 'm1',
          role: 'assistant',
          text: '',
          tools: [
            {
              id: 'p1',
              type: 'tool',
              tool: 'shell',
              state: {
                status: 'completed',
                input: { command: 'bun run test' },
                output: 'Command moved to the background (shell ID: sh_done).',
                metadata: { shellID: 'sh_done', background: true, exitCode: 0 },
              },
            },
          ],
        },
        {
          id: 'm2',
          role: 'user',
          text: '<background-result kind="shell" id="sh_done" state="completed" command="bun run test" exit="0">ok</background-result>',
        },
      ]);
      f.renderTree();
      await settle();

      let nodes = f.renderTree();
      expect(nodes.some(node => node.props.testID === 'desktop-work-status-subagents-toggle')).toBe(false);
      expect(nodes.some(node => node.props.testID === 'desktop-work-status-shell-sh_running')).toBe(false);

      // Completed subagents still show with their own exact done count (excluding completed shells).
      f.setSubagents([
        { key: 'sub_1', sessionID: 'ses_child_1', label: 'Reviewer', seed: 'Reviewer', phase: 'done' },
      ]);
      nodes = f.renderTree();
      expect(nodes.some(node => node.props.testID === 'desktop-work-status-subagents-toggle')).toBe(true);
      expect(nodes.filter(node => node.type === 'Text').map(node => node.children.join(''))).toContain(
        'chat.todo.completed (1)',
      );
      expect(nodes.some(node => node.props.testID === 'desktop-work-status-shell-history-sh_done')).toBe(false);
    } finally {
      f.dispose();
    }
  });

  test('renders stacked subagent avatars with concentric cutout rings, front-to-back zIndex, and surface-matched ring color', async () => {
    const subagents = [
      { key: 'sub_1', sessionID: 'ses_child_1', label: 'Alpha', seed: 'sub_1', phase: 'done' as const },
      { key: 'sub_2', sessionID: 'ses_child_2', label: 'Beta', seed: 'sub_2', phase: 'done' as const },
      { key: 'sub_3', sessionID: 'ses_child_3', label: 'Gamma', seed: 'sub_3', phase: 'done' as const },
      { key: 'sub_4', sessionID: 'ses_child_4', label: 'Delta', seed: 'sub_4', phase: 'done' as const },
    ];

    const inlineFixture = renderWorkStatus({

      gitResponse: { isGitRepository: true, current: 'main', files: [] },
      subagents,
    });
    try {
      const nodes = inlineFixture.renderTree();
      await settle();
      const stack = nodes.find(node => node.props.testID === 'desktop-work-status-subagent-stack');
      expect(stack?.props.style).toMatchObject({
        flexDirection: 'row',
        alignItems: 'center',
        marginLeft: -2,
        marginRight: -2,
      });

      const faces = [0, 1, 2].map(idx => nodes.find(node => node.props.testID === `desktop-work-status-subagent-face-${idx}`));
      expect(nodes.find(node => node.props.testID === 'desktop-work-status-subagent-face-3')).toBeUndefined();
      expect(faces[0]?.props.style).toMatchObject({
        position: 'relative',
        zIndex: 3,
        width: 19,
        height: 19,
        borderRadius: 6,
        backgroundColor: '#242424',
        marginLeft: 0,
      });
      expect(faces[1]?.props.style).toMatchObject({
        zIndex: 2,
        marginLeft: -7,
        backgroundColor: '#242424',
      });
      expect(faces[2]?.props.style).toMatchObject({
        zIndex: 1,
        marginLeft: -7,
        backgroundColor: '#242424',
      });

      const avatars = nodes.filter(node => node.type === 'NativeAgentAvatar');
      expect(avatars).toHaveLength(3 + subagents.length);
      for (const avatar of avatars) {
        expect(avatar.props).toMatchObject({ size: 15, radius: 4 });
      }
    } finally {
      inlineFixture.dispose();
    }

    const overlayFixture = renderWorkStatus({

      overlayOpen: true,
      gitResponse: { isGitRepository: true, current: 'main', files: [] },
      subagents,
    });
    try {
      const nodes = overlayFixture.renderTree();
      await settle();
      const firstFace = nodes.find(node => node.props.testID === 'desktop-work-status-subagent-face-0');
      expect(firstFace?.props.style).toMatchObject({ backgroundColor: '#242424' });
    } finally {
      overlayFixture.dispose();
    }
  });

  test('constrains scroll container and rows to panel width with ellipsis truncation and full-text tooltips', async () => {
    const longBranch = 'feat/very-long-branch-name-that-must-truncate-inside-work-status-panel';
    const longSubagent = 'Fix Stream A: Attachments, Deduplication, and Long Title';
    const f = renderWorkStatus({

      gitResponse: { isGitRepository: true, current: longBranch, files: [] },
      subagents: [{ key: 'sub_long', sessionID: 'ses_child_long', label: longSubagent, seed: 'sub_long', phase: 'done' }],
    });
    try {
      f.renderTree();
      await settle();

      let nodes = f.renderTree();
      const values = nodes.filter(n => n.type === 'Text').map(n => n.children.join(''));
      expect(values).not.toContain('layout.mainTab.terminal');
      expect(f.requests.some(path => path.startsWith('/api/mcp'))).toBe(false);

      const panel = nodes.find(node => node.props.testID === 'desktop-work-status-panel');
      const scroll = nodes.find(node => node.props.testID === 'desktop-work-status-scroll');
      expect(panel?.props.style).toMatchObject({ width: 312, overflow: 'hidden' });
      expect(scroll?.props.style).toMatchObject({ width: '100%', minWidth: 0 });

      const projectRow = nodes.find(node => node.type === 'View' && node.props.tooltip === 'chat.workStatus.section.project: /workspace/gcode');
      expect(projectRow?.props.style).toMatchObject({ width: '100%', minWidth: 0, overflow: 'hidden' });
      const branchRow = nodes.find(node => node.type === 'View' && node.props.tooltip === `gitView.branch.currentBranchTooltip: ${longBranch}`);
      expect(branchRow?.props.style).toMatchObject({ width: '100%', minWidth: 0, overflow: 'hidden' });

      const subagentRow = nodes.find(node => node.type === 'Button' && node.props.tooltip === longSubagent);
      expect(subagentRow?.props.style).toMatchObject({ width: '100%', minWidth: 0, overflow: 'hidden' });

      const texts = nodes.filter(node => node.type === 'Text');
      for (const expectedText of ['gcode', longBranch, longSubagent]) {
        const textNode = texts.find(node => node.children.join('') === expectedText);
        expect(textNode?.props.style).toMatchObject({
          numberOfLines: 1,
          textOverflow: 'ellipsis',
        });
      }
    } finally {
      f.dispose();
    }
  });

  test('shares directory-scoped git and worktree cache across sessions so branch and changes stay stable above subagents on frame 0', async () => {
    const sharedQueryCache = new Map<string, unknown>();
    const first = renderWorkStatus({
      sessionId: 'ses_first',
      sharedQueryCache,
      gitResponse: {
        isGitRepository: true,
        current: 'main',
        files: [{ path: 'a.ts', index: 'M', working_dir: ' ' }],
        diffStats: { 'a.ts': { insertions: 20, deletions: 7 } },
      },
    });
    try {
      first.renderTree();
      await settle();
      expect(sharedQueryCache.has(JSON.stringify(['desktop-work-status-dir', '/workspace/gcode']))).toBe(true);
    } finally {
      first.dispose();
    }

    // Cold-mounting a second session in the same directory renders branch and +20 / −7 on frame 0
    // before any new network request completes, keeping subagents in their final position below.
    const second = renderWorkStatus({
      sessionId: 'ses_second',
      sharedQueryCache,
      deferRequests: true,
      gitResponse: { isGitRepository: true, current: 'main', files: [] },
      subagents: [{ key: 'sub_1', sessionID: 'ses_child_1', label: 'Worker', seed: 'sub_1', phase: 'working' }],
    });
    try {
      const frame0 = second.renderTree();
      const texts = frame0.filter(node => node.type === 'Text').map(node => node.children.join(''));
      expect(texts).toContain('main');
      expect(texts).toContain('+20');
      expect(texts).toContain('−7');
      expect(texts).toContain('chat.workStatus.subagent.workingCount:1');
      expect(texts.indexOf('main')).toBeLessThan(texts.indexOf('chat.workStatus.subagent.workingCount:1'));
      expect(texts.indexOf('+20')).toBeLessThan(texts.indexOf('chat.workStatus.subagent.workingCount:1'));
    } finally {
      second.dispose();
    }
  });
});
