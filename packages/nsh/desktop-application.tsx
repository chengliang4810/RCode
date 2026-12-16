import { TerminalSlot, DesktopTerminalLayer } from './desktop-terminal-layer';
import { desktopDrop, opposite, type Edge } from './desktop-drop';
import { PaneDivider, PaneOverlay, WorkspaceDragOverlay } from './desktop-drop-views';
import {
  cleanup,
  computed,
  effect,
  host,
  keymap,
  lifecycle,
  platform,
  Scroll,
  signal,
  Storage,
  Text,
  untracked,
  UrlScheme,
  View,
  type JSX,
  type KeyBindingOptions,
  type ScrollRef,
} from 'nsh';
import { createRetentionProtection } from './settings-retention-protection';
import { Button, ResizablePanel, ResizablePanelGroup } from 'nsh/base';
import {
  Application,
  currentWindow,
  focusedWindow,
  isAvailable as isDesktopAvailable,
  Menu,
  Tray,
  Window,
  type MenuItem,
  type WindowPlacement,
} from 'nsh/desktop';
import trayMark from './assets/brand/gcode-gc-mark-black.svg';
import { id as generateId, projectsFrom, record, unwrap, type Connection, type Session } from './model';
import { normalizePath } from './shared/lib/pathNormalization';
import { nativeAppearance } from './appearance';
import { createDesktopAppearance } from './desktop-appearance';
import { setWindowColorReader } from './appearance-colors';
import { assistantChatTarget } from './assistants';
import { orderedAssistants } from './assistants-core';
import { deepLinkSettingsPage, findDeepLinkSession, nativePairingLink, parseNativeDeepLink, resolveDeepLinkTarget } from './deep-links';
import { Icon } from './Icon';
import { language, setWindowLanguageReader, t } from './i18n';
import {
  createActive,
  createScopeLane,
  createRuntimeEvent,
  createStore,
  createTimeout,
  type ScopeLaneController,
} from './kit';
import { native } from './runtime';
import { flushAllDrafts } from './drafts';
import { deviceChatPreferences, deviceChatPreferenceStore } from './settings-preferences-device';
import {
  app,
  captureHostOperation,
  disconnectConnection,
  loadConnections,
  invalidateSessionHistoryCache,
  refresh,
  rootErrorActions,
  rootErrorFeedback,
  run,
  runtimeLifecycle,
} from './state';
import {
  DESKTOP_RETAINED_CHAT_MAX_ENTRIES,
  EMPTY_DESKTOP_RETAINED_CHAT_POOL,
  desktopChatSessionKey,
  canSplitDesktopSession,
  reconcileDesktopRetainedChats,
  type DesktopRetainedChatEntry,
  type DesktopRetainedChatPoolState,
} from './desktop-session-pool';
import {
  desktopHostPool,
  HostRuntimeProvider,
  observeHostRuntime,
  registerDesktopHostRuntimeFallback,
  runWithHostRuntime,
  useHostRuntime,
} from './desktop-host-pool';
import {
  closeDesktopMainWindow,
  focusAnyOpenDesktopWindow,
  getDesktopWindowRef,
  handleDesktopQuitFreeze,
  listMiniChatWindowOwners,
  newWorkspacePosition,
  WORKSPACE_WINDOW_SIZE,
  openNewDesktopWindow,
  prepareDesktopQuit,
  registerDesktopWindowRef,
  restoreDesktopWindow,
  requestDesktopWindowClose,
  restoreDesktopWindowSessionOnStartup,
  secondaryDesktopWindowIds,
  syncDesktopWindowPlacement,
  syncHostPoolFromNative,
} from './desktop-window-manager';
import {
  cancelDesktopQuitShortcut,
  installDesktopQuitShortcutMonitor,
  resumeDesktopQuitShortcut,
} from './desktop-quit-shortcut';
import { miniChatOwnerWindowId, openDesktopMiniChatWindow } from './desktop-mini-chat';
import {
  installDesktopNotifications,
  observeDesktopNotificationHost,
} from './desktop-notifications';
import { hasNativeConfirmation, NativeConfirmDialogHost, showNativeConfirm } from './confirm-dialog';
import { NativeActionSheetHost } from './native-action-menu';
import { installDesktopHostUpdateObserver, NativeClientUpdateNotice, requestClientUpdateCheck } from './settings-client-update';
import type { DesktopChatProps } from './desktop-chat';
import { DesktopAssistantsView } from './desktop-views';
import type { DesktopNewSessionWelcomeProps } from './desktop-new-session';
import { createLazyComponent } from './lazy-component';
import {
  createDesktopPanelMotion,
  DESKTOP_BTN_TRANSITION,
  DESKTOP_SPLIT_HANDLE_CLASS,
  DESKTOP_SPLIT_THUMB_CLASS,
  desktopConfigureDisclosureLayout,
  DesktopToastHost,
} from './desktop-motion';
import {
  DesktopOnboardingChooser,
  DesktopStartupSplash,
  isDesktopSplashPhase,
  resolveDesktopStartupStatus,
  type DesktopBootPhase,
  type DesktopStartupSplashAction,
} from './desktop-onboarding';
import {
  clearDesktopModHints,
  desktopShortcutsForWindow,
  desktopSessionSlotKey,
  emitDesktopShortcutCommand,
  ensureDesktopModifierMonitor,
  focusedDesktopTerminal,
  isDesktopTerminalFocused,
  readDesktopNavigableSessions,
  subscribeDesktopPrimaryModifier,
  subscribeDesktopShortcutCommand,
  type DesktopNavigableSession,
} from './desktop-shortcuts';
import { resolveDesktopAdjacentSession } from './desktop-sidebar-focus';
import { DesktopQuitShortcutHint } from './desktop-quit-shortcut-hint';
import { consumeDesktopSelectionShortcut } from './desktop-selection';
import {
  DESKTOP_SHORTCUT_ACTIONS,
  desktopShortcutOverrides,
  getEffectiveDesktopShortcutCombo,
  getEffectiveDesktopShortcutCombos,
  hydrateDesktopShortcutOverridesLocal,
  safeBindDesktopKeymap,
  shortcutComboToNshKeystroke,
  syncDesktopShortcutOverridesFromHost,
} from './desktop-shortcut-registry';
import { DesktopSidebar } from './desktop-sidebar';
import {
  createDesktopWindowState,
  DESKTOP_ZOOM_MAX,
  DESKTOP_ZOOM_MIN,
  DesktopWindowStateProvider,
  desktopCurrentDirectory,
  desktopHasOpenModal,
  desktopOpenAddConnection,
  desktopOpenAddProject,
  desktopOpenCommandPalette,
  desktopOpenFileDiff,
  desktopOpenNewSession,
  desktopOpenRightSidebar,
  desktopOpenSession,
  desktopOpenSettings,
  desktopOpenSetupTour,
  desktopOpenShortcutsHelp,
  desktopResetZoom,
  desktopRevalidateGitStatus,
  desktopState,
  desktopToggleContextPanel,
  desktopToggleSidebar,
  desktopZoomIn,
  desktopZoomOut,
  getDesktopWindowState,
  getFocusedDesktopWindowId,
  listDesktopWindowIds,
  persistDesktopWindowSession,
  runWithDesktopWindowState,
  setDesktopState,
  setDesktopWindowSessionRestoring,
  setFocusedDesktopWindowId,
  useDesktopWindowState,
  useDesktopWindowActions,
} from './desktop-state';
import { archiveDesktopSessions } from './desktop-session-mutations';
import { cycleDesktopTheme, DESKTOP_GEOMETRY, desktopPalette, desktopStageOpaqueColor } from './desktop-theme';
import { DesktopHeader, DesktopSessionHeading, DesktopRightPanelControls, DesktopTitlebarLeftControls, titleBarRightInset } from './desktop-titlebar';

const LazyDesktopChat = createLazyComponent<DesktopChatProps>(() =>
  import('./desktop-chat').then(m => m.DesktopChat),
);
const LazyDesktopNewSessionWelcome = createLazyComponent<DesktopNewSessionWelcomeProps>(() =>
  import('./desktop-new-session').then(m => m.DesktopNewSessionWelcome),
);
const LazyDesktopUsageView = createLazyComponent(() =>
  import('./desktop-usage').then(m => m.DesktopUsageView),
);
const LazyDesktopSchedulesView = createLazyComponent(() =>
  import('./desktop-schedules').then(m => m.DesktopSchedulesView),
);
const LazyDesktopSettingsWindow = createLazyComponent(() =>
  import('./desktop-settings-window').then(m => m.DesktopSettingsWindow),
);
const LazyDesktopCommandPalette = createLazyComponent<{ onOpenDraftMiniChat?: () => void }>(() =>
  import('./desktop-command-palette').then(m => m.DesktopCommandPalette),
);
const LazyDesktopShortcutsHelpDialog = createLazyComponent(() =>
  import('./desktop-command-palette').then(m => m.DesktopShortcutsHelpDialog),
);
const LazyDesktopAddProjectDialog = createLazyComponent(() =>
  import('./desktop-command-palette').then(m => m.DesktopAddProjectDialog),
);
const LazyDesktopConnectionSurface = createLazyComponent<{
  modal?: boolean;
  open?: () => boolean;
  onClose?: () => void;
}>(() => import('./desktop-command-palette').then(m => m.DesktopConnectionSurface));
const LazyDesktopSetupTour = createLazyComponent<{
  open?: () => boolean;
  firstRun?: boolean;
  onClose?: () => void;
  onStartChat?: (initialPrompt?: string) => void;
}>(() => import('./desktop-setup-tour').then(m => m.DesktopSetupTour));
const LazyDesktopWorkbench = createLazyComponent<{ onNewTerminal: () => void }>(() =>
  import('./desktop-workbench').then(m => m.DesktopWorkbench),
);

function menuShortcutFor(actionId: string): string | undefined {
  const combo = getEffectiveDesktopShortcutCombo(actionId);
  return shortcutComboToNshKeystroke(combo) ?? undefined;
}

function runInFocusedDesktopWindow(work: () => void) {
  const focusedId =
    (isDesktopAvailable ? focusedWindow()?.id : null) ??
    getFocusedDesktopWindowId() ??
    'main';
  const targetId = miniChatOwnerWindowId(focusedId) ??
    (focusedId.startsWith('gcode-setup-tour:') ? focusedId.slice('gcode-setup-tour:'.length) :
      focusedId === 'gcode-setup-tour' ? 'main' : focusedId);
  const winState = getDesktopWindowState(targetId);
  if (!winState) return;
  const connId =
    untracked(winState.boundConnectionId) ??
    untracked(app.connection)?.id ??
    null;
  const hostRuntime = connId ? desktopHostPool.getOrCreate(connId) : null;
  runWithDesktopWindowState(winState, () => runWithHostRuntime(hostRuntime, work));
}

const openNewWindowFromMenu = () => {
  openNewDesktopWindow();
};

const openNewSessionFromMenu = () => runInFocusedDesktopWindow(() => {
  if (!app.connection() || desktopHasOpenModal()) return;
  desktopOpenNewSession();
});

const openNewMiniChatFromMenu = () => runInFocusedDesktopWindow(() => {
  if (!app.connection() || desktopHasOpenModal()) return;
  const winState = useDesktopWindowState();
  const projects = app.projects();
  const directory = desktopCurrentDirectory(projects);
  const activeProject =
    projects.find(item => item.id === (desktopState.activeProjectId() ?? app.activeProjectId())) ?? null;
  openDesktopMiniChatWindow(
    {
      mode: 'draft',
      directory: directory || activeProject?.path || '',
      projectId: activeProject?.id ?? null,
      ownerWindowId: winState.windowId,
    },
    { renderZoomViewport: DesktopZoomViewport },
  );
});

const dockMenuActions: Record<string, () => void> = {
  'new-window': openNewWindowFromMenu,
  'new-session': () => {
    focusAnyOpenDesktopWindow();
    openNewSessionFromMenu();
  },
  'new-mini-chat': openNewMiniChatFromMenu,
};

function buildDesktopMenus(
  deferCommand: (cmd: Parameters<typeof emitDesktopShortcutCommand>[0]) => void,
): { label: string; submenu: MenuItem[] }[] {
  const mac = platform.os === 'macos';
  return [
    {
      label: t('layout.rightSidebar.files'),
      submenu: [
        {
          label: t('desktopHostSwitcher.actions.openInNewWindow'),
          shortcut: menuShortcutFor('new_window'),
          onSelect: openNewWindowFromMenu,
        },
        { type: 'separator' },
        {
          label: t('sessions.sidebar.header.actions.newSession'),
          shortcut: menuShortcutFor('new_chat'),
          onSelect: openNewSessionFromMenu,
        },
        {
          label: t('helpDialog.item.createNewWorktreeDraft'),
          shortcut: menuShortcutFor('new_chat_worktree'),
          onSelect: () => {
            runInFocusedDesktopWindow(() => {
              if (!app.connection() || desktopHasOpenModal()) return;
              desktopOpenNewSession();
              deferCommand('open-draft-branch-picker');
            });
          },
        },
        {
          label: t('settings.gcode.keyboardShortcuts.action.new_mini_chat.label'),
          shortcut: menuShortcutFor('new_mini_chat'),
          onSelect: openNewMiniChatFromMenu,
        },
        {
          label: t('sessions.sidebar.header.actions.addProject'),
          onSelect: () => {
            runInFocusedDesktopWindow(() => desktopOpenAddProject());
          },
        },
        { type: 'separator' },
        {
          label: t('sessions.sidebar.footer.actions.settings'),
          shortcut: menuShortcutFor('open_settings'),
          onSelect: () => {
            runInFocusedDesktopWindow(() => desktopOpenSettings());
          },
        },
        ...(mac
          ? []
          : [
              { type: 'separator' } as const,
              { role: 'quit', label: t('header.windowControls.close') } as const,
            ]),
      ],
    },
    {
      label: t('mobile.instances.edit'),
      submenu: [
        { role: 'undo' },
        { role: 'redo' },
        { type: 'separator' },
        { role: 'cut' },
        { role: 'copy' },
        { role: 'paste' },
        { role: 'selectAll' },
      ],
    },
    {
      label: t('helpDialog.section.interface'),
      submenu: [
        {
          label: t('helpDialog.item.openCommandPalette'),
          shortcut: menuShortcutFor('open_command_palette'),
          onSelect: () => runInFocusedDesktopWindow(() => desktopOpenCommandPalette()),
        },
        {
          label: t('helpDialog.title'),
          shortcut: menuShortcutFor('open_help'),
          onSelect: () => runInFocusedDesktopWindow(() => desktopOpenShortcutsHelp()),
        },
        {
          label: t('tour.open'),
          onSelect: () => {
            runInFocusedDesktopWindow(() => {
              if (!app.connection()) return;
              desktopOpenSetupTour(true);
            });
          },
        },
        { type: 'separator' },
        {
          label: t('helpDialog.item.toggleSessionSidebar'),
          shortcut: menuShortcutFor('toggle_sidebar'),
          onSelect: () => runInFocusedDesktopWindow(() => desktopToggleSidebar()),
        },
        {
          label: t('helpDialog.item.toggleRightSidebar'),
          shortcut: menuShortcutFor('toggle_right_sidebar'),
          onSelect: () => runInFocusedDesktopWindow(() => desktopToggleContextPanel()),
        },
        {
          label: t('header.actions.toggleTerminalPanel'),
          shortcut: menuShortcutFor('toggle_terminal'),
          onSelect: () => deferCommand('toggle-terminal'),
        },
        { type: 'separator' },
        {
          label: t('helpDialog.item.cycleTheme'),
          shortcut: menuShortcutFor('cycle_theme'),
          onSelect: () => runInFocusedDesktopWindow(() => cycleDesktopTheme()),
        },
        { type: 'separator' },
        {
          label: t('helpDialog.item.zoomIn'),
          shortcut: menuShortcutFor('zoom_in'),
          onSelect: () => runInFocusedDesktopWindow(() => desktopZoomIn()),
        },
        {
          label: t('helpDialog.item.zoomOut'),
          shortcut: menuShortcutFor('zoom_out'),
          onSelect: () => runInFocusedDesktopWindow(() => desktopZoomOut()),
        },
        {
          label: t('helpDialog.item.zoomReset'),
          shortcut: menuShortcutFor('zoom_reset'),
          onSelect: () => runInFocusedDesktopWindow(() => desktopResetZoom()),
        },
        { type: 'separator' },
        { role: 'toggleFullScreen' },
      ],
    },
    {
      label: t('header.windowControls.groupAria'),
      submenu: [
        { role: 'minimize' },
        { role: 'zoom' },
        { type: 'separator' },
        { role: 'close' },
      ],
    },
  ];
}

function connectionScopeKey(conn: Connection): string {
  return `${conn.id}:${conn.url}:${conn.authorizationID ?? ''}`;
}

/** Per-connection ScopeLane owner for host-fenced desktop requests, shortcut sync, and startup index sync. */
function DesktopHostScopeBridge(props: {
  onAttach: (lane: ScopeLaneController) => void;
  onDetach: (lane: ScopeLaneController) => void;
}) {
  const { desktopHasOpenModal, desktopState } = useDesktopWindowActions();
  const hostWin = isDesktopAvailable ? currentWindow() : null;
  const scopeLane = createScopeLane({ requireLifecycleActive: false });
  const protection = createRetentionProtection();
  effect(() => {
    const lane = scopeLane.lane(), chat = desktopState.activeChat();
    const ids = new Set(chat?.kind === 'session' ? [chat.id] : []);
    untracked(() => protection.update(lane, ids));
  });
  cleanup(() => protection.dispose());
  props.onAttach(scopeLane);
  cleanup(() => props.onDetach(scopeLane));

  // Sync user shortcutOverrides from Host `/api/config/settings` once connected
  let lastShortcutSyncGeneration = -1;
  effect(() => {
    const lane = scopeLane.lane();
    if (!lane || lane.generation === lastShortcutSyncGeneration) return;
    lastShortcutSyncGeneration = lane.generation;
    untracked(() => {
      void syncDesktopShortcutOverridesFromHost();
    });
  });

  let setupTourCheckedScope = '';
  const tourBlocked = () => desktopHasOpenModal() || desktopState.firstRunTourActive() || desktopState.setupTourOpen();
  effect(() => {
    const lane = scopeLane.lane();
    const projectsStatus = app.notificationCatalog().domains.projects;
    const conn = app.connection();
    if (!lane || !conn || projectsStatus !== 'complete') return;
    // Windows local setup already completed in the one-click chooser. Keep the tour available from the menu.
    if (platform.os === 'windows' && conn.id === 'local') return;
    const scopeId = `${conn.id}:${conn.url}`;
    if (setupTourCheckedScope === scopeId) return;
    setupTourCheckedScope = scopeId;
    const projectCount = untracked(app.projects).length;
    if (projectCount > 0 || untracked(tourBlocked)) return;
    void import('./desktop-setup-tour')
      .then(async m => {
        const saved = await m.readDesktopSetupTourProgress(scopeId);
        if (!lane.current() || untracked(app.projects).length > 0 || untracked(tourBlocked)) return;
        if (m.shouldAutoOpenDesktopSetupTour({
          connected: true,
          projectsLoaded: true,
          projectCount: untracked(app.projects).length,
          dismissed: saved.dismissed,
        })) {
          desktopState.firstRunTourActive.set(true);
          if (hostWin) {
            hostWin.setBounds({ size: { width: 680, height: 588 }, animated: true });
            hostWin.center();
          }
        }
      })
      .catch(() => {});
  });

  // Trigger a single non-blocking startup session-index sync per connection epoch when fresh server has 0 sessions
  let startupSyncGeneration = -1;
  effect(() => {
    const lane = scopeLane.lane();
    const sessionsStatus = app.notificationCatalog().domains.sessions;
    const sessionCount = app.sessions().length;
    if (!lane || sessionsStatus !== 'complete' || sessionCount > 0) return;
    if (startupSyncGeneration === lane.generation) return;
    startupSyncGeneration = lane.generation;
    untracked(() => {
      void lane
        .request('/api/gcode/session-index/sync', 'POST', { startup: true })
        .then(() => {
          if (!lane.current()) return;
          void run(refresh);
        })
        .catch(() => {
          // Non-blocking startup sync; manual refresh remains available.
        });
    });
  });

  return <></>;
}

function DesktopZoomViewport(props: {
  testID?: string;
  backgroundColor?: () => string;
  flexDirection?: 'row' | 'column';
  children?: JSX.Element;
}) {
  const { desktopState } = useDesktopWindowActions();
  const viewport = signal({ width: 0, height: 0 });
  let scrollRef: ScrollRef | null = null;

  effect(() => {
    desktopState.zoomFactor();
    scrollRef?.scrollTo({ x: 0, y: 0, animated: false });
  });

  const contentStyle = () => {
    const z = desktopState.zoomFactor();
    const vp = viewport();
    const bg = props.backgroundColor?.();
    return {
      ...(vp.width > 0 && vp.height > 0
        ? { width: vp.width / z, height: vp.height / z }
        : { flex: 1, width: '100%' as const, height: '100%' as const }),
      position: 'relative' as const,
      ...(props.flexDirection ? { flexDirection: props.flexDirection } : {}),
      ...(bg ? { backgroundColor: bg } : {}),
    };
  };

  return (
    <Scroll
      ref={node => {
        scrollRef = node;
      }}
      onLayout={e => {
        const { width, height } = e.bounds.size;
        if (width > 0 && height > 0) {
          const prev = untracked(viewport);
          if (prev.width !== width || prev.height !== height) {
            viewport.set({ width, height });
          }
        }
      }}
      minimumZoomScale={DESKTOP_ZOOM_MIN}
      maximumZoomScale={DESKTOP_ZOOM_MAX}
      zoomScale={desktopState.zoomFactor()}
      zoomable={false}
      scrollable={false}
      bounces={false}
      bouncesZoom={false}
      scrollbar={false}
      centerContent={false}
      style={{
        flex: 1,
        width: '100%',
        height: '100%',
        ...(props.backgroundColor ? { backgroundColor: props.backgroundColor() } : {}),
      }}
    >
      <View testID={props.testID} class={desktopPalette().dark ? 'group/gcode-window-dark' : 'group/gcode-window-light'} style={contentStyle()}>
        {props.children}
      </View>
    </Scroll>
  );
}

async function confirmWindowFileDiscard(windowId: string, count: number) {
  const ref = getDesktopWindowRef(windowId);
  if (!ref || hasNativeConfirmation()) return false;
  ref.show();
  ref.focus();
  const result = await showNativeConfirm({
    windowId,
    title: t('filesView.unsaved.title'),
    description: t('filesView.unsaved.closeWindow', { count }),
    actions: [
      { id: 'cancel', label: t('settings.common.actions.cancel'), role: 'cancel' },
      { id: 'discard', label: t('filesView.unsaved.discard'), role: 'destructive' },
    ],
  });
  return result.action === 'discard';
}

function GCodeDesktopShell(props: {
  windowId: string;
  isPrimaryWindow: boolean;
}) {
  const {
    desktopClearNavPreviewChat,
    desktopCloseActiveContextPanelTab,
    desktopSelectContextTab,
    desktopCurrentDirectory,
    desktopDismissToast,
    desktopHasOpenModal,
    desktopOpenAddConnection,
    desktopOpenCommandPalette,
    desktopOpenContextTab,
    desktopOpenFileDiff,
    desktopOpenMainTab,
    desktopOpenNewSession,
    desktopOpenRightSidebar,
    desktopOpenSession,
    desktopOpenSettings,
    desktopOpenShortcutsHelp,
    desktopRequestComposerFocus,
    desktopResetForHostSwitch,
    desktopResetZoom,
    desktopSetNavPreviewChat,
    desktopState,
    desktopToggleBrowserTab,
    desktopToggleContextPanel,
    desktopToggleSidebar,
    desktopZoomIn,
    desktopZoomOut,
    hydrateDesktopLayout,
    isDesktopLayoutHydrating,
    schedulePersistDesktopLayout,
    setDesktopState,
  } = useDesktopWindowActions();
  const p = () => desktopPalette();
  const winState = useDesktopWindowState();
  const appearance = nativeAppearance.desktop?.();
  appearance?.mount();
  const activeChatKey = computed(() => {
    const chat = desktopState.activeChat();
    return chat ? desktopChatSessionKey(chat) : '';
  });
  // Bounded warm LRU pool of recently visited DesktopChat views (max 3 per window).
  // Warm hits toggle `display` without remounting native List/viewport state, while
  // inactive entries pause SSE streams, polling, queries, and shortcuts via `active`.
  const retainedChats = signal<DesktopRetainedChatPoolState>(
    untracked(() => {
      const chat = desktopState.activeChat();
      if (!chat) return EMPTY_DESKTOP_RETAINED_CHAT_POOL;
      return reconcileDesktopRetainedChats(EMPTY_DESKTOP_RETAINED_CHAT_POOL, {
        sessionKey: desktopChatSessionKey(chat),
        target: chat,
      });
    }),
  );
  const drop = desktopDrop(winState);
  type Split = { session?: Session; terminal?: string; edge?: Edge; ratio: number };
  const pairs = signal(new Map<string, Split>());
  const draftDirectory = () => normalizePath(desktopCurrentDirectory(app.projects()));
  const sessionKey = (session: Session) => JSON.stringify([winState.boundConnectionId(),
    desktopChatSessionKey({ ...session, kind: 'session' })]);
  const ownerKey = () => JSON.stringify([winState.boundConnectionId(), activeChatKey() || 'draft:' + draftDirectory()]);
  const split = computed(() => pairs().get(ownerKey()));
  function setSplit(next: Split | null) {
    const all = new Map(pairs());
    if (next) {
      for (const [key, pair] of all) {
        if (next.session && (pair.session?.id === next.session.id ||
          key === sessionKey(next.session))) all.delete(key);
        if (next.terminal && pair.terminal === next.terminal) all.delete(key);
      }
      all.set(ownerKey(), next);
    } else all.delete(ownerKey());
    if (all.size > 60) all.delete(all.keys().next().value!);
    pairs.set(all);
  }
  drop.adoptDraft = session => {
    const draft = split();
    if (!draft || desktopState.activeChat()) return;
    const all = new Map(pairs());
    all.delete(ownerKey());
    all.set(sessionKey(session), draft);
    pairs.set(all);
  };
  const canSplit = (row: Session) => {
    const owner = desktopState.activeChat();
    if (!owner) return !row.parentID && !row.archivedAt && !row.settledAt && !!row.directory && normalizePath(row.directory) === draftDirectory();
    const project = app.sessions().find(session => session.id === owner?.id)?.projectID;
    return canSplitDesktopSession(owner, project, row);
  };
  const splitTarget = computed(() => {
    const session = split()?.session;
    if (!session) return null;
    const row = app.sessions().find(item => item.id === session.id);
    if (!row || row.directory !== session.directory || !canSplit(row)) return null;
    return { ...row, kind: 'session' as const };
  });
  const splitTerminal = computed(() => {
    const id = split()?.terminal;
    return id ? desktopState.contextTabs().find(tab => tab.kind === 'terminal' && tab.id === id) : undefined;
  });
  effect(() => drop.docked.set(splitTerminal()?.id ?? ''));
  drop.returnTerminal = () => { if (splitTerminal()) setSplit(null); };
  const hasSplit = () => !!splitTarget() || !!splitTerminal();
  const reversed = () => split()?.edge === 'left' || split()?.edge === 'top';
  const paneSize = signal({ width: 0, height: 0 });
  drop.openGrouped = id => {
    if (!pairs().size) return false;
    const row = app.sessions().find(s => s.id === id);
    if (!row) return false;
    if (splitTarget()?.id === id) {
      desktopRequestComposerFocus(desktopChatSessionKey({ ...row, kind: 'session' }));
      return true;
    }
    const key = [...pairs()].find(([, pair]) => pair.session?.id === id)?.[0];
    if (!key) return false;
    const owner = app.sessions().find(session => key === sessionKey(session) &&
      canSplitDesktopSession({ ...session, kind: 'session' }, session.projectID, row));
    if (!owner) return false;
    if (desktopState.activeChat()?.id !== owner.id) desktopOpenSession(owner, { focusComposer: false });
    desktopRequestComposerFocus(desktopChatSessionKey({ ...row, kind: 'session' }));
    return true;
  };
  drop.allowed = (payload, zone) => {
    if (isExclusive() || desktopHasOpenModal() || !showPrimaryChat()) return false;
    if (payload.kind === 'pane') return hasSplit() && (zone.edge !== 'center' || payload.pane !== zone.pane);
    if (payload.kind === 'terminal') return desktopState.contextTabs().some(tab => tab.id === payload.id && tab.kind === 'terminal');
    const target = zone.pane === 'side' ? splitTarget() : desktopState.activeChat();
    if (zone.pane === 'side' && !target) return false;
    if (payload.kind === 'file') return drop.composers.has(target?.id ?? '');
    const row = payload.session;
    if (zone.edge === 'center') {
      return target?.id !== row.id && drop.composers.has(target?.id ?? '') &&
        (target ? canSplitDesktopSession(target, app.sessions().find(s => s.id === target.id)?.projectID, row) :
          canSplit(row));
    }
    return canSplit(row);
  };
  drop.commit = (payload, zone) => {
    if (!drop.allowed(payload, zone)) return;
    const { edge, pane } = zone;
    if (payload.kind === 'pane') {
      const pair = split();
      if (!pair) return;
      const current = pair.edge ?? (stackedChats() ? 'bottom' : 'right');
      setSplit({ ...pair, edge: edge === 'center' ? opposite[current] : payload.pane === 'main' ? opposite[edge] : edge });
    } else if (payload.kind === 'terminal') {
      if (edge === 'center') return;
      setSplit({ terminal: payload.id, edge, ratio: .5 });
      desktopState.contextPanelExpanded.set(false);
      desktopState.contextPanelOpen.set(false);
    } else if (payload.kind === 'session' && edge !== 'center') {
      setSplit({ session: payload.session, edge, ratio: .5 });
    } else {
      const id = (pane === 'side' ? splitTarget() : desktopState.activeChat())?.id ?? '';
      const insert = drop.composers.get(id);
      const ok = payload.kind === 'session'
        ? insert?.({ kind: 'session', value: payload.session.id, label: payload.session.title || payload.session.id, directory: payload.session.directory })
        : insert?.({ kind: 'file', value: payload.path, label: payload.name, directory: payload.directory });
      if (!ok) winState.showToast(t('chat.chatInput.toast.attachFileFailed'), 'error');
    }
  };
  const retainedChatEntries = computed(() => {
    const side = splitTarget();
    return side ? retainedChats().rendered.filter(entry => entry.sessionKey !== desktopChatSessionKey(side)) : retainedChats().rendered;
  });
  const sessionTransitionToken = signal(0);
  let previousSessionStageKey = untracked(() => activeChatKey() || 'draft');

  // Keep active local session target in sync when `session.moved` relocates it to a new worktree/directory.
  effect(() => {
    const sessions = app.sessions();
    const chat = desktopState.activeChat();
    if (!chat || chat.kind !== 'session') return;
    const match = sessions.find(session => session.id === chat.id);
    if (!match?.directory) return;
    const nextDir = normalizePath(match.directory);
    const prevDir = normalizePath(chat.directory);
    if (!nextDir || nextDir === prevDir) return;
    untracked(() => {
      const latest = desktopState.activeChat();
      if (!latest || latest.kind !== 'session' || latest.id !== chat.id) return;
      if (normalizePath(latest.directory) === nextDir) return;
      setDesktopState({
        activeChat: {
          ...latest,
          directory: match.directory,
          ...(match.title ? { title: match.title } : {}),
        },
        lastSessionDirectory: match.directory,
      });
      schedulePersistDesktopLayout();
    });
  });

  effect(() => {
    const chat = desktopState.activeChat();
    const nextEntry: DesktopRetainedChatEntry | null = chat
      ? {
          sessionKey: desktopChatSessionKey(chat),
          target: chat,
        }
      : null;
    const nextStageKey = nextEntry?.sessionKey ?? 'draft';
    untracked(() => {
      if (nextStageKey !== previousSessionStageKey) {
        previousSessionStageKey = nextStageKey;
        if (!isDesktopLayoutHydrating()) {
          sessionTransitionToken.set(sessionTransitionToken() + 1);
        }
      }
      const prevPool = retainedChats();
      const nextPool = reconcileDesktopRetainedChats(
        prevPool,
        nextEntry,
        DESKTOP_RETAINED_CHAT_MAX_ENTRIES,
      );
      if (nextPool !== prevPool) retainedChats.set(nextPool);
    });
  });
  const [shell, setShell] = createStore({
    liveTitleOverride: null as { key: string; title: string } | null,
    workbenchMounted: untracked(() => desktopState.contextPanelOpen()),
    settingsMounted: untracked(() => desktopState.settingsOpen()),
    paletteMounted: untracked(() => desktopState.commandPaletteOpen()),
    shortcutsMounted: untracked(() => desktopState.shortcutsHelpOpen()),
    addProjectMounted: untracked(() => desktopState.addProjectDialogOpen()),
    addConnectionMounted: untracked(() => desktopState.addConnectionDialogOpen()),
    setupTourMounted: untracked(() => desktopState.setupTourOpen()),
  });
  const liveTitle = computed(() => {
    const preview = desktopState.navPreviewChat();
    if (preview) return preview.title ?? '';
    const key = activeChatKey();
    const override = shell.liveTitleOverride();
    if (key && override && override.key === key && override.title) {
      return override.title;
    }
    return desktopState.activeChat()?.title ?? '';
  });
  effect(() => {
    if (desktopState.contextPanelOpen()) {
      untracked(() => { if (!shell.workbenchMounted()) setShell('workbenchMounted', true); });
    }
    if (desktopState.settingsOpen()) {
      untracked(() => { if (!shell.settingsMounted()) setShell('settingsMounted', true); });
    }
    if (desktopState.commandPaletteOpen()) {
      untracked(() => { if (!shell.paletteMounted()) setShell('paletteMounted', true); });
    }
    if (desktopState.shortcutsHelpOpen()) {
      untracked(() => { if (!shell.shortcutsMounted()) setShell('shortcutsMounted', true); });
    }
    if (desktopState.addProjectDialogOpen()) {
      untracked(() => { if (!shell.addProjectMounted()) setShell('addProjectMounted', true); });
    }
    if (desktopState.addConnectionDialogOpen()) {
      untracked(() => { if (!shell.addConnectionMounted()) setShell('addConnectionMounted', true); });
    }
    if (desktopState.setupTourOpen()) {
      untracked(() => { if (!shell.setupTourMounted()) setShell('setupTourMounted', true); });
    }
  });

  const isAlive = createActive(() => true, false);
  createRuntimeEvent({ events: ['gcode:session-index-changed'], active: isAlive }, events => {
    for (const event of events) {
      if (event.key !== 'global' || event.body.deleted !== true) continue;
      const pool = untracked(retainedChats);
      const entry = pool.rendered.find(({ target }) => target.kind === 'session' && target.id === event.body.sessionID && target.directory === event.body.directory);
      if (!entry) continue;
      if (untracked(activeChatKey) === entry.sessionKey) desktopOpenNewSession(event.body.worktree === 'removed' ? null : undefined);
      retainedChats.set({
        rendered: pool.rendered.filter(item => item !== entry),
        lruKeys: pool.lruKeys.filter(key => key !== entry.sessionKey),
      });
      void invalidateSessionHistoryCache(entry.target);
    }
  });
  const bootTimeoutTimer = createTimeout();
  const remoteStartupTimer = createTimeout();
  const deferredCommandTimer = createTimeout();
  const { desktopLeaderKey, desktopShortcutCaptureActive } = desktopShortcutsForWindow(winState);
  cleanup(() => desktopLeaderKey.clear());
  const deferShortcutCommand = (cmd: Parameters<typeof emitDesktopShortcutCommand>[0]) => {
    deferredCommandTimer.schedule(() => emitDesktopShortcutCommand(cmd, props.windowId), 0);
  };

  const requestWindowClose = () =>
    requestDesktopWindowClose(winState, confirmWindowFileDiscard, platform.os === 'windows' ? 'hide' : 'close');

  // Configure hidden custom titlebar on native desktop window (48px matching Electron)
  const hostWin = isDesktopAvailable ? currentWindow() : null;
  if (hostWin) {
    const win = hostWin;
    registerDesktopWindowRef(props.windowId, win);
    win.set({ closeOnPress: false });
    cleanup(win.on('closePress', () => { void requestWindowClose(); }));
    // The implicit first window has no <Window onOpenChange> callback.
    if (props.isPrimaryWindow) {
      cleanup(win.on('close', () => closeDesktopMainWindow(props.windowId, winState)));
    }
    cleanup(() => {
      cancelDesktopQuitShortcut(props.windowId);
      if (getDesktopWindowRef(props.windowId) === win) registerDesktopWindowRef(props.windowId, null);
    });
    cleanup(
      win.on('focusChange', e => {
        const focused = Boolean(e.focused);
        const target = getDesktopWindowState(props.windowId);
        const wasFocused = target ? untracked(target.windowFocused) : false;
        target?.windowFocused.set(focused);
        if (focused) {
          setFocusedDesktopWindowId(props.windowId);
          if (!wasFocused) desktopRevalidateGitStatus(props.windowId);
        } else {
          desktopLeaderKey.clear();
          cancelDesktopQuitShortcut(props.windowId);
        }
      }),
    );
    cleanup(
      win.on('boundsChange', () => {
        syncDesktopWindowPlacement(props.windowId, win);
        void persistDesktopWindowSession();
      }),
    );
    effect(() => {
      const z = desktopState.zoomFactor();
      const headerHeight = Math.max(28, Math.round(DESKTOP_GEOMETRY.headerHeight * z));
      const conn = app.connection();
      const brandTitle = host.params.devMode === true ? 'GCode Dev' : 'GCode';
      const windowTitle =
        conn && conn.id !== 'local' && conn.label ? `${brandTitle} — ${conn.label}` : brandTitle;
      win.set({
        title: windowTitle,
        ...(platform.os === 'macos' ? { backdrop: 'sidebar' as const } : {}),
        titleBar: {
          style: 'hidden',
          height: headerHeight,
          controlsOffset: platform.os === 'macos' ? { x: 16, y: Math.max(8, Math.round(headerHeight / 2 - 7)) } : null,
        },
      });
    });
  }

  const REMOTE_STARTUP_TIMEOUT_MS = 12_000;
  const LOCAL_SYNC_WAIT_MS = 2_500;
  const [boot, setBoot] = createStore({
    phase: 'booting' as DesktopBootPhase,
    error: '',
    remoteLabel: '',
  });
  let bootAttempt = 0;
  let localServerUnavailable = false;
  let manualServerPicker = false;
  let localFallbackAttempted = false;
  let activeHostLane: ScopeLaneController | null = null;
  cleanup(() => {
    bootAttempt++;
    activeHostLane = null;
  });

  const isBootCurrent = (attempt: number) => untracked(isAlive) && attempt === bootAttempt;
  const isBootConnected = (connectionId: string) => {
    const current = useHostRuntime();
    const target = current?.connectionId === connectionId ? current : desktopHostPool.get(connectionId);
    return target?.connection()?.id === connectionId &&
      (target.online() || target.everConnectedForHost() || target.authExpired() || target.relayAuthFailed());
  };

  function raceBootTimeout(work: Promise<unknown>, timeoutMs: number) {
    return new Promise<void>((resolve, reject) => {
      let settled = false;
      bootTimeoutTimer.schedule(() => {
        if (settled) return;
        settled = true;
        resolve();
      }, timeoutMs);
      work.then(
        () => {
          bootTimeoutTimer.clear();
          if (settled) return;
          settled = true;
          resolve();
        },
        err => {
          bootTimeoutTimer.clear();
          if (settled) return;
          settled = true;
          reject(err);
        },
      );
    });
  }

  async function connectRemoteStartup(conn: Pick<Connection, 'id' | 'label'>) {
    if (!untracked(isAlive)) return;
    const attempt = ++bootAttempt;
    remoteStartupTimer.clear();
    setBoot({
      remoteLabel: conn.label?.trim() || '',
      error: '',
      phase: 'connecting-remote',
    });
    if (isBootConnected(conn.id)) {
      setBoot({ phase: 'ready' });
      return;
    }
    // A refresh can finish before the target gets its lease or recovers its transport.
    remoteStartupTimer.schedule(() => {
      if (!isBootCurrent(attempt) || untracked(boot.phase) !== 'connecting-remote') return;
      setBoot({ phase: isBootConnected(conn.id) ? 'ready' : 'remote-error' });
    }, REMOTE_STARTUP_TIMEOUT_MS);
    void desktopHostPool.get(conn.id)?.refresh().catch(() => {});
  }

  async function ensureLocalServerReady(forceSelect = false) {
    if (!untracked(isAlive)) return;
    manualServerPicker = false;
    const attempt = ++bootAttempt;
    setBoot({ remoteLabel: '', error: '', phase: 'starting-local' });
    try {
      const selectInNative = forceSelect && props.isPrimaryWindow;
      await native('desktop.localServer.ensure', {
        select: selectInNative,
      }, { timeout: 0 });
      if (!isBootCurrent(attempt)) return;
      await loadConnections({ forceReconnect: selectInNative });
      const snapshot = await syncHostPoolFromNative();
      if (!isBootCurrent(attempt)) return;
      if (!snapshot?.connections.some(c => c.id === 'local')) {
        throw new Error('local_connection_unavailable');
      }
      localServerUnavailable = false;
      if (forceSelect || !untracked(winState.boundConnectionId)) {
        winState.boundConnectionId.set('local');
      }
      const initialRefresh: Promise<unknown> = refresh().catch(() => {});

      if (
        !app.online() &&
        !app.everConnectedForHost() &&
        app.projects().length === 0 &&
        app.sessions().length === 0
      ) {
        setBoot('phase', 'syncing');
        await raceBootTimeout(initialRefresh, LOCAL_SYNC_WAIT_MS).catch(() => {});
        if (!isBootCurrent(attempt)) return;
      }
      setBoot('phase', 'ready');
    } catch (err) {
      if (!isBootCurrent(attempt)) return;
      const msg = err instanceof Error ? err.message : String(err);
      if (msg === 'local_server_disabled') {
        localServerUnavailable = true;
        setBoot('phase', 'ready');
        return;
      }
      setBoot({ error: msg, phase: 'local-error' });
    }
  }

  // Bootstrap layout persistence, language, connections, and managed local GCode server
  const initializeDesktop = async () => {
    if (!props.isPrimaryWindow) {
      await Promise.all([
        winState.hydrateLayout(),
        untracked(deviceChatPreferences) === null
          ? deviceChatPreferenceStore.load().catch(() => null)
          : Promise.resolve(null),
      ]);
      if (!untracked(isAlive)) return;
      const boundId = untracked(winState.boundConnectionId);
      if (boundId === 'local' && !untracked(app.connections).some(conn => conn.id === 'local')) {
        await ensureLocalServerReady();
        return;
      }
      if (boundId && boundId !== 'local') {
        const boundConn = untracked(app.connections).find(c => c.id === boundId);
        if (boundConn) {
          await connectRemoteStartup(boundConn);
          return;
        }
      }
      setBoot('phase', 'ready');
      return;
    }

    const [savedLanguage] = await Promise.all([
      Storage.getItem('language'),
      hydrateDesktopLayout(),
      hydrateDesktopShortcutOverridesLocal(),
      deviceChatPreferenceStore.load().catch(() => null),
    ]);
    language.set(savedLanguage || 'system');
    await loadConnections();
    await syncHostPoolFromNative();
    if (!untracked(isAlive)) return;

    await restoreDesktopWindowSessionOnStartup({
      ensureLocalReady: ensureLocalServerReady,
      connectRemotePrimary: connectRemoteStartup,
    });
  };
  void run(initializeDesktop, { retry: initializeDesktop, current: () => true });
  effect(() => winState.setState('deepLinkReady', boot.phase() === 'ready'));

  // Persist multi-window session whenever this window's route or bound connection changes
  effect(() => {
    winState.boundConnectionId();
    desktopState.activeMainTab();
    desktopState.activeChat();
    if (boot.phase() !== 'ready') return;
    untracked(() => {
      void persistDesktopWindowSession();
    });
  });

  // Transition out of connecting/remote-error state as soon as the window's bound host becomes online
  effect(() => {
    const phase = boot.phase();
    if (phase !== 'connecting-remote' && phase !== 'remote-error') return;
    const boundId = winState.boundConnectionId();
    if (boundId && boundId !== 'local' && isBootConnected(boundId)) {
      remoteStartupTimer.clear();
      setBoot({ error: '', phase: 'ready' });
    }
  });
  let wasLifecycleActive = untracked(() => lifecycle() === 'active');
  effect(() => {
    const active = lifecycle() === 'active';
    const resumed = !wasLifecycleActive && active;
    wasLifecycleActive = active;
    if (!active) {
      clearDesktopModHints();
      desktopLeaderKey.clear();
      void flushAllDrafts().catch(() => {});
      return;
    }
    if (resumed && untracked(winState.windowFocused)) {
      desktopRevalidateGitStatus(props.windowId);
    }
    if (desktopHasOpenModal() || desktopState.activeMainTab() !== 'chat') {
      desktopLeaderKey.clear();
    }
  });

  const toggleServicesTab = (tab: 'instance') => {
    if (desktopState.activeMainTab() !== 'chat') {
      desktopOpenMainTab('chat');
    }
    if (desktopState.servicesMenuOpen() && desktopState.servicesTab() === tab) {
      setDesktopState('servicesMenuOpen', false);
    } else {
      setDesktopState({ servicesTab: tab, servicesMenuOpen: true });
    }
  };

  const sidebarTerminals = () => desktopState.contextTabs().filter(tab => tab.kind === 'terminal');
  const activeSidebarTerminal = () => desktopState.contextPanelOpen()
    && sidebarTerminals().some(tab => tab.id === desktopState.activeContextTabId());
  const openNewTerminal = () => {
    const terminals = sidebarTerminals();
    const label = t('layout.mainTab.terminal');
    let number = terminals.length + 1;
    while (terminals.some(tab => tab.title === label + ' ' + number)) number++;
    desktopOpenContextTab({
      id: 'terminal:' + generateId(),
      kind: 'terminal',
      title: label + ' ' + number,
      directory: desktopCurrentDirectory(app.projects()),
    });
  };
  const toggleTerminal = () => {
    if (splitTerminal()) { drop.returnTerminal(); desktopState.contextPanelOpen.set(true); return; }
    const existing = sidebarTerminals().at(-1);
    if (!existing) return openNewTerminal();
    if (activeSidebarTerminal() && desktopState.activeMainTab() === 'chat') return desktopToggleContextPanel();
    const active = sidebarTerminals().find(tab => tab.id === desktopState.activeContextTabId());
    desktopOpenContextTab(active ?? existing);
  };

  cleanup(
    subscribeDesktopShortcutCommand((cmd, targetWindowId) => {
      if (targetWindowId && targetWindowId !== props.windowId) return;
      if (cmd === 'toggle-terminal') return toggleTerminal();
      if (cmd !== 'toggle-services-menu') return;
      if (!app.connection() || desktopHasOpenModal()) return;
      toggleServicesTab('instance');
    }),
  );

  const isInChatOrNewSession = () =>
    !!app.connection() && desktopState.activeMainTab() === 'chat' && !desktopHasOpenModal();
  const isOnNewSessionDraft = () =>
    desktopState.activeMainTab() === 'chat' && desktopState.activeChat() === null;

  const DESKTOP_SESSION_STEP_RAPID_WINDOW_MS = 380;
  const DESKTOP_SESSION_STEP_COMMIT_DELAY_MS = 140;
  let lastSessionStepAt = 0;
  let pendingStepTarget: DesktopNavigableSession | null = null;
  let pendingStepTimer: ReturnType<typeof setTimeout> | undefined;

  const cancelPendingSessionStep = () => {
    if (pendingStepTimer !== undefined) {
      clearTimeout(pendingStepTimer);
      pendingStepTimer = undefined;
    }
    pendingStepTarget = null;
    desktopClearNavPreviewChat();
  };

  const flushPendingSessionStep = () => {
    if (pendingStepTimer !== undefined) {
      clearTimeout(pendingStepTimer);
      pendingStepTimer = undefined;
    }
    const target = pendingStepTarget;
    pendingStepTarget = null;
    if (!target) {
      desktopClearNavPreviewChat();
      return;
    }
    if (!app.connection() || desktopHasOpenModal()) {
      desktopClearNavPreviewChat();
      return;
    }
    const active = untracked(desktopState.activeChat);
    const sameActive =
      untracked(desktopState.activeMainTab) === 'chat' &&
      active?.kind === 'session' &&
      desktopSessionSlotKey(active) === desktopSessionSlotKey(target);
    if (sameActive) {
      desktopClearNavPreviewChat();
      return;
    }
    desktopOpenSession(target);
  };

  cleanup(
    subscribeDesktopPrimaryModifier(held => {
      if (!held && pendingStepTarget) {
        runWithDesktopWindowState(props.windowId, flushPendingSessionStep);
      }
    }),
  );
  cleanup(cancelPendingSessionStep);

  effect(() => {
    desktopState.activeChat();
    desktopState.activeMainTab();
    app.connection();
    if (pendingStepTarget) {
      if (pendingStepTimer !== undefined) {
        clearTimeout(pendingStepTimer);
        pendingStepTimer = undefined;
      }
      pendingStepTarget = null;
      untracked(desktopClearNavPreviewChat);
    }
  });

  const stepVisibleSession = (delta: -1 | 1) => {
    clearDesktopModHints();
    if (!app.connection() || desktopHasOpenModal()) return;
    const sessions = readDesktopNavigableSessions(props.windowId);
    const active = untracked(desktopState.activeChat);
    const activeKey = pendingStepTarget
      ? desktopSessionSlotKey(pendingStepTarget)
      : active?.kind === 'session'
        ? desktopSessionSlotKey(active)
        : null;
    const target = resolveDesktopAdjacentSession(sessions, activeKey, delta, desktopSessionSlotKey);
    if (!target) return;

    const now = Date.now();
    const isRapid = pendingStepTarget !== null || now - lastSessionStepAt <= DESKTOP_SESSION_STEP_RAPID_WINDOW_MS;
    lastSessionStepAt = now;

    if (!isRapid) {
      desktopOpenSession(target);
      return;
    }

    pendingStepTarget = target;
    desktopSetNavPreviewChat(target);
    if (pendingStepTimer !== undefined) clearTimeout(pendingStepTimer);
    pendingStepTimer = setTimeout(() => {
      pendingStepTimer = undefined;
      runWithDesktopWindowState(props.windowId, flushPendingSessionStep);
    }, DESKTOP_SESSION_STEP_COMMIT_DELAY_MS);
  };

  const archiveActiveSession = async () => {
    clearDesktopModHints();
    if (pendingStepTarget) flushPendingSessionStep();
    if (!app.connection() || desktopHasOpenModal()) return;
    const active = desktopState.activeChat();
    if (!active || active.kind !== 'session') return;
    const lane = activeHostLane ? untracked(activeHostLane.lane) : null;
    if (!lane?.current()) return;
    const target = runWithDesktopWindowState(winState, () => app.sessions().find(item => item.id === active.id))
      ?? { id: active.id, title: active.title ?? '', directory: active.directory, updated: 0 };
    await runWithDesktopWindowState(winState, () => archiveDesktopSessions(lane, [target], { settle: true }));
  };

  const switchAssistantBySlot = (index: number) => {
    clearDesktopModHints();
    if (!app.connection() || desktopHasOpenModal()) return;
    const target = orderedAssistants(app.bots())[index];
    if (!target) return;
    const botId = String(target.id ?? '');
    if (!botId) return;
    setDesktopState('selectedAssistantId', botId);
    desktopOpenMainTab('assistant');
    desktopRequestComposerFocus(`assistant:${botId}`);
  };

  const cycleServicesTab = () => {
    clearDesktopModHints();
    if (!app.connection() || desktopHasOpenModal()) return;
    if (desktopState.activeMainTab() !== 'chat') {
      desktopOpenMainTab('chat');
    }
    const order = ['instance', 'mcp'] as const;
    if (!desktopState.servicesMenuOpen()) {
      setDesktopState('servicesMenuOpen', true);
      return;
    }
    const idx = order.indexOf(desktopState.servicesTab());
    setDesktopState('servicesTab', order[(idx + 1) % order.length]);
  };

  const cycleRightSidebarTab = () => {
    clearDesktopModHints();
    if (!app.connection() || desktopHasOpenModal()) return;
    if (!desktopState.contextPanelOpen() || !desktopState.rightSidebarOpen()) {
      desktopOpenRightSidebar(desktopState.rightSidebarTab());
      return;
    }
    const next = desktopState.rightSidebarTab() === 'files' ? 'git' : 'files';
    desktopOpenRightSidebar(next);
  };

  // Reactive: callers read it inside an effect so shortcuts are bound only while this window is focused.
  const isThisWindowFocused = () => {
    if (!isDesktopAvailable) return true;
    const focused = focusedWindow();
    if (!focused) return props.isPrimaryWindow;
    return focused.id === props.windowId;
  };

  // Register Electron-aligned dynamic desktop keyboard shortcuts (reacts to custom overrides & terminal focus)
  effect(() => {
    if (desktopShortcutCaptureActive() || !isThisWindowFocused()) return;
    const overrides = desktopShortcutOverrides();
    const termFocused =
      desktopState.activeMainTab() === 'chat' &&
      isDesktopTerminalFocused(props.windowId);
    const unbinds: Array<() => void> = [];

    const scopedOptions = (options: KeyBindingOptions = { when: 'always' }): KeyBindingOptions =>
      props.isPrimaryWindow ? options : { ...options, scope: 'window' };

    const bindAction = (
      actionId: string,
      handler: () => void,
      options: KeyBindingOptions = { when: 'always' },
    ) => {
      const boundOptions = scopedOptions(options);
      for (const combo of getEffectiveDesktopShortcutCombos(actionId, overrides)) {
        unbinds.push(
          safeBindDesktopKeymap(
            shortcutComboToNshKeystroke(combo),
            handler,
            boundOptions,
          ),
        );
      }
    };
    const bindConnected = (
      actionId: string,
      handler: () => void,
      options?: KeyBindingOptions,
    ) => {
      bindAction(
        actionId,
        () => {
          clearDesktopModHints();
          if (!app.connection() || desktopHasOpenModal()) return;
          handler();
        },
        options,
      );
    };
    const bindChatAction = (
      actionId: string,
      handler: () => void,
      options: KeyBindingOptions = { when: 'always', overFocused: true },
    ) => {
      bindAction(
        actionId,
        () => {
          clearDesktopModHints();
          if (!isInChatOrNewSession()) return;
          handler();
        },
        options,
      );
    };

    bindAction('open_command_palette', () => {
      clearDesktopModHints();
      if (!app.connection()) return;
      desktopOpenCommandPalette();
    });
    bindAction('open_settings', () => {
      clearDesktopModHints();
      if (!app.connection()) return;
      if (desktopState.settingsOpen()) setDesktopState('settingsOpen', false);
      else desktopOpenSettings();
    });
    bindConnected('toggle_sidebar', () => desktopToggleSidebar());
    bindConnected('toggle_prompt_navigator', () => {
      if (desktopState.activeMainTab() !== 'chat' || !desktopState.promptNavigatorEnabled()) return;
      emitDesktopShortcutCommand('toggle-prompt-navigator', props.windowId);
    }, { when: 'always', overFocused: true });
    bindConnected('toggle_sidebar_view', () => {
      desktopConfigureDisclosureLayout(200);
      setDesktopState({
        sidebarOpen: true,
        sidebarView: untracked(desktopState.sidebarView) === 'projects' ? 'tasks' : 'projects',
      });
      schedulePersistDesktopLayout();
    });
    bindConnected('toggle_right_sidebar', () => desktopToggleContextPanel());
    bindConnected('open_right_sidebar_files', () => desktopOpenRightSidebar('files'));
    bindConnected('open_right_sidebar_git', () => desktopOpenRightSidebar('git'));
    bindAction('cycle_right_sidebar_tab', cycleRightSidebarTab);
    bindConnected('open_browser_panel', () => {
      if (consumeDesktopSelectionShortcut('chat', props.windowId)) return;
      desktopToggleBrowserTab(
        desktopCurrentDirectory(app.projects()),
        t('contextPanel.mode.browser'),
        undefined,
      );
    });
    bindAction(
      'close_context_panel_tab',
      () => {
        clearDesktopModHints();
        if (desktopHasOpenModal()) return;
        if (desktopState.activeMainTab() === 'chat') {
          if (desktopCloseActiveContextPanelTab()) return;
        }
        void requestWindowClose();
      },
      { when: 'always', overFocused: true },
    );
    bindConnected('toggle_terminal', toggleTerminal);
    bindConnected('toggle_terminal_expanded', () => {
        const collapse = activeSidebarTerminal() && desktopState.contextPanelExpanded();
        if (!activeSidebarTerminal()) toggleTerminal();
        desktopState.contextPanelExpanded.set(!collapse);
        schedulePersistDesktopLayout();
    });
    bindAction('new_window', () => {
      clearDesktopModHints();
      openNewDesktopWindow();
    });
    bindConnected('open_new_terminal', () => openNewTerminal());
    bindConnected('new_chat', () => desktopOpenNewSession());
    bindConnected('new_chat_worktree', () => {
      desktopOpenNewSession();
      deferShortcutCommand('open-draft-branch-picker');
    });
    bindConnected('new_mini_chat', () => {
      openDraftMiniChatWindow();
    });
    bindConnected('focus_input', () => {
      if (
        desktopState.activeMainTab() !== 'chat' &&
        desktopState.activeMainTab() !== 'assistant'
      ) {
        desktopOpenMainTab('chat');
      }
      deferShortcutCommand('focus-input');
    });
    bindAction('archive_session', () => {
      void archiveActiveSession();
    });
    bindAction('cycle_theme', () => {
      clearDesktopModHints();
      runInFocusedDesktopWindow(() => cycleDesktopTheme());
    });
    const zoomInKeystrokes = getEffectiveDesktopShortcutCombos('zoom_in', overrides)
      .map(shortcutComboToNshKeystroke)
      .filter((k): k is string => Boolean(k));
    bindAction(
      'zoom_in',
      () => {
        clearDesktopModHints();
        desktopZoomIn();
      },
      { when: 'always', overFocused: true, repeat: true },
    );
    // Support Cmd+Shift+= (Cmd++) alongside default Cmd+= on keyboards where `+` is shifted.
    if (zoomInKeystrokes.includes('mod+plus') && !zoomInKeystrokes.includes('mod+shift+plus')) {
      unbinds.push(
        safeBindDesktopKeymap(
          'mod+shift+plus',
          () => {
            clearDesktopModHints();
            desktopZoomIn();
          },
          { when: 'always', overFocused: true, repeat: true },
        ),
      );
    }
    bindAction(
      'zoom_out',
      () => {
        clearDesktopModHints();
        desktopZoomOut();
      },
      { when: 'always', overFocused: true, repeat: true },
    );
    bindAction(
      'zoom_reset',
      () => {
        clearDesktopModHints();
        desktopResetZoom();
      },
      { when: 'always', overFocused: true },
    );
    bindAction('open_help', () => {
      clearDesktopModHints();
      desktopOpenShortcutsHelp();
    });
    // Keep `mod+shift+/` as a classic secondary fallback for the shortcuts dialog.
    unbinds.push(
      safeBindDesktopKeymap(
        'mod+shift+/',
        () => {
          clearDesktopModHints();
          desktopOpenShortcutsHelp();
        },
        { when: 'always' },
      ),
    );
    bindChatAction('open_model_selector', () => emitDesktopShortcutCommand('toggle-model-picker', props.windowId));
    if (!termFocused) {
      bindChatAction('cycle_thinking_variant', () => emitDesktopShortcutCommand('cycle-thinking-variant', props.windowId));
    }
    bindConnected(
      'toggle_dictation',
      () => {
        if (
          desktopState.activeMainTab() === 'chat' ||
          desktopState.activeMainTab() === 'assistant'
        ) {
          emitDesktopShortcutCommand('toggle-dictation', props.windowId);
        }
      },
      { when: 'always', overFocused: true },
    );
    bindConnected('open_usage', () => desktopOpenMainTab('usage'));
    bindConnected('toggle_services_menu', () => {
      if (consumeDesktopSelectionShortcut('btw', props.windowId)) return;
      emitDesktopShortcutCommand('toggle-services-menu', props.windowId);
    });
    bindAction('cycle_services_tab', cycleServicesTab);

    // Quick-switch visible sidebar sessions (Mod+1..9) & assistants (Mod+Shift+1..4)
    for (let i = 0; i < 9; i++) {
      bindConnected(`switch_tab_${i + 1}`, () => {
        const target = readDesktopNavigableSessions(props.windowId)[i];
        if (target) desktopOpenSession(target);
      });
    }
    for (let i = 0; i < 4; i++) {
      bindAction(`switch_assistant_${i + 1}`, () => switchAssistantBySlot(i));
    }

    // Session navigation (aligned with Web: Mod+Shift+[ / Mod+ArrowUp & Mod+Shift+] / Mod+ArrowDown)
    bindAction('previous_session', () => stepVisibleSession(-1), { when: 'always', repeat: true });
    bindAction('next_session', () => stepVisibleSession(1), { when: 'always', repeat: true });

    // Default double-Escape abort (with 3000ms prompt + input focus guard) is owned by `DesktopChat`.
    // Custom non-Escape `abort_run` overrides still bind globally to trigger an immediate abort.
    for (const combo of getEffectiveDesktopShortcutCombos('abort_run', overrides)) {
      const keystroke = shortcutComboToNshKeystroke(combo);
      if (!keystroke || keystroke === 'escape') continue;
      unbinds.push(
        safeBindDesktopKeymap(
          keystroke,
          () => {
            if (!app.connection() || desktopHasOpenModal() || desktopLeaderKey.pending()) return;
            if (
              desktopState.activeMainTab() !== 'chat' &&
              desktopState.activeMainTab() !== 'assistant'
            ) {
              return;
            }
            emitDesktopShortcutCommand('abort-active-run', props.windowId);
          },
          scopedOptions({ when: 'always', overFocused: true }),
        ),
      );
    }

    const termOpenInChat =
      desktopState.activeMainTab() === 'chat' &&
      activeSidebarTerminal();

    // `new_terminal_tab` (Cmd+T) works whenever the terminal owns focus, and also whenever
    // a terminal is visible in chat, including a selected workbench terminal,
    // unless customized to a combo used by a non-terminal global shortcut.
    if (termOpenInChat) {
      const hasGlobalNewTabConflict =
        !termFocused &&
        getEffectiveDesktopShortcutCombos('new_terminal_tab', overrides).some(combo =>
          DESKTOP_SHORTCUT_ACTIONS.some(
            action =>
              action.id !== 'new_terminal_tab' &&
              action.context !== 'terminal' &&
              getEffectiveDesktopShortcutCombos(action.id, overrides).includes(combo),
          ),
        );
      if (termFocused || !hasGlobalNewTabConflict) {
        bindAction(
          'new_terminal_tab',
          () => {
            clearDesktopModHints();
            if (desktopHasOpenModal()) return;
            openNewTerminal();
          },
          { when: 'always', overFocused: true },
        );
      }
    }

    // Terminal-scoped tab navigation shadows global session-switch bindings while focused
    if (termFocused) {
      const terminalBindings = [
        ['previous_terminal_tab', 'previous-terminal-tab'],
        ['next_terminal_tab', 'next-terminal-tab'],
      ] as const;
      for (const [actionId, command] of terminalBindings) {
        bindAction(
          actionId,
          () => {
            clearDesktopModHints();
            if (desktopHasOpenModal()) return;
            const focused = focusedDesktopTerminal(props.windowId);
            if (focused) {
              const tabs = sidebarTerminals();
              const index = tabs.findIndex(tab => tab.id === focused);
              const step = command === 'next-terminal-tab' ? 1 : -1;
              if (index >= 0) desktopSelectContextTab(tabs[(index + step + tabs.length) % tabs.length]!.id);
            }
          },
          { when: 'always', overFocused: true },
        );
      }
    }

    cleanup(() => {
      for (const unbind of unbinds) unbind();
    });
  });

  // Reorder the currently focused session with Cmd+Shift+Up/Down without rebinding all global shortcuts on session switch
  const canMoveFocusedSession = computed(
    () =>
      Boolean(app.connection()) &&
      desktopState.activeMainTab() === 'chat' &&
      desktopState.activeChat()?.kind === 'session' &&
      !desktopState.renamingSessionId() &&
      !desktopHasOpenModal() &&
      !isDesktopTerminalFocused(props.windowId),
  );
  effect(() => {
    if (desktopShortcutCaptureActive() || !canMoveFocusedSession() || !isThisWindowFocused()) return;
    const overrides = desktopShortcutOverrides();
    const unbinds: Array<() => void> = [];
    const options: KeyBindingOptions = props.isPrimaryWindow
      ? { when: 'always', overFocused: true, repeat: true }
      : { when: 'always', overFocused: true, repeat: true, scope: 'window' };
    const bindings = [
      ['move_session_up', 'move-session-up'],
      ['move_session_down', 'move-session-down'],
    ] as const;
    for (const [actionId, command] of bindings) {
      for (const combo of getEffectiveDesktopShortcutCombos(actionId, overrides)) {
        unbinds.push(
          safeBindDesktopKeymap(
            shortcutComboToNshKeystroke(combo),
            () => {
              clearDesktopModHints();
              if (pendingStepTarget) flushPendingSessionStep();
              if (!untracked(canMoveFocusedSession)) return;
              emitDesktopShortcutCommand(command, props.windowId);
            },
            options,
          ),
        );
      }
    }
    cleanup(() => {
      for (const unbind of unbinds) unbind();
    });
  });

  // Only rebind the leader when a Windows composer gains or loses a selection.
  effect(() => {
    if (desktopShortcutCaptureActive() || !isThisWindowFocused()) return;
    for (const combo of getEffectiveDesktopShortcutCombos('leader_key', desktopShortcutOverrides())) {
      const key = shortcutComboToNshKeystroke(combo);
      const cut = platform.os === 'windows' && (key === 'ctrl+x' || key === 'mod+x');
      const options: KeyBindingOptions = cut && desktopLeaderKey.focusedComposerHasSelection()?.() !== false
        ? { when: 'notEditing' }
        : { when: 'always', overFocused: true };
      if (!props.isPrimaryWindow) options.scope = 'window';
      cleanup(safeBindDesktopKeymap(key, () => {
        if (isInChatOrNewSession()) desktopLeaderKey.arm();
      }, options));
    }
  });

  effect(() => {
    if (!desktopLeaderKey.pending() || !isThisWindowFocused()) return;
    const bindLeader = (handler: () => void, draftOnly = false) => () => {
      const ok = isInChatOrNewSession() && (!draftOnly || isOnNewSessionDraft());
      desktopLeaderKey.clear();
      if (ok) handler();
    };
    const unbind = keymap.bind(
      {
        m: bindLeader(() => emitDesktopShortcutCommand('toggle-model-picker', props.windowId)),
        n: bindLeader(() => desktopOpenNewSession()),
        c: bindLeader(() => emitDesktopShortcutCommand('compact-session', props.windowId)),
        p: bindLeader(() => emitDesktopShortcutCommand('open-draft-project-picker', props.windowId), true),
        b: bindLeader(() => emitDesktopShortcutCommand('open-draft-branch-picker', props.windowId), true),
        escape: () => desktopLeaderKey.cancel(),
      },
      { when: 'always', overFocused: true },
    );
    cleanup(unbind);
  });

  // Reset host-scoped desktop UI state on connection/authorization switch
  let lastHostScope = '';
  effect(() => {
    const conn = app.connection();
    const scope = conn ? `${conn.id}:${conn.authorizationID ?? ''}` : '';
    if (boot.phase() !== 'ready') {
      lastHostScope = scope;
      return;
    }
    if (lastHostScope && scope !== lastHostScope) {
      untracked(() => {
        clearDesktopModHints();
        desktopLeaderKey.clear();
        desktopResetForHostSwitch();
        retainedChats.set(EMPTY_DESKTOP_RETAINED_CHAT_POOL);
        setShell({
          liveTitleOverride: null,
        });
      });
    }
    lastHostScope = scope;
  });

  // Reset per-session context metadata whenever the active chat changes
  // (liveTitle is derived synchronously from activeChat()?.title so the header never blinks blank)
  effect(() => {
    activeChatKey();
    untracked(() => {
      setShell({ liveTitleOverride: null });
    });
  });

  const isConnected = () => !!app.connection();
  const needsReauth = () => app.authExpired() || app.relayAuthFailed();
  const isExclusive = () => desktopState.activeMainTab() !== 'chat';

  effect(() => {
    if (!props.isPrimaryWindow || boot.phase() !== 'ready') return;
    if (isConnected()) {
      manualServerPicker = false;
      localFallbackAttempted = false;
      return;
    }
    const boundId = winState.boundConnectionId();
    if (boundId && boundId !== 'local') return;
    if (localServerUnavailable || manualServerPicker || localFallbackAttempted) return;
    localFallbackAttempted = true;
    untracked(() => { void ensureLocalServerReady(true); });
  });

  const sidebarPanel = createDesktopPanelMotion({
    axis: 'horizontal',
    open: () => desktopState.sidebarOpen(),
    size: () => desktopState.sidebarWidth(),
    minSize: DESKTOP_GEOMETRY.sidebarMinWidth,
    maxSize: DESKTOP_GEOMETRY.sidebarMaxWidth,
    durationMs: 200,
    skipAnimation: isDesktopLayoutHydrating,
  });


  const workspaceWidth = signal(0);
  const workbenchLimit = () => Math.max(
    DESKTOP_GEOMETRY.contextPanelMinWidth,
    workspaceWidth() - DESKTOP_GEOMETRY.primaryChatMinWidth - 1,
  );
  const workbenchPanel = createDesktopPanelMotion({
    axis: 'horizontal',
    open: () => desktopState.contextPanelOpen(),
    expanded: () => desktopState.contextPanelExpanded(),
    size: () => Math.min(desktopState.contextPanelWidth(), workbenchLimit()),
    minSize: DESKTOP_GEOMETRY.contextPanelMinWidth,
    maxSize: DESKTOP_GEOMETRY.contextPanelMaxWidth,
    durationMs: 200,
    skipAnimation: isDesktopLayoutHydrating,
    preserveLayoutWhenClosed: true,
  });

  const showPrimaryChat = () => !workbenchPanel.open() || !workbenchPanel.expanded();
  const stackedChats = computed(() => {
    if (!hasSplit()) return false;
    const edge = split()?.edge;
    if (edge) return edge === 'top' || edge === 'bottom';
    return (
      workspaceWidth() - (workbenchPanel.open() ? desktopState.contextPanelWidth() : 0) <
      2 * DESKTOP_GEOMETRY.primaryChatMinWidth + (desktopState.contextPanelOpen() ? 0 : titleBarRightInset()));
  });
  const openChatFile = (path: string, directory: string) => desktopOpenContextTab({
    id: `file:${path}`, kind: 'file', title: path.split('/').pop() || path, directory, path,
  });
  const openChatDiff = (directory: string, path?: string) => path
    ? desktopOpenFileDiff(directory, path, false)
    : desktopOpenRightSidebar('git', { toggle: false });
  const workspaceHeader = () => (
    <DesktopHeader
      sessionTitle={liveTitle()}
      split={hasSplit() && !stackedChats() && !reversed()}
      onRenamed={title => setShell('liveTitleOverride', { key: activeChatKey(), title })}
      onSplit={session => setSplit({ session, ratio: .5 })}
      onRefresh={() => { void run(refresh); }}
    />
  );
  const applyRoundedSize = (target: typeof desktopState.sidebarWidth, raw: number) => {
    const next = Math.round(raw);
    if (next !== untracked(target)) {
      target.set(next);
      schedulePersistDesktopLayout();
    }
  };

  const openMiniChatWindow = (session: Session) => runWithDesktopWindowState(winState, () => {
    openDesktopMiniChatWindow(
      { mode: 'session', session, ownerWindowId: props.windowId },
      { renderZoomViewport: DesktopZoomViewport },
    );
  });

  const openDraftMiniChatWindow = () => runWithDesktopWindowState(winState, () => {
    const projects = app.projects();
    const directory = desktopCurrentDirectory(projects);
    const activeProject =
      projects.find(item => item.id === (desktopState.activeProjectId() ?? app.activeProjectId())) ?? null;
    openDesktopMiniChatWindow(
      {
        mode: 'draft',
        directory: directory || activeProject?.path || '',
        projectId: activeProject?.id ?? null,
        ownerWindowId: props.windowId,
      },
      { renderZoomViewport: DesktopZoomViewport },
    );
  });

  const openAssistantMiniChatWindow = (assistantId: string) => runWithDesktopWindowState(winState, () => {
    openDesktopMiniChatWindow(
      { mode: 'assistant', assistantId, ownerWindowId: props.windowId },
      { renderZoomViewport: DesktopZoomViewport },
    );
  });

  const remoteRecoveryActions = (): readonly DesktopStartupSplashAction[] => [
    {
      testID: 'desktop-startup-retry-remote',
      label: t('desktopHostSwitcher.actions.retry'),
      primary: true,
      onPress: () => {
        const boundId = untracked(winState.boundConnectionId);
        if (!boundId || boundId === 'local') return;
        const matched = untracked(app.connections).find(c => c.id === boundId);
        if (!matched) void syncHostPoolFromNative();
        void connectRemoteStartup(matched ?? { id: boundId, label: boot.remoteLabel() });
      },
    },
    {
      testID: 'desktop-startup-switch-local',
      label: t('desktopHostSwitcher.actions.switchToLocal'),
      onPress: () => {
        desktopResetForHostSwitch();
        void ensureLocalServerReady(true);
      },
    },
    {
      testID: 'desktop-startup-choose-other',
      label: t('onboarding.remoteConnection.actions.chooseDifferentServer'),
      onPress: () => {
        manualServerPicker = true;
        const attempt = ++bootAttempt;
        void disconnectConnection()
          .catch(() => {})
          .finally(() => {
            if (!isBootCurrent(attempt)) return;
            winState.boundConnectionId.set(null);
            setBoot('phase', 'ready');
          });
      },
    },
  ];

  const rootBackgroundColor = () =>
    platform.os === 'macos' && boot.phase() === 'ready' && isConnected() && desktopState.firstRunTourActive()
      ? 'transparent'
      : desktopStageOpaqueColor();

  return (
    <DesktopZoomViewport testID="desktop-app-root" backgroundColor={rootBackgroundColor}>
      <DesktopToastHost
        testID="desktop-error-toast"
        message={(() => {
          const feedback = rootErrorFeedback();
          const rootErr = app.error();
          if (rootErr && (!feedback || (feedback.visible && feedback.current()))) {
            const details = feedback?.message === rootErr ? feedback.details : undefined;
            return { title: details?.title ?? rootErr, description: details?.description, kind: 'error' as const };
          }
          return desktopState.toast();
        })()}
        onDismiss={() => {
          const feedback = rootErrorFeedback();
          if (feedback) rootErrorActions.dismiss(feedback.id);
          else app.error.set('');
          desktopDismissToast();
        }}
      />

      {/* Electron-aligned startup splash (keeps centered GCode portrait mark steady across local & remote boot phases) */}
      <If when={isDesktopSplashPhase(boot.phase())}>
        <DesktopStartupSplash
          statusText={resolveDesktopStartupStatus(boot.phase(), {
            remoteHostLabel: boot.remoteLabel(),
          })}
          detailText={boot.phase() === 'remote-error' ? boot.error() : undefined}
          actions={boot.phase() === 'remote-error' ? remoteRecoveryActions() : undefined}
        />
      </If>

      <If when={boot.phase() === 'local-error'}>
        <DesktopOnboardingChooser
          errorMessage={boot.error()}
          onLocalReady={() => {
            setBoot('phase', 'ready');
            void refresh();
          }}
          onRetryLocalServer={() => {
            setBoot('phase', 'starting-local');
            void ensureLocalServerReady(true);
          }}
        />
      </If>

      {/* Unconnected Welcome (only when local server is disabled/unavailable and no host is selected) */}
      <If when={boot.phase() === 'ready' && !isConnected()}>
        <LazyDesktopConnectionSurface />
      </If>

      {/* Switching between the tour and workspace must not repeat Host startup checks. */}
      <If when={boot.phase() === 'ready' && isConnected()}>
        <Each of={app.connection() ? [app.connection()!] : []} key={connectionScopeKey}>
          {() => (
            <DesktopHostScopeBridge
              onAttach={lane => { activeHostLane = lane; }}
              onDetach={lane => { if (activeHostLane === lane) activeHostLane = null; }}
            />
          )}
        </Each>
      </If>

      {/* First-Run Exclusive Standalone Onboarding Window (no workspace visible behind it) */}
      <If when={boot.phase() === 'ready' && isConnected() && desktopState.firstRunTourActive()}>
        <View style={{ flex: 1, width: '100%', height: '100%' }}>
          <LazyDesktopSetupTour
            firstRun
            onClose={() => {
              desktopState.firstRunTourActive.set(false);
              if (hostWin) {
                hostWin.setBounds({ size: { width: 1280, height: 800 }, animated: true });
                hostWin.center();
              }
            }}
            onStartChat={initialPrompt => {
              desktopState.firstRunTourActive.set(false);
              if (hostWin) {
                hostWin.setBounds({ size: { width: 1280, height: 800 }, animated: true });
                hostWin.center();
              }
              desktopOpenNewSession(undefined, undefined, initialPrompt);
            }}
          />
        </View>
      </If>

      {/* Connected 3-Column + Bottom-Dock Electron Desktop Shell */}
      <If when={boot.phase() === 'ready' && isConnected() && !desktopState.firstRunTourActive()}>
        <View style={{ flex: 1, flexDirection: 'row', position: 'relative' }}>
          {/* Persistent Top-Left Controls overlaying SidebarTopBar / Header */}
          <DesktopTitlebarLeftControls />

          {/* Main Horizontal Split: Left Sidebar | Right Stage */}
          <ResizablePanelGroup
            axis="horizontal"
            disabled={!sidebarPanel.open() || sidebarPanel.animating()}
            style={{ flex: 1 }}
            handleClass={DESKTOP_SPLIT_HANDLE_CLASS}
            handleThumbClass={DESKTOP_SPLIT_THUMB_CLASS}
          >
            <ResizablePanel
              size={sidebarPanel.size()}
              minSize={sidebarPanel.minSize()}
              maxSize={sidebarPanel.maxSize()}
              fixed={sidebarPanel.fixed()}
              onResize={e => {
                if (sidebarPanel.open() && !sidebarPanel.animating()) {
                  applyRoundedSize(desktopState.sidebarWidth, e.size);
                }
              }}
            >
              <View
                ref={sidebarPanel.setSlotRef}
                onLayout={sidebarPanel.onSlotLayout}
                accessibilityElementsHidden={!sidebarPanel.open()}
                style={sidebarPanel.slotStyle()}
              >
                <View style={sidebarPanel.contentStyle()}>
                  <DesktopSidebar
                    onOpenMiniChat={openMiniChatWindow}
                  />
                </View>
              </View>
            </ResizablePanel>

            {/* Primary Stage (Exclusive views OR ChatWorkspace + ContextPanel) */}
            <ResizablePanel minSize={DESKTOP_GEOMETRY.primaryChatMinWidth}>
              <View style={{ flex: 1, flexDirection: 'column' }}>
                {/* Auth Expired / Relay Re-authorization Recovery Banner */}
                <If when={needsReauth()}>
                  <View
                    testID="desktop-reauth-banner"
                    style={{
                      flexShrink: 0,
                      paddingLeft: 16,
                      paddingRight: 16 + titleBarRightInset(),
                      paddingVertical: 10,
                      backgroundColor: p().dark ? 'rgba(191, 97, 106, 0.18)' : 'rgba(218, 30, 40, 0.08)',
                      borderBottomWidth: 1,
                      borderBottomColor: p().error,
                      flexDirection: 'row',
                      alignItems: 'center',
                      justifyContent: 'space-between',
                      gap: 12,
                    }}
                  >
                    <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8, flex: 1 }}>
                      <Icon name="alert" size={16} color={p().error} />
                      <Text style={{ fontSize: 13, color: p().foreground, flex: 1 }}>
                        {app.relayAuthFailed()
                          ? t('sessionAuth.error.relayAuthDescription')
                          : t('settings.github.native.expired')}
                      </Text>
                    </View>
                    <Button
                      testID="desktop-reauth-reconnect"
                      style={{
                        height: 28,
                        paddingHorizontal: 12,
                        borderRadius: 8,
                        backgroundColor: p().buttonSolid,
                        alignItems: 'center',
                        justifyContent: 'center',
                        ...DESKTOP_BTN_TRANSITION,
                      }}
                      hoverStyle={{ backgroundColor: p().buttonSolidHover }}
                      onPress={() => desktopOpenAddConnection()}
                    >
                      <Text style={{ fontSize: 12, fontWeight: '500', color: p().foreground }}>
                        {t('settings.remoteInstances.sidebar.phase.reconnect')}
                      </Text>
                    </Button>
                  </View>
                </If>

                {/* Assistants view mounts only while active; selected bot, editor state, and drafts live in desktopState/state so switching tabs stays lossless without keeping dead views/avatars alive */}
                <If when={desktopState.activeMainTab() === 'assistant'}>
                  <View style={{ flex: 1, minHeight: 0 }}>
                    <DesktopAssistantsView
                      Chat={LazyDesktopChat}
                      active={() => desktopState.activeMainTab() === 'assistant'}
                      onOpenMiniChat={openAssistantMiniChatWindow}
                    />
                  </View>
                </If>
                <If when={desktopState.activeMainTab() === 'schedule'}>
                  <LazyDesktopSchedulesView />
                </If>
                <If when={desktopState.activeMainTab() === 'usage'}>
                  <LazyDesktopUsageView />
                </If>
                {/* Session Chat Workspace kept mounted via display so switching main tabs preserves live chat, unsaved editor tabs, and Host PTYs */}
                <View
                  onLayout={e => {
                    if (e.bounds.size.width > 0) workspaceWidth.set(e.bounds.size.width);
                  }}
                  style={{
                    flex: 1,
                    minHeight: 0,
                    display: isExclusive() ? 'none' : 'flex',
                    position: 'relative',
                  }}
                >
                  <ResizablePanelGroup
                    axis="horizontal"
                    disabled={
                      !workbenchPanel.open() ||
                      workbenchPanel.animating() ||
                      workbenchPanel.expanded()
                    }
                    style={{ flex: 1 }}
                    handleClass={DESKTOP_SPLIT_HANDLE_CLASS}
                    handleThumbClass={DESKTOP_SPLIT_THUMB_CLASS}
                  >
                    <ResizablePanel
                      size={showPrimaryChat() ? undefined : 0}
                      minSize={showPrimaryChat()
                        ? Math.max(0, Math.min(DESKTOP_GEOMETRY.primaryChatMinWidth, workspaceWidth() - DESKTOP_GEOMETRY.contextPanelMinWidth - 1))
                        : 0}
                      maxSize={showPrimaryChat() ? undefined : 0}
                      fixed={!showPrimaryChat()}
                    >
                      <View style={{ flex: 1, position: 'relative', flexDirection: stackedChats() ?
                        (reversed() ? 'column-reverse' : 'column') : (reversed() ? 'row-reverse' : 'row') }}
                        onLayout={e => paneSize.set(e.bounds.size)}>
                      <View style={{ flex: hasSplit() ? (split()?.ratio ?? .5) * 100 : 1, minWidth: 0, minHeight: 0 }}>
                      <View
                        accessibilityElementsHidden={!showPrimaryChat()}
                        style={{
                          flex: 1,
                          position: 'relative',
                          flexDirection: 'column',
                          overflow: showPrimaryChat() ? undefined : 'hidden',
                          pointerEvents: showPrimaryChat() ? 'auto' : 'none',
                        }}
                      >
                            <View
                              style={{
                                flex: 1,
                                position: 'relative',
                              }}
                            >
                              <If when={desktopState.activeChat() === null}>
                                <LazyDesktopNewSessionWelcome
                                  onRefresh={() => { void run(refresh); }}
                                  animateEntrance={untracked(sessionTransitionToken) > 0}
                                />
                              </If>
                              <Each
                                of={retainedChatEntries()}
                                key={entry => entry.sessionKey}
                              >
                                {entry => {
                                  const initialEntry = untracked(entry);
                                  const targetKey = initialEntry.sessionKey;
                                  const isEntryVisible = () => activeChatKey() === targetKey;
                                  const isEntryActive = () => !isExclusive() && isEntryVisible();
                                  const animateEntrance = untracked(sessionTransitionToken) > 0;
                                  let lastW = 0;
                                  let lastH = 0;
                                  return (
                                    <View
                                      accessibilityElementsHidden={!isEntryVisible()}
                                      onLayout={e => {
                                        if (untracked(isEntryVisible) && e.bounds.size.width > 0 && e.bounds.size.height > 0) {
                                          lastW = e.bounds.size.width;
                                          lastH = e.bounds.size.height;
                                        }
                                      }}
                                      style={
                                        isEntryVisible()
                                          ? {
                                              position: 'absolute',
                                              top: 0,
                                              left: 0,
                                              right: 0,
                                              bottom: 0,
                                              visibility: 'visible',
                                              zIndex: 1,
                                              pointerEvents: 'auto',
                                            }
                                          : {
                                              position: 'absolute',
                                              top: 0,
                                              left: 0,
                                              ...(lastW > 0 && lastH > 0
                                                ? { width: lastW, height: lastH }
                                                : { right: 0, bottom: 0 }),
                                              visibility: 'hidden',
                                              zIndex: 0,
                                              pointerEvents: 'none',
                                            }
                                      }
                                    >
                                      <LazyDesktopChat
                                        target={initialEntry.target}
                                        active={isEntryActive}
                                        animateEntrance={animateEntrance}
                                        transitionToken={() => (isEntryActive() ? sessionTransitionToken() : 0)}
                                        onTitleChange={title => {
                                          if (title && untracked(activeChatKey) === targetKey) {
                                            setShell('liveTitleOverride', { key: targetKey, title });
                                          }
                                        }}
                                        onOpenFile={openChatFile}
                                        onOpenDiff={openChatDiff}
                                      />
                                    </View>
                                  );
                                }}
                              </Each>
                            </View>

                        {workspaceHeader()}
                        <PaneOverlay pane="main" split={hasSplit()} title={liveTitle()} />
                      </View>
                      </View>
                      <If when={hasSplit()}>
                        <PaneDivider vertical={stackedChats()} reversed={reversed()} ratio={split()?.ratio ?? .5}
                          length={stackedChats() ? paneSize().height : paneSize().width}
                          resize={ratio => { const pair = split(); if (pair) setSplit({ ...pair, ratio }); }} />
                        <View style={{ flex: (1 - (split()?.ratio ?? .5)) * 100, minWidth: 0, minHeight: 0, position: 'relative', overflow: 'hidden' }}>
                        <Each of={splitTarget() ? [splitTarget()!] : []} key={item => desktopChatSessionKey(item)}>
                          {item => {
                            const target = untracked(item);
                            const title = signal('');
                            return (
                              <View testID="desktop-split-pane" style={{ flex: 1, minWidth: 0, overflow: 'hidden' }}>
                                <View desktop={{ windowDrag: true }} style={{
                                  height: DESKTOP_GEOMETRY.headerHeight, flexShrink: 0, flexDirection: 'row', gap: 6, alignItems: 'center',
                                  paddingLeft: 8, paddingRight: stackedChats() || desktopState.contextPanelOpen() ? 8 : titleBarRightInset() + 74,
                                  backgroundColor: desktopStageOpaqueColor(),
                                }}>
                                  <DesktopSessionHeading target={item} title={() => title() || item().title}
                                    onRenamed={value => title.set(value)} onClose={() => setSplit(null)} />
                                </View>
                                <View style={{ flex: 1, minHeight: 0, position: 'relative' }}>
                                  <LazyDesktopChat target={target} contextPanel active={() => !isExclusive() && !!splitTarget()}
                                    onTitleChange={value => title.set(value)}
                                    onOpenFile={openChatFile} onOpenDiff={openChatDiff}
                                  />
                                </View>
                              </View>
                            );
                          }}
                        </Each>
                        <If when={!!splitTerminal()}>
                          <View style={{ height: DESKTOP_GEOMETRY.headerHeight, flexDirection: 'row', alignItems: 'center', paddingHorizontal: 10, gap: 8 }}>
                            <Icon name="terminal-box" size={14} />
                            <Text style={{ color: p().foreground }}>{splitTerminal()?.title}</Text>
                            <Button testID="desktop-return-terminal" tooltip={t('layout.mainTab.terminal')} accessibilityLabel={t('contextPanel.tab.closeTabAria', { label: splitTerminal()?.title ?? '' })}
                              onPress={() => { const tab = splitTerminal(); setSplit(null); if (tab) desktopOpenContextTab(tab); }}>
                              <Icon name="close" size={14} />
                            </Button>
                          </View>
                          <TerminalSlot id={splitTerminal()?.id ?? ''} split />
                        </If>
                        <PaneOverlay pane="side" split title={splitTerminal()?.title ?? splitTarget()?.title ?? ''} terminal={!!splitTerminal()} />
                        </View>
                      </If>
                      </View>
                    </ResizablePanel>

                    {/* Right Workbench Panel (ContextPanel + inner RightSidebar) */}
                    <ResizablePanel
                      size={workbenchPanel.size()}
                      minSize={workbenchPanel.minSize()}
                      maxSize={workbenchPanel.expanded() ? undefined : Math.min(workbenchPanel.maxSize() ?? 0, workbenchLimit())}
                      fixed={workbenchPanel.fixed()}
                      onResize={e => {
                        if (
                          workbenchPanel.open() &&
                          !workbenchPanel.animating() &&
                          !desktopState.contextPanelExpanded()
                        ) {
                          applyRoundedSize(desktopState.contextPanelWidth, e.size);
                        }
                      }}
                    >
                      <View
                        ref={workbenchPanel.setSlotRef}
                        onLayout={workbenchPanel.onSlotLayout}
                        accessibilityElementsHidden={!workbenchPanel.open()}
                        style={workbenchPanel.slotStyle()}
                      >
                        <View style={workbenchPanel.contentStyle()}>
                          <If when={shell.workbenchMounted()}>
                            <LazyDesktopWorkbench onNewTerminal={() => openNewTerminal()} />
                          </If>
                        </View>
                      </View>
                    </ResizablePanel>
                  </ResizablePanelGroup>
                  <DesktopRightPanelControls />
                </View>
              </View>
            </ResizablePanel>
          </ResizablePanelGroup>

          <DesktopTerminalLayer active={!isExclusive() && !desktopState.firstRunTourActive()} />
          <WorkspaceDragOverlay />
          {/* Desktop Modals & Overlays (lazy-loaded on first open; kept mounted afterwards for exit motion) */}
          <If when={shell.settingsMounted()}>
            <LazyDesktopSettingsWindow />
          </If>
          <If when={shell.paletteMounted()}>
            <LazyDesktopCommandPalette onOpenDraftMiniChat={openDraftMiniChatWindow} />
          </If>
          <If when={shell.shortcutsMounted()}>
            <LazyDesktopShortcutsHelpDialog />
          </If>
          <If when={shell.addProjectMounted()}>
            <LazyDesktopAddProjectDialog />
          </If>
          <If when={shell.addConnectionMounted()}>
            <LazyDesktopConnectionSurface
              modal
              open={() => desktopState.addConnectionDialogOpen()}
              onClose={() => desktopState.addConnectionDialogOpen.set(false)}
            />
          </If>
          {/* Reopened Setup Tour as a dedicated standalone native Liquid Glass Window (never a modal dialog) */}
          <If when={isDesktopAvailable && shell.setupTourMounted()}>
            <Window
              id={props.isPrimaryWindow ? 'gcode-setup-tour' : `gcode-setup-tour:${props.windowId}`}
              open={desktopState.setupTourOpen()}
              title={t('tour.welcomeTitle')}
              defaultSize={{ width: 680, height: 588 }}
              minSize={{ width: 640, height: 560 }}
              maximizable={false}
              defaultPosition="center"
              {...(platform.os === 'macos' ? { backdrop: 'window' as const } : {})}
              titleBar={{
                style: 'hidden',
                height: 52,
                controlsOffset: platform.os === 'macos' ? { x: 18, y: 19 } : null,
              }}
              onOpenChange={e => {
                if (!e.open) desktopState.setupTourOpen.set(false);
              }}
            >
              <LazyDesktopSetupTour
                open={() => desktopState.setupTourOpen()}
                onClose={() => desktopState.setupTourOpen.set(false)}
                onStartChat={initialPrompt => {
                  desktopState.setupTourOpen.set(false);
                  Window.get(props.windowId)?.focus();
                  runWithDesktopWindowState(props.windowId, () =>
                    desktopOpenNewSession(undefined, undefined, initialPrompt),
                  );
                }}
              />
            </Window>
          </If>
          <NativeActionSheetHost />
        </View>
      </If>
      <NativeConfirmDialogHost windowId={props.windowId} />
      <If when={props.isPrimaryWindow && isDesktopAvailable}>
        <NativeClientUpdateNotice
          active={() => true}
          ready={() => boot.phase() === 'ready'}
        />
      </If>
      <If when={isDesktopAvailable}>
        <DesktopQuitShortcutHint windowId={props.windowId} />
      </If>
    </DesktopZoomViewport>
  );
}

/**
 * Per-window isolation root: owns a dedicated `DesktopWindowState` and acquires the
 * shared reference-counted `HostRuntimeInstance` for this window's bound connection.
 */
function DesktopWindowRoot(props: { windowId: string; isPrimaryWindow: boolean }) {
  const winState = createDesktopWindowState(props.windowId);
  windowAppearances.set(winState, createDesktopAppearance(props.windowId));
  cleanup(() => { windowAppearances.delete(winState); });
  const boundConnectionId = computed(() => {
    const explicit = winState.boundConnectionId();
    if (explicit) return explicit;
    return app.connection()?.id ?? null;
  });

  const hostRuntime = computed(() => {
    const id = boundConnectionId();
    return id ? desktopHostPool.getOrCreate(id) : null;
  });

  effect(() => {
    const rt = hostRuntime();
    if (!rt) return;
    const release = rt.acquire();
    const stopObserve = observeHostRuntime(rt, () => {
      void rt.refresh().catch(() => {});
    });
    const stopNotify = observeDesktopNotificationHost(rt);
    cleanup(() => {
      stopNotify();
      stopObserve();
      release();
    });
  });

  return (
    <DesktopWindowStateProvider value={winState}>
      <HostRuntimeProvider value={hostRuntime}>
        <GCodeDesktopShell
          windowId={props.windowId}
          isPrimaryWindow={props.isPrimaryWindow}
        />
      </HostRuntimeProvider>
    </DesktopWindowStateProvider>
  );
}

const windowAppearances = new WeakMap<ReturnType<typeof useDesktopWindowState>, ReturnType<typeof createDesktopAppearance>>();

/**
 * Top-level Desktop entry hosting the primary window (`main`), dynamically opened
 * secondary workspace windows (`main-2`, `main-3`, ...), global application menus,
 * and Quit/Reopen multi-window session restoration.
 */
export function GCodeDesktopApp() {
  nativeAppearance.desktop = () => windowAppearances.get(useDesktopWindowState());
  setWindowColorReader(nativeAppearance.desktop);
  setWindowLanguageReader(() => nativeAppearance.desktop?.()?.language());
  cleanup(() => { nativeAppearance.desktop = undefined; setWindowColorReader(); setWindowLanguageReader(); });
  // Initial bounds events can precede async layout and connection hydration.
  setDesktopWindowSessionRestoring(true);
  const deferredMenuCommandTimer = createTimeout();
  const deferMenuCommand = (cmd: Parameters<typeof emitDesktopShortcutCommand>[0]) => {
    const owner = useDesktopWindowState();
    deferredMenuCommandTimer.schedule(() => {
      if (getDesktopWindowState(owner.windowId) === owner) emitDesktopShortcutCommand(cmd, owner.windowId);
    }, 0);
  };

  runtimeLifecycle();
  ensureDesktopModifierMonitor();
  installDesktopNotifications();
  if (isDesktopAvailable) cleanup(installDesktopHostUpdateObserver());
  const pendingLink = signal<{ intent: NonNullable<ReturnType<typeof parseNativeDeepLink>>; pairingUrl?: string; localWindow?: boolean } | null>(null);
  let linkRevision = 0;
  cleanup(() => { linkRevision++; });
  cleanup(UrlScheme.on('open', ({ url }) => {
    const intent = parseNativeDeepLink(url);
    if (!intent) return;
    linkRevision++;
    pendingLink.set({ intent, pairingUrl: intent.type === 'connect' ? nativePairingLink(url) : undefined });
    if (isDesktopAvailable) focusAnyOpenDesktopWindow();
  }));
  effect(() => {
    const pending = pendingLink();
    if (!pending || !app.connectionsReady() || lifecycle() !== 'active') return;
    if (!pending.localWindow && (pending.intent.type === 'new-session' || pending.intent.type === 'open-project')) {
      untracked(() => {
        const selected = desktopHostPool.selectedConnectionId();
        const isLocal = (id: string) => (getDesktopWindowState(id)?.boundConnectionId() ?? selected) === 'local';
        const focused = getFocusedDesktopWindowId();
        const targetId = (focused && isLocal(focused) ? focused : listDesktopWindowIds().find(isLocal))
          ?? openNewDesktopWindow({ connectionId: 'local' });
        const ref = getDesktopWindowRef(targetId);
        ref?.show();
        ref?.focus();
        setFocusedDesktopWindowId(targetId);
        pendingLink.set({ ...pending, localWindow: true });
      });
      return;
    }
    runInFocusedDesktopWindow(() => {
      const window = useDesktopWindowState();
      if (!window.state.deepLinkReady()) return;
      const operation = captureHostOperation();
      const link = pending.intent;
      if (link.type !== 'connect' && (!app.online() || !operation.current())) return;
      untracked(() => {
        pendingLink.set(null);
        const revision = linkRevision;
        const boundHost = window.boundConnectionId() ?? desktopHostPool.selectedConnectionId();
        const current = () => revision === linkRevision && operation.current()
          && getDesktopWindowState(window.windowId) === window
          && (window.boundConnectionId() ?? desktopHostPool.selectedConnectionId()) === boundHost;
        const runtime = useHostRuntime();
        const inWindow = (work: () => void) => runWithDesktopWindowState(window, () => runWithHostRuntime(runtime, work));
        const projects = app.projects();
        const directory = desktopCurrentDirectory(projects);
        switch (link.type) {
          case 'connect':
            desktopOpenAddConnection();
            desktopState.pendingPairingLink.set(pending.pairingUrl ?? '');
            break;
          case 'session': {
            const selectedID = desktopHostPool.selectedConnectionId();
            const candidates = [window.windowId, ...listDesktopWindowIds().filter(id => id !== window.windowId)];
            const hosts = new Set<string>();
            const probes = candidates.flatMap(windowId => {
              const targetWindow = getDesktopWindowState(windowId);
              if (!targetWindow) return [];
              const hostID = targetWindow.boundConnectionId() ?? selectedID;
              if (!hostID || hosts.has(hostID)) return [];
              const targetRuntime = desktopHostPool.get(hostID);
              const scope = targetRuntime?.captureHostOperation();
              if (!targetRuntime || !scope?.current()) return [];
              hosts.add(hostID);
              const stillOwns = () => revision === linkRevision && scope.current()
                && getDesktopWindowState(windowId) === targetWindow
                && (targetWindow.boundConnectionId() ?? desktopHostPool.selectedConnectionId()) === hostID;
              return [findDeepLinkSession(link, { current: stillOwns, request: scope.request }, targetRuntime.sessions()).then(session =>
                session ? { session, targetWindow, targetRuntime, stillOwns } : null)];
            });
            void Promise.allSettled(probes).then(results => {
              const hits = results.flatMap(result => result.status === 'fulfilled' && result.value?.stillOwns() ? [result.value] : []);
              if (hits.length !== 1) return;
              const { session, targetWindow, targetRuntime } = hits[0];
              const ref = getDesktopWindowRef(targetWindow.windowId);
              ref?.show();
              ref?.focus();
              runWithDesktopWindowState(targetWindow, () => runWithHostRuntime(targetRuntime, () => desktopOpenSession(session)));
            });
            break;
          }
          case 'assistant': {
            const open = (target: Session | ReturnType<typeof assistantChatTarget>) => {
              inWindow(() => desktopOpenSession(target));
            };
            void resolveDeepLinkTarget(link, { current, request: operation.request }, app.sessions(), app.bots(), {
              session: open, assistant: bot => open(assistantChatTarget(bot)),
            }).catch(() => {});
            break;
          }
          case 'open-project': {
            const existing = projects.find(project => normalizePath(project.path) === normalizePath(link.directory));
            if (existing) desktopOpenNewSession(existing, existing.path);
            else void operation.request('/api/projects', 'POST', { path: link.directory }).then(payload => {
              const project = projectsFrom({ projects: [record(unwrap(payload)).project] })[0];
              if (project && current()) inWindow(() => desktopOpenNewSession(project, project.path));
            }).catch(() => {});
            break;
          }
          case 'new-session': {
            const target = link.directory ? normalizePath(link.directory) : '';
            const project = (link.projectId ? projects.find(p => p.id === link.projectId) : undefined)
              ?? projects.find(p => target && [p.path, ...(p.paths ?? [])].some(path => normalizePath(path) === target));
            if (project || !link.directory) {
              desktopOpenNewSession(project, link.directory, link.prompt);
              break;
            }
            const directory = link.directory;
            void operation.request('/api/projects', 'POST', { path: directory }).then(payload => projectsFrom({ projects: [record(unwrap(payload)).project] })[0])
              .catch(() => undefined)
              .then(created => { if (current()) inWindow(() => desktopOpenNewSession(created, directory, link.prompt)); });
            break;
          }
          case 'sessions':
          case 'status': setDesktopState({ activeMainTab: 'chat', sidebarOpen: true }); break;
          case 'settings': desktopOpenSettings({ page: deepLinkSettingsPage(link.section) ?? 'general' }); break;
          case 'changes':
            if (link.path) desktopOpenFileDiff(directory, link.path, link.staged);
            else desktopOpenRightSidebar('git', { toggle: false });
            break;
          case 'view':
            if (link.target === 'files') desktopOpenRightSidebar('files', { toggle: false });
            else if (link.target === 'update') desktopOpenSettings({ page: 'about', target: 'about.check-updates' });
            else desktopOpenSettings({ page: link.target });
            break;
        }
      });
    });
  });
  cleanup(
    registerDesktopHostRuntimeFallback(() => {
      const win = useDesktopWindowState();
      const connId = untracked(win.boundConnectionId) ?? desktopHostPool.selectedConnectionId();
      return connId ? (desktopHostPool.get(connId) ?? null) : null;
    }),
  );

  if (isDesktopAvailable) {
    if (platform.os === 'windows') {
      Tray.set({
        icon: trayMark,
        onClick: restoreDesktopWindow,
        menu: [
          { label: 'GCode', onSelect: restoreDesktopWindow },
          { type: 'separator' },
          { role: 'quit' },
        ],
      });
      Application.setQuitMode('explicit');
      cleanup(() => {
        Application.setQuitMode('platform');
        Tray.set(null);
      });
    }
    effect(() => {
      // Re-sync native application menu whenever language or custom shortcut overrides change.
      language();
      desktopShortcutOverrides();
      const mac = platform.os === 'macos';
      Menu.setApplicationMenu([
        ...(mac
          ? [
              {
                label: 'GCode',
                submenu: [
                  {
                    label: t('sessions.sidebar.footer.actions.aboutGCode'),
                    onSelect: () => runInFocusedDesktopWindow(() => desktopOpenSettings({ page: 'about' })),
                  },
                  {
                    label: t('settings.gcode.about.actions.checkForUpdates'),
                    onSelect: () => runInFocusedDesktopWindow(() => {
                      desktopOpenSettings({ page: 'about', target: 'about.check-updates' });
                      requestClientUpdateCheck();
                    }),
                  },
                  { type: 'separator' as const },
                  {
                    label: t('sessions.sidebar.footer.actions.settings'),
                    shortcut: menuShortcutFor('open_settings'),
                    onSelect: () => runInFocusedDesktopWindow(() => desktopOpenSettings()),
                  },
                  { type: 'separator' as const },
                  { role: 'hide' as const },
                  { role: 'hideOthers' as const },
                  { role: 'showAll' as const },
                  { type: 'separator' as const },
                  { role: 'quit' as const },
                ],
              },
            ]
          : []),
        ...buildDesktopMenus(deferMenuCommand),
      ]);
      if (mac) {
        void native('desktop.dockMenu.set', {
          items: [
            { id: 'new-window', label: t('desktop.dockMenu.newWindow') },
            {},
            { id: 'new-session', label: t('sessions.sidebar.header.actions.newSession') },
            { id: 'new-mini-chat', label: t('settings.gcode.keyboardShortcuts.action.new_mini_chat.label') },
          ],
        }).catch(() => {});
      }
    });

    cleanup(
      host.on('desktop.dockMenu', payload => dockMenuActions[String(record(payload).id)]?.()),
    );

    let quitInProgress = false;
    const performDesktopQuit = async () => {
      if (quitInProgress) return;
      quitInProgress = true;
      cancelDesktopQuitShortcut();
      let approved = false;
      try {
        approved = await prepareDesktopQuit(confirmWindowFileDiscard);
        if (approved) Application.quit();
      } finally {
        if (!approved) {
          quitInProgress = false;
          resumeDesktopQuitShortcut();
          Application.cancelQuitRequest();
        }
      }
    };
    const resolveQuitHintWindowId = (): string | null => {
      const focused = focusedWindow();
      if (focused?.id && focused.state()?.visible !== false) return focused.id;
      const lastFocused = getFocusedDesktopWindowId();
      if (lastFocused && getDesktopWindowRef(lastFocused)?.state()?.visible === true) {
        return lastFocused;
      }
      for (const id of listDesktopWindowIds()) {
        if (getDesktopWindowRef(id)?.state()?.visible === true) return id;
      }
      for (const miniId of listMiniChatWindowOwners().keys()) {
        if (Window.get(miniId)?.state()?.visible === true) return miniId;
      }
      return null;
    };

    cleanup(
      installDesktopQuitShortcutMonitor({
        onQuit: () => void performDesktopQuit(),
        resolveOwner: resolveQuitHintWindowId,
      }),
    );

    // Freeze and persist all open windows + their bound connections before OS closes windows sequentially on Quit.
    cleanup(
      Application.on('quitRequest', async () => {
        await performDesktopQuit();
      }),
    );
    cleanup(
      Application.on('quit', async () => {
        cancelDesktopQuitShortcut();
        await handleDesktopQuitFreeze();
      }),
    );
    cleanup(
      Application.on('reopen', restoreDesktopWindow),
    );
    cleanup(
      Application.on('secondInstance', restoreDesktopWindow),
    );
  }

  return (
    <View style={{ flex: 1, width: '100%', height: '100%' }}>
      <DesktopWindowRoot windowId="main" isPrimaryWindow />
      <If when={isDesktopAvailable}>
        <Each of={secondaryDesktopWindowIds()} key={id => id}>
          {windowId => {
            const id = windowId();
            const mac = platform.os === 'macos';
            const owner = getDesktopWindowState(id);
            const savedPlacement = untracked(() => owner?.placement());
            const position = untracked(() => {
              if (savedPlacement) return 'center' as const;
              const visible = listDesktopWindowIds().flatMap(other => {
                const state = other === id ? null : getDesktopWindowRef(other)?.state();
                return state?.visible && !state.minimized ? [state] : [];
              });
              const display = (visible.find(w => w.focused) ?? visible[0])?.display;
              if (!display) return 'center' as const;
              return newWorkspacePosition(display.visibleBounds, visible.map(w => w.bounds));
            });
            return (
              <Window
                id={id}
                open
                closeOnPress={false}
                title={host.params.devMode === true ? 'GCode Dev' : 'GCode'}
                defaultSize={WORKSPACE_WINDOW_SIZE}
                minSize={{ width: 900, height: 600 }}
                defaultPosition={position}
                restoreBounds={!!savedPlacement}
                {...(mac ? { backdrop: 'sidebar' as const } : {})}
                titleBar={{
                  style: 'hidden',
                  height: DESKTOP_GEOMETRY.headerHeight,
                  controlsOffset: mac ? {
                    x: 16,
                    y: Math.max(8, Math.round(DESKTOP_GEOMETRY.headerHeight / 2 - 7)),
                  } : null,
                }}
                ref={node => {
                  registerDesktopWindowRef(id, node);
                  if (savedPlacement) {
                    try {
                      node.setPlacement(savedPlacement as WindowPlacement);
                    } catch {
                      // Ignore stale placements on altered displays.
                    }
                  }
                }}
                onFocusChange={e => {
                  const focused = Boolean(e.focused);
                  const target = getDesktopWindowState(id);
                  const wasFocused = target ? untracked(target.windowFocused) : false;
                  target?.windowFocused.set(focused);
                  if (focused) {
                    setFocusedDesktopWindowId(id);
                    if (!wasFocused) desktopRevalidateGitStatus(id);
                  } else {
                    cancelDesktopQuitShortcut(id);
                  }
                }}
                onBoundsChange={() => {
                  syncDesktopWindowPlacement(id);
                  void persistDesktopWindowSession();
                }}
                onOpenChange={e => {
                  if (!e.open) {
                    cancelDesktopQuitShortcut(id);
                    if (owner) closeDesktopMainWindow(id, owner);
                  }
                }}
              >
                <DesktopWindowRoot windowId={id} isPrimaryWindow={false} />
              </Window>
            );
          }}
        </Each>
      </If>
    </View>
  );
}
