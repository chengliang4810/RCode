import { desktopWindowAcceptsKeys } from './desktop-window-keyboard';
import { cleanup, Clipboard, computed, effect, keymap, Scroll, Text, untracked, View } from 'nsh';
import { Button, Popover } from 'nsh/base';
import { mergeWorkStatusSubagents } from './shared/components/chat/work-status/workStatusSubagents';
import { normalizeDirectoryKey } from './shared/lib/pathNormalization';
import { inChangeGroup } from './chat-changes-model';
import { messageWork } from './chat-background-work';
import { NativeAgentAvatar, NativeAgentAvatarStack } from './chat-identity';
import { DESKTOP_BTN_TRANSITION } from './desktop-motion';
import {
  useDesktopWindowActions,
} from './desktop-state';
import {
  DESKTOP_GEOMETRY,
  desktopGlassHoverFill,
  desktopGlassPopoverStyle,
  desktopPalette,
} from './desktop-theme';
import { Icon } from './Icon';
import { t } from './i18n';
import { createActive, createQuery, createQueryClient, createScopeLane, createStore, createTimeout } from './kit';
import { nameOf, record, text, unwrap, type ChatTarget, type Message } from './model';
import { app, sessionWork } from './state';

const DESKTOP_WORK_STATUS_AVATAR_SIZE = 15;
const DESKTOP_WORK_STATUS_AVATAR_RADIUS = 4;

type GitStatusInfo = { state: 'unknown' | 'not-repository' | 'ready'; branch: string | null; changed: number; stagedOnly: boolean; additions: number; deletions: number };
type WorktreeInfo = { name: string; path: string; branch: string; linked: boolean };
type ChildSessionRow = { id: string; title: string; directory: string };
type DirectoryStatusSnapshot = {
  gitFailed?: boolean;
  gitInfo: GitStatusInfo;
  worktree: WorktreeInfo | null;
};

const EMPTY_GIT: GitStatusInfo = { state: 'unknown', branch: null, changed: 0, stagedOnly: false, additions: 0, deletions: 0 };
const EMPTY_DIR_SNAPSHOT: DirectoryStatusSnapshot = { gitInfo: EMPTY_GIT, worktree: null };
const EMPTY_CHILDREN: readonly ChildSessionRow[] = [];

function basename(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] || path;
}

function parseGitInfo(value: unknown): GitStatusInfo {
  const g = record(value);
  if (g.isGitRepository === false) return { ...EMPTY_GIT, state: 'not-repository' };
  const files = Array.isArray(g.files) ? g.files : [];
  let additions = 0;
  let deletions = 0;
  for (const stat of Object.values(record(g.diffStats))) {
    const s = record(stat);
    additions += typeof s.insertions === 'number' ? s.insertions : 0;
    deletions += typeof s.deletions === 'number' ? s.deletions : 0;
  }
  const stagedOnly = files.length > 0 && files.every(file =>
    typeof file?.index === 'string' && typeof file.working_dir === 'string' &&
    inChangeGroup(file, true) && !inChangeGroup(file, false));
  return { state: 'ready', branch: text(g.current) || null, changed: files.length, stagedOnly, additions, deletions };
}

export function DesktopCheckoutButton(props: { directory: string; prefix: string; sessionId: string }) {
  const { desktopState } = useDesktopWindowActions();
  const lane = createScopeLane({ active: () => !!props.directory });
  const checkout = createQuery<WorktreeInfo | null>({
    lane,
    key: () => props.directory ? ['desktop-checkout', props.directory] : null,
    staleTime: 5000,
    keepPreviousData: false,
    queryFn: async ({ request }) => {
      const dir = props.directory;
      return parseWorktree(await request('/api/git/worktrees?directory=' + encodeURIComponent(dir)), dir);
    },
  });
  const busy = computed(() => {
    const work = sessionWork();
    return work.executing.has(props.sessionId) || work.running.has(props.sessionId);
  });
  let running = untracked(busy);
  let revision = untracked(desktopState.gitStatusRevision);
  let focus = untracked(desktopState.gitRevalidateRevision);
  effect(() => {
    const next = desktopState.gitStatusRevision();
    const focused = desktopState.gitRevalidateRevision();
    const finished = running && !busy();
    running = busy();
    if (next === revision && focused === focus && !finished) return;
    revision = next;
    focus = focused;
    void checkout.refetch(true);
  });
  const [ui, setUi] = createStore({ hover: false, pinned: false });
  const leave = createTimeout();
  const enter = () => { leave.clear(); setUi('hover', true); };
  const exit = () => leave.schedule(() => setUi('hover', false), 160);
  const current = () => checkout.error() ? null : checkout.data();
  const p = () => desktopPalette();
  const line = () => ({ fontSize: 12, color: p().foreground, minWidth: 0, flexShrink: 1 });
  const label = () => current()?.linked ? t('sessions.sidebar.sessionDialogs.worktree.label') : props.directory;
  return (
    <View desktop={{ windowDrag: false }} style={{ width: 28, height: 28, flexShrink: 0 }}>
      <Popover
        open={ui.hover() || ui.pinned()}
        placement="bottom" align="start" offset={4} margin={8} closeOnEscape closeOnPressOutside
        onOpenChange={e => {
          leave.clear();
          if (!e.open && e.reason !== 'triggerPress') setUi({ pinned: false, hover: false });
          else setUi({ pinned: !ui.pinned(), hover: false });
        }}
        popupStyle={{ ...desktopGlassPopoverStyle(12), width: 290, padding: 12 }}
        trigger={
          <View testID={props.prefix + 'checkout'} role="button" accessibilityLabel={label()}
            onMouseEnter={enter} onMouseLeave={exit}
            style={{ width: 28, height: 28, borderRadius: 8, alignItems: 'center', justifyContent: 'center',
              backgroundColor: ui.pinned() || ui.hover() ? desktopGlassHoverFill() : 'transparent' }}>
            <Icon name="folder-open" size={16} color={p().mutedForeground} />
            <If when={!!current()?.linked}>
              <View style={{ position: 'absolute', bottom: 2, right: 1, backgroundColor: p().background, borderRadius: 6 }}>
                <Icon name="git-branch" size={11} color={p().foreground} />
              </View>
            </If>
          </View>
        }>
        <View testID={props.prefix + 'checkout-info'} onMouseEnter={enter} onMouseLeave={exit} style={{ gap: 8 }}>
          <Text style={{ ...line(), color: p().mutedForeground }}>{props.directory}</Text>
          <If when={!!current()?.linked}>
            <View style={{ flexDirection: 'row', alignItems: 'center', gap: 6 }}>
              <Icon name="node-tree" size={14} color={p().mutedForeground} />
              <Text testID={props.prefix + 'checkout-tree'} style={line()}>{current()?.name ?? ''}</Text>
            </View>
          </If>
          <If when={!!current()?.branch}>
            <View style={{ flexDirection: 'row', alignItems: 'center', gap: 6 }}>
              <Icon name="git-branch" size={14} color={p().mutedForeground} />
              <Text testID={props.prefix + 'checkout-branch'} style={line()}>{current()?.branch ?? ''}</Text>
            </View>
          </If>
        </View>
      </Popover>
    </View>
  );
}

function parseWorktree(value: unknown, dir: string): WorktreeInfo | null {
  if (!Array.isArray(value)) return null;
  const cwd = normalizeDirectoryKey(dir);
  let match: WorktreeInfo | null = null;
  let bestLen = 0;
  for (const item of value) {
    const row = record(item);
    const wtPath = text(row.path);
    const key = normalizeDirectoryKey(wtPath);
    if (!key || key.length <= bestLen || (cwd !== key && !cwd.startsWith(key.endsWith('/') ? key : `${key}/`))) {
      continue;
    }
    match = { path: wtPath, name: text(row.name) || nameOf(wtPath), branch: text(row.branch), linked: item !== value[0] };
    bestLen = key.length;
  }
  return match;
}

function parseChildren(value: unknown, sessionId: string, dir: string): ChildSessionRow[] | null {
  const rows = unwrap(value);
  if (!Array.isArray(rows)) return null;
  const parsed: ChildSessionRow[] = [];
  for (const item of rows) {
    const row = record(item);
    const id = text(row.id);
    if (!id || id === sessionId || row.parentID !== sessionId) continue;
    parsed.push({
      id,
      title: text(row.title),
      directory: text(record(row.location).directory) || text(row.directory) || dir,
    });
  }
  return parsed;
}

export type ShellSnapshot = { waiting: number; byCall: Map<string, string>; jobs: Map<string, { status: string; seconds: number; logPath: string }> };
export function DesktopWorkStatusPanel(props: {
  target: ChatTarget;
  onSnapshot?: (rows: ShellSnapshot) => void;
  statusOnly?: boolean;
  messages: () => readonly Message[];
  busy: () => boolean;
  active?: () => boolean;
  ready?: () => boolean;
}) {
  const {
    desktopOpenWorkingDiff,
    desktopOpenSubagentTab,
    desktopShowToast,
    desktopState,
  } = useDesktopWindowActions();
  const p = () => desktopPalette();
  const active = () => props.active?.() ?? true;
  const ready = () => props.ready?.() ?? true;
  const visible = computed(() => active() && !props.statusOnly && desktopState.workStatusOverlayOpen());

  const alive = createActive(undefined, false);
  const copyTimer = createTimeout();
  const lane = createScopeLane({ active: () => visible() });
  const [ui, setUi] = createStore({
    copiedKey: null as string | null,
    commandsExpanded: true,
    subagentsExpanded: true,
    completedExpanded: true,
    expandedCommand: '',
    stoppingCommand: '',
    failedCommand: '',
    panelWarmed: false,
    polling: false,
  });

  const panelMounted = computed(() => visible() || ui.panelWarmed());
  effect(() => {
    if (visible()) setUi('panelWarmed', true);
    else setUi({ commandsExpanded: true, subagentsExpanded: true, completedExpanded: true, expandedCommand: '' });
  });

  // Escape closes overlay popover (matching Electron WorkStatusPanel).
  effect(() => {
    if (!visible()) return;
    if (!desktopWindowAcceptsKeys()) return;
    cleanup(
      keymap.bind('escape', () => { desktopState.workStatusOverlayOpen.set(false); }, {
        when: 'always',
        overFocused: true,
      }),
    );
  });

  type Command = { id: string; command: string; output: string; seconds: number; stopping: boolean };
  const commandPath = '/api/session/' + encodeURIComponent(props.target.id) + '/commands';
  const watchCommands = visible;
  // The agent can finish a turn before its shell tasks exit. Track status without fetching output.
  let known = new Map<string, string>();
  let initialized = false;
  effect(() => {
    if (!active()) return;
    const id = props.target.id;
    cleanup(() => {
      const ids = untracked(desktopState.waitingShell);
      if (!ids.has(id)) return;
      const updated = new Map(ids);
      updated.delete(id);
      desktopState.waitingShell.set(updated);
    });
  });
  const status = createQuery<null>({
    active: () => active() && ready(),
    client: createQueryClient(),
    key: () => active() && ready() ? ['shell-status', props.target.id] : null,
    staleTime: 0,
    refetchInterval: () => active() && (ui.polling() || props.busy()) ? 2000 : false,
    queryFn: async ({ request, current }) => {
      const data = record(unwrap(await request(commandPath + '/status')));
      const rows = data.commands;
      if (!Array.isArray(rows)) throw new Error('Invalid shell status');
      if (!current()) return null;
      const next = new Map<string, string>();
      let changed = false;
      for (const item of rows) {
        if (!item.background) continue;
        next.set(item.id, item.status);
        if (known.get(item.id) !== item.status) changed = true;
        if (initialized && item.status !== 'running' && known.get(item.id) !== item.status) {
          const label = item.status === 'completed' ? t('chat.todo.completed') :
            item.status === 'stopped' ? t('chat.workStatus.shell.stopped') : t('chat.overview.failed');
          desktopShowToast(t('chat.workStatus.section.background') + ' · ' + label + ' · ' + String(item.command).split(/\s/)[0].slice(0, 40),
            item.status === 'failed' ? 'error' : 'info');
        }
      }
      if (initialized && changed && visible()) void commands.refetch(true);
      const jobs: ShellSnapshot['jobs'] = new Map(rows.filter(r => r.background && r.logPath).map(r => [r.id, r]));
      const byCall = new Map<string, string>();
      for (const item of rows) {
        if (item.callID && jobs.has(item.id) && !byCall.has(item.callID)) byCall.set(item.callID, item.id);
      }
      const waiting = data.waiting === true ? rows.filter(r => r.background && r.status === 'running').length : 0;
      if (changed || known.size !== next.size || !initialized || ui.polling() || waiting) props.onSnapshot?.({ jobs, waiting, byCall });
      const ids = untracked(desktopState.waitingShell);
      if (ids.get(props.target.id) !== !!waiting) {
        const updated = new Map(ids);
        updated.set(props.target.id, !!waiting);
        desktopState.waitingShell.set(updated);
      }
      initialized = true;
      known = next;
      setUi('polling', [...next.values()].includes('running'));
      return null;
    },
  });
  const commandCache = createQueryClient();
  const commands = createQuery<Command[]>({
    lane,
    client: commandCache,
    key: () => watchCommands() ? ['session-commands', props.target.id] : null,
    staleTime: 0,
    keepPreviousData: false,
    refetchInterval: () => watchCommands() && (ui.polling() || props.busy()) ? 1000 : false,
    queryFn: async ({ request }) => {
      const rows = record(unwrap(await request(commandPath))).commands;
      if (!Array.isArray(rows) || !rows.every(row => row && typeof row.id === 'string' &&
        typeof row.command === 'string' && typeof row.output === 'string' &&
        Number.isSafeInteger(row.seconds) && typeof row.stopping === 'boolean')) {
        throw new Error('Invalid command snapshot');
      }
      return rows.filter(row => row.background === true && row.status === 'running');
    },
  });
  effect(() => {
    if (!watchCommands()) {
      commandCache.clear();
      setUi({ expandedCommand: '', stoppingCommand: '', failedCommand: '' });
    }
  });
  const running = () => watchCommands() && !commands.error() ? commands.data() ?? [] : [];
  async function stopCommand(id: string) {
    const current = lane.lane();
    if (!current || ui.stoppingCommand() || !running().some(row => row.id === id)) return;
    setUi({ stoppingCommand: id, failedCommand: '' });
    try {
      const result = unwrap(await current.request(commandPath + '/stop', 'POST', { id }));
      if (record(result).stopping !== true) throw new Error('Stop not confirmed');
    } catch {
      if (current.current()) setUi('failedCommand', id);
    } finally {
      if (current.current()) {
        setUi('stoppingCommand', '');
        void commands.refetch(true);
      }
    }
  }

  // Share Git summary & worktree across all sessions in the same directory so switching sessions
  // hits cache synchronously on frame 0 without collapsing branch/changes rows above subagents.
  const dirStatusQuery = createQuery<DirectoryStatusSnapshot>({
    lane,
    key: () => (visible() && props.target.directory ? ['desktop-work-status-dir', props.target.directory] : null),
    staleTime: 5_000,
    initialData: EMPTY_DIR_SNAPSHOT,
    keepPreviousData: true,
    queryFn: async ({ request, previous }) => {
      const prev = previous ?? EMPTY_DIR_SNAPSHOT;
      const dir = props.target.directory;
      const encodedDir = encodeURIComponent(dir);
      const [gitRes, wtRes] = await Promise.allSettled([
        request(`/api/git/status?directory=${encodedDir}`),
        request(`/api/git/worktrees?directory=${encodedDir}`),
      ]);
      const git = gitRes.status === 'fulfilled' ? gitRes.value : null;
      const gitFailed = typeof record(git).isGitRepository !== 'boolean';
      return {
        gitFailed,
        gitInfo: gitFailed ? prev.gitInfo : parseGitInfo(git),
        worktree: wtRes.status === 'fulfilled' && Array.isArray(wtRes.value) ? parseWorktree(wtRes.value, dir) : prev.worktree,
      };
    },
  });

  // Fetch child sessions per session ID while keeping its own cache entry across LRU eviction.
  // Deferred until the chat transcript reveals so it never contends with initial cold open.
  const childrenQuery = createQuery<readonly ChildSessionRow[]>({
    lane,
    key: () => (visible() && ready() && props.target.directory ? ['desktop-work-status-children', props.target.directory, props.target.id] : null),
    staleTime: 15_000,
    initialData: EMPTY_CHILDREN,
    keepPreviousData: true,
    queryFn: async ({ request, previous }) => {
      const prev = previous ?? EMPTY_CHILDREN;
      const dir = props.target.directory;
      const sessionId = props.target.id;
      const encodedParent = encodeURIComponent(sessionId);
      const childRes = await request(`/api/session?parentID=${encodedParent}&limit=50`);
      return parseChildren(childRes, sessionId, dir) ?? prev;
    },
  });

  // Refresh Git diff stats when Git status bumps, window refocuses, or a busy session turn finishes.
  let lastGitRev = untracked(desktopState.gitStatusRevision);
  let lastGitRevalidateRev = untracked(() =>
    typeof desktopState.gitRevalidateRevision === 'function' ? desktopState.gitRevalidateRevision() : 0,
  );
  effect(() => {
    const rev = desktopState.gitStatusRevision();
    if (rev !== lastGitRev) {
      lastGitRev = rev;
      if (untracked(visible) && props.target.directory) {
        void dirStatusQuery.refetch(true);
      }
    }
  });
  effect(() => {
    const rev =
      typeof desktopState.gitRevalidateRevision === 'function' ? desktopState.gitRevalidateRevision() : 0;
    if (rev !== lastGitRevalidateRev) {
      lastGitRevalidateRev = rev;
      if (untracked(visible) && props.target.directory) {
        void dirStatusQuery.refetch(true);
      }
    }
  });
  let wasBusy = untracked(props.busy);
  effect(() => {
    const busyNow = props.busy();
    const finished = wasBusy && !busyNow;
    wasBusy = busyNow;
    if (finished) {
      if (untracked(active)) void status.refetch(true);
      untracked(() => {
        if (visible() && props.target.directory) {
          void dirStatusQuery.refetch(true);
          void childrenQuery.refetch(true);
        }
      });
    }
  });

  const dirSnapshot = () => dirStatusQuery.data() ?? EMPTY_DIR_SNAPSHOT;
  const gitInfo = () => dirSnapshot().gitInfo;
  const worktree = () => dirSnapshot().worktree;
  const children = () => childrenQuery.data() ?? EMPTY_CHILDREN;

  const project = computed(() => {
    const dirKey = normalizeDirectoryKey(props.target.directory);
    return (
      app.projects().find(proj => {
        const pKey = normalizeDirectoryKey(proj.path);
        return pKey && (dirKey === pKey || dirKey.startsWith(`${pKey}/`));
      }) ?? null
    );
  });

  const projectLabel = computed(() => {
    const proj = project();
    if (proj?.name?.trim()) return proj.name.trim();
    return props.target.directory ? basename(props.target.directory) : null;
  });

  const secondaryWorktree = computed(() => {
    const wt = worktree();
    if (!wt) return null;
    const rootPath = project()?.path ?? props.target.directory;
    return normalizeDirectoryKey(wt.path) === normalizeDirectoryKey(rootPath) ? null : wt;
  });

  const work = () => sessionWork();
  const childByID = computed(() => {
    const rows = new Map(children().map(row => [row.id, row]));
    for (const row of work()?.identities.values() ?? []) {
      if (row.parentID === props.target.id) {
        rows.set(row.id, { id: row.id, title: row.title, directory: row.directory });
      }
    }
    return rows;
  });

  const subagents = computed(() => {
    const executing = work()?.executing;
    const tasks = props.messages().flatMap(message => messageWork(message).tasks);
    return mergeWorkStatusSubagents(
      tasks,
      [...childByID().values()].map(row => ({ ...row, busy: executing?.has(row.id) === true })),
      executing,
    );
  });

  const workingSubagents = computed(() => subagents().filter(item => item.phase === 'working'));
  const doneSubagents = computed(() => subagents().filter(item => item.phase === 'done'));
  const subagentCount = computed(
    () => subagents().length,
  );
  const totalWorkingCount = computed(() => workingSubagents().length);
  const visibleFaces = computed(() =>
    (workingSubagents().length > 0 ? workingSubagents() : subagents()).slice(0, 3),
  );

  const copyValue = (key: string, value: string) => {
    if (!value) return;
    void Clipboard.writeText(value)
      .then(() => {
        if (!alive()) return;
        setUi('copiedKey', key);
        copyTimer.schedule(() => { if (alive()) setUi('copiedKey', null); }, 1500);
      })
      .catch(() => {});
  };

  const closeOverlay = () => {
    desktopState.workStatusOverlayOpen.set(false);
  };
  const hoverBg = desktopGlassHoverFill;
  const avatarRingColor = () => p().elevated ?? p().background;
  const rowStyle = () => ({
    width: '100%' as const,
    minWidth: 0,
    height: 34,
    paddingHorizontal: 6,
    borderRadius: 6,
    flexDirection: 'row' as const,
    alignItems: 'center' as const,
    gap: 8,
    overflow: 'hidden' as const,
  });
  const subRowStyle = () => ({
    width: '100%' as const,
    minWidth: 0,
    height: 28,
    paddingHorizontal: 6,
    borderRadius: 6,
    flexDirection: 'row' as const,
    alignItems: 'center' as const,
    gap: 6,
    overflow: 'hidden' as const,
    ...DESKTOP_BTN_TRANSITION,
  });
  const labelStyle = () => ({
    flex: 1,
    minWidth: 0,
    fontSize: 13,
    color: p().mutedForeground,
    numberOfLines: 1,
    textOverflow: 'ellipsis' as const,
  });

  const agentRows = (items: typeof workingSubagents) => (
    <Each of={items()} key={a => a.key}>
      {agent => (
        <Button
          tooltip={agent().label || agent().sessionID || t('chat.workStatus.subagent.untitled')}
          style={subRowStyle()}
          hoverStyle={{ backgroundColor: hoverBg() }}
          onPress={() => {
            const sid = agent().sessionID;
            if (!sid) return;
            closeOverlay();
            const child = childByID().get(sid);
            desktopOpenSubagentTab({
              kind: 'session',
              id: sid,
              title: agent().label || child?.title || sid,
              directory: child?.directory || props.target.directory,
            });
          }}
        >
          <NativeAgentAvatar
            name={agent().seed}
            size={DESKTOP_WORK_STATUS_AVATAR_SIZE}
            radius={DESKTOP_WORK_STATUS_AVATAR_RADIUS}
          />
          <Text
            style={{
              flex: 1,
              minWidth: 0,
              fontSize: 12,
              color: agent().phase === 'working' ? p().foreground : p().mutedForeground,
              numberOfLines: 1,
              textOverflow: 'ellipsis',
            }}
          >
            {agent().label || agent().sessionID || t('chat.workStatus.subagent.untitled')}
          </Text>
        </Button>
      )}
    </Each>
  );

  function CopyIconButton(cProps: { copyKey: string; value: () => string; label: string }) {
    return (
      <Button
        accessibilityLabel={cProps.label}
        tooltip={ui.copiedKey() === cProps.copyKey ? t('contextSidebar.actions.copied') : cProps.label}
        style={{
          width: 22,
          height: 22,
          borderRadius: 5,
          alignItems: 'center',
          justifyContent: 'center',
          flexShrink: 0,
          ...DESKTOP_BTN_TRANSITION,
        }}
        hoverStyle={{ backgroundColor: hoverBg() }}
        onPress={() => copyValue(cProps.copyKey, cProps.value())}
      >
        <Icon
          name={ui.copiedKey() === cProps.copyKey ? 'check' : 'file-copy'}
          size={13}
          color={ui.copiedKey() === cProps.copyKey ? p().success : p().mutedForeground}
        />
      </Button>
    );
  }

  return (
    <If when={panelMounted()}>
      <>
        <If when={visible()}>
          <View
            testID="desktop-work-status-backdrop"
            style={{ position: 'absolute', top: 0, left: 0, right: 0, bottom: 0, zIndex: 25 }}
            onPress={() => desktopState.workStatusOverlayOpen.set(false)}
          />
        </If>

        <View
          testID="desktop-work-status-panel"
          accessibilityLabel={t('chat.workStatus.ariaLabel')}
          accessibilityElementsHidden={!visible()}
          style={{
            position: 'absolute',
            top: DESKTOP_GEOMETRY.headerHeight + 6,
            right: 12,
            width: 312,
            maxWidth: '94%',
            maxHeight: '80%',
            overflow: 'hidden',
            zIndex: 30,
            display: visible() ? 'flex' : 'none',
            pointerEvents: visible() ? 'auto' : 'none',
            ...desktopGlassPopoverStyle(16),
            borderWidth: 1,
            borderColor: p().border,
            padding: 10,
          }}
        >
          <Scroll testID="desktop-work-status-scroll" style={{ width: '100%', minWidth: 0, maxHeight: 520 }}>
            <View style={{ width: '100%', minWidth: 0, gap: 2 }}>
              <If when={!!projectLabel() || !!props.target.directory}>
                <View
                  testID="desktop-work-status-project"
                  style={{ width: '100%', minWidth: 0, overflow: 'hidden', flexDirection: 'row', alignItems: 'flex-start', gap: 8, paddingHorizontal: 6, paddingVertical: 6 }}
                  tooltip={`${t('chat.workStatus.section.project')}: ${props.target.directory}`}
                >
                  <Icon name="folder" size={16} color={p().mutedForeground} style={{ marginTop: 2 }} />
                  <View style={{ flex: 1, minWidth: 0, gap: 2 }}>
                    <Text testID="desktop-work-status-project-name" style={{ fontSize: 14, lineHeight: 20, fontWeight: '600', color: p().foreground, numberOfLines: 1, textOverflow: 'ellipsis' }}>
                      {projectLabel() ?? ''}
                    </Text>
                    <If when={!!props.target.directory}>
                      <Button tooltip={props.target.directory}
                        accessibilityLabel={t('contextSidebar.actions.copy') + ' ' + props.target.directory}
                        onPress={() => copyValue('directory', props.target.directory)}>
                        <Text testID="desktop-work-status-directory" style={{ fontSize: 12, lineHeight: 17, color: p().mutedForeground, numberOfLines: 2, textOverflow: 'ellipsis' }}>
                          {props.target.directory}
                        </Text>
                      </Button>
                    </If>
                  </View>
                  <If when={!!props.target.directory}>
                    <CopyIconButton copyKey="directory" value={() => props.target.directory} label={t('openInApp.actions.copyPath')} />
                  </If>
                </View>
                <If when={dirSnapshot().gitFailed || !!gitInfo().branch || !!secondaryWorktree() || gitInfo().changed > 0 || running().length > 0 || (watchCommands() && !!commands.error()) || subagentCount() > 0}>
                  <View style={{ height: 1, marginHorizontal: 6, marginVertical: 4, backgroundColor: p().border }} />
                </If>
              </If>
              <If when={dirSnapshot().gitFailed === true}>
                <Button
                  testID="desktop-work-status-git-retry"
                  accessibilityLabel={`${t('gitView.toast.refreshRepositoryFailed')} · ${t('common.actionRetry')}`}
                  tooltip={t('common.actionRetry')}
                  style={{ ...rowStyle(), ...DESKTOP_BTN_TRANSITION }}
                  hoverStyle={{ backgroundColor: hoverBg() }}
                  disabled={dirStatusQuery.isFetching()}
                  onPress={() => { void dirStatusQuery.refetch(true); }}
                >
                  <Icon name="git-branch" size={16} color={p().mutedForeground} />
                  <Text style={labelStyle()}>{t('gitView.toast.refreshRepositoryFailed')}</Text>
                </Button>
              </If>
              <If when={!!gitInfo().branch}>
                <View
                  style={rowStyle()}
                  tooltip={`${t('gitView.branch.currentBranchTooltip')}: ${gitInfo().branch ?? ''}`}
                >
                  <Icon name="git-branch" size={16} color={p().mutedForeground} />
                  <Text style={labelStyle()}>{t('gitView.branch.currentBranchTooltip')}</Text>
                  <Text style={{ maxWidth: '55%', minWidth: 0, fontSize: 13, color: p().foreground, numberOfLines: 1, textOverflow: 'ellipsis' }}>{gitInfo().branch ?? ''}</Text>
                  <CopyIconButton
                    copyKey="branch"
                    value={() => gitInfo().branch ?? ''}
                    label={t('chat.workStatus.action.copyBranch')}
                  />
                </View>
              </If>

              <If when={!!secondaryWorktree()}>
                <View
                  style={rowStyle()}
                  tooltip={`${t('sessions.sidebar.sessionDialogs.worktree.label')}: ${secondaryWorktree()?.path ?? ''}`}
                >
                  <Icon name="node-tree" size={16} color={p().mutedForeground} />
                  <Text style={labelStyle()}>{t('sessions.sidebar.sessionDialogs.worktree.label')}</Text>
                  <Text style={{ maxWidth: '55%', minWidth: 0, fontSize: 13, color: p().foreground, numberOfLines: 1, textOverflow: 'ellipsis' }}>{secondaryWorktree()?.name ?? ''}</Text>
                  <CopyIconButton
                    copyKey="worktree"
                    value={() => secondaryWorktree()?.path ?? ''}
                    label={t('agentManager.detail.actions.copyWorktreePath')}
                  />
                </View>
              </If>

              <If when={gitInfo().changed > 0}>
                <Button
                  testID="desktop-work-status-changes"
                  accessibilityLabel={t('chat.workStatus.action.openChanges')}
                  style={{ ...rowStyle(), ...DESKTOP_BTN_TRANSITION }}
                  hoverStyle={{ backgroundColor: hoverBg() }}
                  onPress={() => {
                    desktopOpenWorkingDiff(props.target.directory, t('chat.workStatus.compact.changes'), gitInfo().stagedOnly);
                    closeOverlay();
                  }}
                >
                  <Icon name="changes" size={16} color={p().mutedForeground} />
                  <Text style={labelStyle()}>{t('chat.workStatus.compact.changes')}</Text>
                  <If
                    when={gitInfo().additions > 0 || gitInfo().deletions > 0}
                    else={() => (
                      <Text
                        style={{
                          fontSize: 12,
                          color: p().mutedForeground,
                          flexShrink: 0,
                          fontVariant: ['tabular-nums'],
                          numberOfLines: 1,
                        }}
                      >
                        {String(gitInfo().changed)}
                      </Text>
                    )}
                  >
                    <View style={{ flexDirection: 'row', alignItems: 'center', gap: 6, flexShrink: 0 }}>
                      <Text
                        style={{
                          fontSize: 12,
                          color: p().success,
                          fontVariant: ['tabular-nums'],
                          numberOfLines: 1,
                        }}
                      >
                        {`+${gitInfo().additions}`}
                      </Text>
                      <Text
                        style={{
                          fontSize: 12,
                          color: p().error,
                          fontVariant: ['tabular-nums'],
                          numberOfLines: 1,
                        }}
                      >
                        {`−${gitInfo().deletions}`}
                      </Text>
                    </View>
                  </If>
                  <View style={{ width: 22, alignItems: 'center' }}>
                    <Icon name="arrow-right-s" size={16} color={p().mutedForeground} />
                  </View>
                </Button>
              </If>

              <If when={running().length > 0 || (watchCommands() && !!commands.error())}>
                <View testID="desktop-work-status-commands" style={{ width: '100%', marginTop: 6, gap: 2 }}>
                  <Button
                    testID="desktop-work-status-commands-toggle"
                    accessibilityState={{ expanded: ui.commandsExpanded() }}
                    style={rowStyle()}
                    hoverStyle={{ backgroundColor: hoverBg() }}
                    onPress={() => setUi('commandsExpanded', prev => !prev)}
                  >
                    <Icon name="terminal" size={16} color={p().mutedForeground} />
                    <Text style={{ ...labelStyle(), color: p().foreground }}>{t('chat.workStatus.section.background')}</Text>
                    <Text style={{ fontSize: 12, color: p().mutedForeground }}>{commands.error() ? '—' : String(running().length)}</Text>
                    <Icon name={ui.commandsExpanded() ? 'arrow-down-s' : 'arrow-right-s'} size={14} color={p().mutedForeground} />
                  </Button>
                  <If when={ui.commandsExpanded()}>
                    <If when={!!commands.error()}>
                      <Text style={{ fontSize: 12, color: p().mutedForeground, paddingHorizontal: 8 }}>{t('chat.workStatus.shell.outputUnavailable')}</Text>
                    </If>
                    <Each of={running()} key={item => item.id}>
                      {item => (
                        <View style={{ width: '100%', minWidth: 0 }}>
                          <View style={subRowStyle()}>
                            <Button
                              testID={`desktop-work-status-command-${item().id}`}
                              accessibilityLabel={item().command}
                              accessibilityState={{ expanded: ui.expandedCommand() === item().id }}
                              tooltip={item().command}
                              style={{ flex: 1, minWidth: 0, flexDirection: 'row', alignItems: 'center', gap: 6, height: 28, borderRadius: 6 }}
                              hoverStyle={{ backgroundColor: hoverBg() }}
                              onPress={() => setUi('expandedCommand', ui.expandedCommand() === item().id ? '' : item().id)}
                            >
                              <Icon name={ui.expandedCommand() === item().id ? 'arrow-down-s' : 'arrow-right-s'} size={14} color={p().mutedForeground} />
                              <Text style={labelStyle()}>{item().command}</Text>
                              <Text style={{ fontSize: 11, color: p().mutedForeground, fontVariant: ['tabular-nums'] }}>
                                {item().stopping || ui.stoppingCommand() === item().id ? t('chat.workStatus.shell.stopping') :
                                  Math.floor(item().seconds / 60) + ':' + String(item().seconds % 60).padStart(2, '0')}
                              </Text>
                            </Button>
                            <Button
                              testID={`desktop-work-status-stop-${item().id}`}
                              accessibilityLabel={t('projectActions.actions.stopNamedAria', { name: item().command })}
                              tooltip={t('chat.workStatus.shell.stop')}
                              disabled={item().stopping || !!ui.stoppingCommand()}
                              style={{ width: 26, height: 26, borderRadius: 6, alignItems: 'center', justifyContent: 'center' }}
                              hoverStyle={{ backgroundColor: hoverBg() }}
                              onPress={() => void stopCommand(item().id)}
                            >
                              <Icon name="stop" size={14} color={p().mutedForeground} />
                            </Button>
                          </View>
                          <If when={ui.failedCommand() === item().id}>
                            <Text style={{ fontSize: 12, color: p().mutedForeground }}>{t('chat.workStatus.shell.stopFailed')}</Text>
                          </If>
                          <If when={ui.expandedCommand() === item().id}>
                            <Scroll style={{ maxHeight: 144, backgroundColor: p().background, borderRadius: 6 }}>
                              <Text style={{ fontSize: 12, color: p().foreground, padding: 8 }}>{item().output || t('chat.workStatus.shell.noOutput')}</Text>
                            </Scroll>
                          </If>
                        </View>
                      )}
                    </Each>
                  </If>
                </View>
              </If>
              <If when={subagentCount() > 0}>
                <View style={{ width: '100%', minWidth: 0, marginTop: 4, gap: 2 }}>
                  <Button
                    testID="desktop-work-status-subagents-toggle"
                    accessibilityState={{ expanded: ui.subagentsExpanded() }}
                    style={{ ...rowStyle(), ...DESKTOP_BTN_TRANSITION }}
                    hoverStyle={{ backgroundColor: hoverBg() }}
                    onPress={() => setUi('subagentsExpanded', prev => !prev)}
                  >
                    <If
                      when={visibleFaces().length > 0}
                      else={() => <Icon name="terminal" size={16} color={p().mutedForeground} />}
                    >
                      <NativeAgentAvatarStack
                        testID="desktop-work-status-subagent-stack"
                        items={visibleFaces()}
                        size={DESKTOP_WORK_STATUS_AVATAR_SIZE}
                        radius={DESKTOP_WORK_STATUS_AVATAR_RADIUS}
                        ringWidth={2}
                        overlap={-7}
                        ringColor={avatarRingColor()}
                        itemTestID={(_, idx) => `desktop-work-status-subagent-face-${idx}`}
                      />
                    </If>
                    <Text style={{ ...labelStyle(), color: p().foreground }}>{t('chat.workStatus.section.subagents')}</Text>
                    <If when={totalWorkingCount() > 0}>
                      <Text style={{ fontSize: 12, color: p().mutedForeground }}>
                        {t('chat.workStatus.subagent.workingCount', { count: totalWorkingCount() })}
                      </Text>
                    </If>
                    <Icon
                      name={ui.subagentsExpanded() ? 'arrow-down-s' : 'arrow-right-s'}
                      size={14}
                      color={p().mutedForeground}
                    />
                  </Button>
                  <If when={ui.subagentsExpanded()}>
                    <View style={{ width: '100%', minWidth: 0, paddingLeft: 6, gap: 2 }}>
                      {agentRows(workingSubagents)}
                      <If when={doneSubagents().length > 0}>
                        <Button
                          testID="desktop-work-status-completed-toggle"
                          accessibilityState={{ expanded: ui.completedExpanded() }}
                          style={subRowStyle()}
                          hoverStyle={{ backgroundColor: hoverBg() }}
                          onPress={() => setUi('completedExpanded', prev => !prev)}
                        >
                          <Icon name={ui.completedExpanded() ? 'arrow-down-s' : 'arrow-right-s'} size={14} color={p().mutedForeground} />
                          <Text style={labelStyle()}>{t('chat.todo.completed')} ({doneSubagents().length})</Text>
                        </Button>
                        <If when={ui.completedExpanded()}>
                          {agentRows(doneSubagents)}
                        </If>
                      </If>
                    </View>
                  </If>
                </View>
              </If>
            </View>
          </Scroll>
        </View>
      </>
    </If>
  );
}
