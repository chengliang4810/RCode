import { batch, cleanup, computed, effect, host, Scroll, Text, untracked, View } from 'nsh';
import { Button, Terminal, type TerminalRef } from 'nsh/base';
import { Icon } from './Icon';
import { t } from './i18n';
import { createActive, createDebouncedCallback, createKeySet, createStore, createTimeout } from './kit';
import { record, text } from './model';
import { app } from './state';
import { nativeAppearance } from './appearance';
import {
  DESKTOP_BTN_TRANSITION,
  DESKTOP_CLOSE_ACTIVE_STYLE,
  DESKTOP_ICON_SPRING_ACTIVE_STYLE,
  DESKTOP_SOLID_ACTIVE_STYLE,
  DesktopSpinner,
  desktopCloseButtonHoverStyle,
  desktopIconSpringHoverStyle,
  desktopSpringTransition,
} from './desktop-motion';
import {
  desktopRevalidateGitStatus,
  desktopTerminalScopeKey,
  useDesktopWindowState,
  useDesktopWindowActions,
} from './desktop-state';
import {
  desktopElevatedPaneStyle,
  desktopPalette,
} from './desktop-theme';
import {
  isDesktopTerminalFocused,
  setDesktopTerminalFocused,
  subscribeDesktopShortcutCommand,
} from './desktop-shortcuts';

type DesktopTerminalTab = {
  id: string;
  kind: 'pty';
  scopeKey: string;
  sessionId: string | null;
  title: string;
  directory: string;
  status: 'connecting' | 'reconnecting' | 'ready' | 'closed' | 'error';
  error?: string;
};

let termCounter = 0;
const MAX_PENDING_PTY_CHUNKS = 128;
const FOCUS_RECLAIM_TIMEOUT_MS = 500;

function pathBasename(value: string): string {
  const parts = value.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] || value;
}

/**
 * Electron-aligned Bottom Terminal Dock powered by NSH 0.8.0's native Rust `Terminal` (vte):
 * - Interactive PTY tabs use the desktop host locally and authenticated WS v2 on paired hosts.
 */
export function DesktopTerminalDock(props?: { sidebar?: { id: string; directory: string; selected: () => boolean } }) {
  const sidebar = props?.sidebar;
  const focusOwner = sidebar?.id ?? 'bottom';
  const isOpen = () => sidebar ? sidebar.selected() : desktopState.bottomTerminalOpen();
  const {
    desktopCurrentDirectory,
    desktopShowToast,
    desktopState,
    desktopToggleBottomTerminal,
    schedulePersistDesktopLayout,
  } = useDesktopWindowActions();
  const p = () => desktopPalette();
  const ownerWindowId = useDesktopWindowState().windowId;
  const [dock, setDock] = createStore<{
    tabs: DesktopTerminalTab[];
    activeIdByScope: Record<string, string | null>;
  }>({
    tabs: [],
    activeIdByScope: {},
  });
  const hoveredTabs = createKeySet<string>();
  const alive = createActive(undefined, false);
  const focusTimer = createTimeout();
  const connectTimer = createTimeout();
  const refs = new Map<string, TerminalRef>();
  const pendingBuffers = new Map<string, string[]>();
  const lastSizeByTab = new Map<string, { cols: number; rows: number }>();
  const pendingResizes = new Map<string, { sessionId: string; cols: number; rows: number }>();
  const pendingConnects = new Map<string, { cwd: string; dueAt: number }>();
  const scopeTabSeq = new Map<string, number>();
  let connEpoch = 0;
  let reclaimingFocus = false;
  let focusLostWhileReclaiming = false;
  const reclaimTimer = createTimeout();
  let suppressAutoFocusScope: string | null = null;

  // A tab handoff (close, switch, spawn) briefly leaves the dock without focus; hold the terminal-focused
  // state until the focus actually returns (`onFocusIn`), not for a fixed frame that a late `onFocusOut` can outlive.
  function beginFocusReclaim() {
    if (!reclaimingFocus) focusLostWhileReclaiming = false;
    reclaimingFocus = true;
    reclaimTimer.schedule(() => {
      if (!reclaimingFocus) return;
      const lost = focusLostWhileReclaiming;
      endFocusReclaim();
      if (lost) setDesktopTerminalFocused(false, ownerWindowId, focusOwner);
    }, FOCUS_RECLAIM_TIMEOUT_MS);
  }

  function endFocusReclaim() {
    reclaimingFocus = false;
    focusLostWhileReclaiming = false;
    reclaimTimer.clear();
  }


  const flushResizes = createDebouncedCallback(() => {
    if (!alive() || !host.available()) {
      pendingResizes.clear();
      return;
    }
    const scope = app.runtimeScope();
    const entries = [...pendingResizes.values()];
    pendingResizes.clear();
    for (const { sessionId, cols, rows } of entries) {
      void host
        .call('terminal.resize', {
          expectedHost: scope,
          sessionId,
          cols,
          rows,
        })
        .catch(() => {});
    }
  }, 60);

  function patchTabs(
    match: (item: DesktopTerminalTab) => boolean,
    patch: Partial<DesktopTerminalTab> | ((item: DesktopTerminalTab) => DesktopTerminalTab),
  ) {
    setDock('tabs', prev =>
      prev.map(item => {
        if (!match(item)) return item;
        return typeof patch === 'function' ? patch(item) : { ...item, ...patch };
      }),
    );
  }

  function scheduleNextPendingConnect() {
    connectTimer.clear();
    if (!pendingConnects.size) return;
    let earliest = Infinity;
    for (const entry of pendingConnects.values()) {
      if (entry.dueAt < earliest) earliest = entry.dueAt;
    }
    connectTimer.schedule(() => {
      if (!alive()) return;
      const now = Date.now();
      const ready: Array<[string, string]> = [];
      for (const [id, entry] of pendingConnects) {
        if (entry.dueAt <= now) {
          pendingConnects.delete(id);
          ready.push([id, entry.cwd]);
        }
      }
      for (const [id, cwd] of ready) void connectTab(id, cwd);
      scheduleNextPendingConnect();
    }, Math.max(0, earliest - Date.now()));
  }

  function clearScheduledWork() {
    focusTimer.clear();
    connectTimer.clear();
    pendingConnects.clear();
    flushResizes.cancel();
    pendingResizes.clear();
    lastSizeByTab.clear();
  }

  function detachAllTabs() {
    if (!host.available()) return;
    for (const tab of untracked(dock.tabs)) {
      if (tab.kind === 'pty' && tab.sessionId) {
        void host.call('terminal.detach', { sessionId: tab.sessionId }).catch(() => {});
      }
    }
  }

  const directory = computed(() => sidebar?.directory ?? desktopCurrentDirectory(app.projects()));
  const scopeKey = computed(() =>
    sidebar?.id ?? desktopTerminalScopeKey(desktopState.activeChat(), desktopState.draftDirectory()),
  );
  const currentTabs = computed(() => {
    const scope = scopeKey();
    return dock.tabs().filter(item => item.scopeKey === scope);
  });
  const activeId = computed(() => {
    const scope = scopeKey();
    const scoped = currentTabs();
    const preferred = dock.activeIdByScope()[scope] ?? null;
    if (preferred && scoped.some(item => item.id === preferred)) return preferred;
    return scoped[0]?.id ?? null;
  });
  const activeTab = computed(() => {
    const id = activeId();
    return currentTabs().find(item => item.id === id) ?? currentTabs()[0] ?? null;
  });

  function setActiveIdForScope(scope: string, tabId: string | null) {
    setDock('activeIdByScope', prev => {
      if (tabId === null) {
        if (!(scope in prev)) return prev;
        const next = { ...prev };
        delete next[scope];
        return next;
      }
      if (prev[scope] === tabId) return prev;
      return { ...prev, [scope]: tabId };
    });
  }

  function writeToTabById(tabId: string, data: string, capChunks: number | null = MAX_PENDING_PTY_CHUNKS) {
    const ref = refs.get(tabId);
    if (ref) {
      ref.write(data);
    } else {
      const buf = pendingBuffers.get(tabId) ?? [];
      if (capChunks !== null && buf.length >= capChunks) buf.shift();
      buf.push(data);
      pendingBuffers.set(tabId, buf);
    }
  }

  function writeToTab(sessionId: string, data: string) {
    const tab = untracked(dock.tabs).find(item => item.kind === 'pty' && item.sessionId === sessionId);
    if (!tab) return;
    writeToTabById(tab.id, data, MAX_PENDING_PTY_CHUNKS);
  }

  const unsub = host.on('terminal.event', raw => {
    if (!alive()) return;
    const msg = record(raw);
    const sid = text(msg.sessionId);
    const hostID = text(msg.hostID);
    const activeHostID = app.connection()?.id;
    if (hostID && activeHostID && hostID !== activeHostID) return;
    const ev = record(msg.event);
    const evType = text(ev.type);
    if (!sid) return;
    if (evType === 'ready' || evType === 'connected') {
      const target = untracked(dock.tabs).find(item => item.kind === 'pty' && item.sessionId === sid);
      if (target && target.status !== 'ready') {
        patchTabs(item => item.kind === 'pty' && item.sessionId === sid, { status: 'ready', error: undefined });
        const measured = lastSizeByTab.get(target.id);
        if (measured && (target.status === 'reconnecting' || measured.cols !== 100 || measured.rows !== 24)) {
          scheduleResize(target.id, sid, measured.cols, measured.rows, true);
        }
        if (
          untracked(activeTab)?.id === target.id &&
          isOpen() &&
          desktopState.activeMainTab() === 'chat' &&
          suppressAutoFocusScope !== untracked(scopeKey)
        ) {
          refs.get(target.id)?.focus();
        }
      }
    } else if (evType === 'data' || evType === 'output') {
      const chunk = text(ev.data);
      const target = untracked(dock.tabs).find(item => item.kind === 'pty' && item.sessionId === sid);
      if (target && target.status === 'connecting') {
        patchTabs(item => item.kind === 'pty' && item.sessionId === sid, { status: 'ready', error: undefined });
      }
      if (chunk) writeToTab(sid, chunk);
    } else if (evType === 'reconnecting') {
      patchTabs(
        item => item.kind === 'pty' && item.sessionId === sid && (item.status === 'ready' || item.status === 'connecting'),
        { status: 'reconnecting' },
      );
    } else if (evType === 'error') {
      const errText = text(ev.message) || text(ev.code) || t('terminalView.error.startSessionFailed');
      if (ev.fatal === true) {
        patchTabs(item => item.kind === 'pty' && item.sessionId === sid, { status: 'error', error: errText });
      }
    } else if (evType === 'closed' || evType === 'exit') {
      patchTabs(item => item.kind === 'pty' && item.sessionId === sid, { status: 'closed' });
    }
  });
  cleanup(unsub);

  async function connectTab(localId: string, cwd: string) {
    const myEpoch = connEpoch;
    const isTabLive = () =>
      alive() && myEpoch === connEpoch && untracked(dock.tabs).some(tab => tab.id === localId);
    const scope = app.runtimeScope();
    if (!scope || !host.available()) {
      if (!alive() || myEpoch !== connEpoch) return;
      patchTabs(item => item.id === localId, {
        status: 'error',
        error: t('terminalView.error.startSessionFailed'),
      });
      return;
    }

    const size = lastSizeByTab.get(localId) ?? { cols: 100, rows: 24 };
    let createdSessionId = '';
    try {
      const created = record(
        await host.call('terminal.create', {
          expectedHost: scope,
          cwd,
          cols: size.cols,
          rows: size.rows,
        }),
      );
      const sid = text(created.sessionId) || text(created.id) || text(record(created.data).sessionId);
      createdSessionId = sid;
      if (!isTabLive()) {
        if (sid && host.available()) {
          void host.call('terminal.close', { sessionId: sid }).catch(() => undefined);
        }
        return;
      }
      if (!sid) throw new Error('terminal_create_failed');
      patchTabs(item => item.id === localId, { sessionId: sid, error: undefined });
      await host.call('terminal.attach', {
        expectedHost: scope,
        sessionId: sid,
      });
      if (!isTabLive()) {
        if (host.available()) {
          void host.call('terminal.close', { sessionId: sid }).catch(() => undefined);
        }
        return;
      }
      patchTabs(item => item.id === localId && item.status === 'connecting', {
        status: 'ready',
        error: undefined,
      });
      const measured = lastSizeByTab.get(localId);
      if (measured && (measured.cols !== size.cols || measured.rows !== size.rows)) {
        scheduleResize(localId, sid, measured.cols, measured.rows, true);
      }
      if (
        untracked(activeTab)?.id === localId &&
        isOpen() &&
        desktopState.activeMainTab() === 'chat' &&
        suppressAutoFocusScope !== untracked(scopeKey)
      ) {
        refs.get(localId)?.focus();
      }
    } catch (err) {
      if (!isTabLive()) {
        if (createdSessionId && host.available()) {
          void host.call('terminal.close', { sessionId: createdSessionId }).catch(() => undefined);
        }
        return;
      }
      patchTabs(item => item.id === localId, {
        status: 'error',
        error: String(err).includes('terminal_create_http_501')
          ? t('terminalView.error.startSessionFailed')
          : err instanceof Error ? err.message : String(err),
      });
    }
  }

  function scheduleFocusTab(tabId: string, targetScope: string, delayMs = 16) {
    focusTimer.schedule(() => {
      if (
        !alive() ||
        !isOpen() ||
        desktopState.activeMainTab() !== 'chat' ||
        untracked(scopeKey) !== targetScope ||
        suppressAutoFocusScope === targetScope ||
        untracked(activeId) !== tabId
      ) {
        return;
      }
      refs.get(tabId)?.focus();
    }, delayMs);
  }

  async function spawnTab(targetScope = untracked(scopeKey)) {
    const cwd = directory() || '.';
    const localId = `term-${++termCounter}`;
    const nextSeq = (scopeTabSeq.get(targetScope) ?? 0) + 1;
    scopeTabSeq.set(targetScope, nextSeq);
    const shouldFocus =
      targetScope === untracked(scopeKey) &&
      suppressAutoFocusScope !== targetScope;
    if (shouldFocus) {
      beginFocusReclaim();
      setDesktopTerminalFocused(true, ownerWindowId, focusOwner);
    }
    const nextTab: DesktopTerminalTab = {
      id: localId,
      kind: 'pty',
      scopeKey: targetScope,
      sessionId: null,
      title: `${t('layout.mainTab.terminal')} ${nextSeq}`,
      directory: cwd,
      status: 'connecting',
    };
    setDock(prev => ({
      ...prev,
      tabs: [...prev.tabs, nextTab],
      activeIdByScope: { ...prev.activeIdByScope, [targetScope]: localId },
    }));
    if (shouldFocus) {
      scheduleFocusTab(localId, targetScope, 16);
    }
    pendingConnects.set(localId, { cwd, dueAt: Date.now() + 180 });
    scheduleNextPendingConnect();
  }

  async function restartTab(tab: DesktopTerminalTab) {
    if (pendingConnects.delete(tab.id)) scheduleNextPendingConnect();
    pendingResizes.delete(tab.id);
    if (tab.sessionId && host.available()) {
      void host
        .call('terminal.close', {
          expectedHost: app.runtimeScope(),
          sessionId: tab.sessionId,
        })
        .catch(() => undefined);
    }
    refs.get(tab.id)?.reset();
    pendingBuffers.delete(tab.id);
    patchTabs(item => item.id === tab.id, {
      sessionId: null,
      status: 'connecting',
      error: undefined,
    });
    await connectTab(tab.id, tab.directory || directory() || '.');
  }

  function closeTerminalDock() {
    endFocusReclaim();
    focusTimer.clear();
    setDesktopTerminalFocused(false, ownerWindowId, focusOwner);
    batch(() => {
      desktopState.bottomTerminalOpen.set(false);
      desktopState.bottomTerminalExpanded.set(false);
    });
    schedulePersistDesktopLayout();
  }

  async function closeTab(tab: DesktopTerminalTab) {
    const tabScope = tab.scopeKey;
    const isCurrentScope = tabScope === untracked(scopeKey);
    const currentScopeActiveId = untracked(dock.activeIdByScope)[tabScope] ?? (isCurrentScope ? untracked(activeId) : null);
    const wasActive = currentScopeActiveId === tab.id;
    const wasFocused = isCurrentScope && untracked(() => isDesktopTerminalFocused(ownerWindowId));
    refs.delete(tab.id);
    pendingBuffers.delete(tab.id);
    lastSizeByTab.delete(tab.id);
    hoveredTabs.delete(tab.id);
    if (pendingConnects.delete(tab.id)) scheduleNextPendingConnect();
    pendingResizes.delete(tab.id);
    const remaining = untracked(dock.tabs).filter(item => item.id !== tab.id);
    const scopeRemaining = remaining.filter(item => item.scopeKey === tabScope);
    const nextScopeActiveId = wasActive ? (scopeRemaining.at(-1)?.id ?? null) : currentScopeActiveId;
    if (scopeRemaining.length > 0 && wasActive && wasFocused) {
      beginFocusReclaim();
    }
    setDock(prev => {
      const nextMap = { ...prev.activeIdByScope };
      if (scopeRemaining.length === 0) {
        delete nextMap[tabScope];
      } else if (wasActive) {
        nextMap[tabScope] = nextScopeActiveId;
      }
      return {
        ...prev,
        tabs: remaining,
        activeIdByScope: nextMap,
      };
    });
    if (tab.kind === 'pty' && tab.sessionId && host.available()) {
      void host
        .call('terminal.close', {
          expectedHost: app.runtimeScope(),
          sessionId: tab.sessionId,
        })
        .catch(() => {});
    }
    if (scopeRemaining.length === 0) {
      if (isCurrentScope) closeTerminalDock();
    } else if (isCurrentScope && wasActive && wasFocused && nextScopeActiveId) {
      refs.get(nextScopeActiveId)?.focus();
      scheduleFocusTab(nextScopeActiveId, tabScope, 16);
    }
  }

  function scheduleResize(tabId: string, sessionId: string | null, cols: number, rows: number, force = false) {
    const prev = lastSizeByTab.get(tabId);
    if (!force && prev && prev.cols === cols && prev.rows === rows) return;
    lastSizeByTab.set(tabId, { cols, rows });
    const pendingConnect = pendingConnects.get(tabId);
    if (pendingConnect && !sessionId) {
      pendingConnects.delete(tabId);
      scheduleNextPendingConnect();
      void connectTab(tabId, pendingConnect.cwd);
      return;
    }
    if (!sessionId || !host.available()) return;
    pendingResizes.set(tabId, { sessionId, cols, rows });
    flushResizes.run();
  }

  // Clear terminal tabs when Host connection switches
  let lastConnKey = '';
  effect(() => {
    const conn = app.connection();
    const key = conn ? `${conn.id}:${conn.authorizationID ?? ''}` : '';
    if (lastConnKey && key !== lastConnKey) {
      connEpoch++;
      untracked(() => {
        clearScheduledWork();
        detachAllTabs();
        setDock.reset();
        scopeTabSeq.clear();
        hoveredTabs.clear();
        refs.clear();
        pendingBuffers.clear();
      });
    }
    lastConnKey = key;
  });

  let prevTerminalOpen = false;
  let prevTerminalScope = untracked(scopeKey);
  effect(() => {
    const open = isOpen();
    const visible = desktopState.activeMainTab() === 'chat';
    const expanded = !sidebar && desktopState.bottomTerminalExpanded();
    const scope = scopeKey();
    const curId = activeId();
    const scopeChanged = scope !== prevTerminalScope;
    const justOpened = open && !prevTerminalOpen;
    prevTerminalOpen = open;
    prevTerminalScope = scope;
    focusTimer.clear();
    if (!open || !visible) {
      untracked(() => {
        suppressAutoFocusScope = null;
        endFocusReclaim();
        setDesktopTerminalFocused(false, ownerWindowId, focusOwner);
        if (curId) refs.get(curId)?.node?.blur();
      });
      return;
    }
    if (expanded) {
      suppressAutoFocusScope = null;
    } else if (scopeChanged) {
      // Restoring a session's open terminal must not steal focus from the newly active session's composer.
      suppressAutoFocusScope = scope;
      endFocusReclaim();
      setDesktopTerminalFocused(false, ownerWindowId, focusOwner);
    } else if (justOpened) {
      suppressAutoFocusScope = null;
    }
    untracked(() => {
      if (currentTabs().length === 0) {
        void spawnTab(scope);
      } else if (curId && suppressAutoFocusScope !== scope) {
        scheduleFocusTab(curId, scope, 16);
      }
    });
  });

  if (!sidebar) cleanup(
    subscribeDesktopShortcutCommand((cmd, targetWindowId) => {
      if (!alive()) return;
      if (targetWindowId && targetWindowId !== ownerWindowId) return;
      if (cmd === 'open-new-terminal') {
        suppressAutoFocusScope = null;
        const targetScope = untracked(scopeKey);
        void spawnTab(targetScope);
        if (!isOpen()) {
          batch(() => {
            desktopState.bottomTerminalOpen.set(true);
            desktopState.activeMainTab.set('chat');
          });
          schedulePersistDesktopLayout();
        }
        return;
      }
      if (!isOpen()) return;
      if (cmd === 'close-terminal-tab') {
        const current = untracked(activeTab);
        if (current) {
          void closeTab(current);
        } else {
          closeTerminalDock();
        }
        return;
      }
      if (cmd === 'new-terminal-tab') {
        suppressAutoFocusScope = null;
        void spawnTab();
        return;
      }
      if (cmd === 'previous-terminal-tab' || cmd === 'next-terminal-tab') {
        suppressAutoFocusScope = null;
        const scope = untracked(scopeKey);
        const list = untracked(currentTabs);
        if (list.length <= 1) return;
        const idx = list.findIndex(item => item.id === untracked(activeId));
        const delta = cmd === 'next-terminal-tab' ? 1 : -1;
        const nextTab = list[((idx >= 0 ? idx : 0) + delta + list.length) % list.length];
        if (nextTab) {
          beginFocusReclaim();
          setDesktopTerminalFocused(true, ownerWindowId, focusOwner);
          setActiveIdForScope(scope, nextTab.id);
          refs.get(nextTab.id)?.focus();
          scheduleFocusTab(nextTab.id, scope, 16);
        }
      }
    }),
  );

  cleanup(() => {
    endFocusReclaim();
    setDesktopTerminalFocused(false, ownerWindowId, focusOwner);
    clearScheduledWork();
    if (sidebar) {
      for (const tab of untracked(dock.tabs)) {
        if (tab.sessionId && host.available()) {
          void host.call('terminal.close', { expectedHost: app.runtimeScope(), sessionId: tab.sessionId }).catch(() => {});
        }
      }
    } else {
      detachAllTabs();
    }
    scopeTabSeq.clear();
    hoveredTabs.clear();
    refs.clear();
    pendingBuffers.clear();
  });

  return (
    <View
      testID={sidebar ? 'desktop-sidebar-terminal' : 'desktop-terminal-dock'}
      onPressDown={() => {
        suppressAutoFocusScope = null;
        endFocusReclaim();
        setDesktopTerminalFocused(true, ownerWindowId, focusOwner);
      }}
      onFocusIn={() => {
        suppressAutoFocusScope = null;
        endFocusReclaim();
        setDesktopTerminalFocused(true, ownerWindowId, focusOwner);
      }}
      onFocusOut={() => {
        if (reclaimingFocus) {
          focusLostWhileReclaiming = true;
          return;
        }
        setDesktopTerminalFocused(false, ownerWindowId, focusOwner);
        desktopRevalidateGitStatus(ownerWindowId);
      }}
      style={{
        flex: 1,
        backgroundColor: p().background,
        ...(!sidebar ? { paddingHorizontal: 8, paddingBottom: 8, paddingTop: 4 } : {}),
        flexDirection: 'column',
      }}
    >
      <View
        style={{
          flex: 1,
          ...(sidebar ? {} : typeof desktopElevatedPaneStyle === 'function'
            ? desktopElevatedPaneStyle(14)
            : { borderRadius: 14, backgroundColor: p().card }),
          overflow: 'hidden',
          flexDirection: 'column',
        }}
      >
      <If when={!sidebar}>
      <View
        style={{
          height: 36,
          flexShrink: 0,
          paddingHorizontal: 12,
          flexDirection: 'row',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: 8,
        }}
      >
        <View style={{ flex: 1, minWidth: 0, flexDirection: 'row', alignItems: 'center', gap: 4 }}>
          <Scroll
            horizontal
            style={{ flexShrink: 1, minWidth: 0 }}
            contentStyle={{ flexDirection: 'row', alignItems: 'center', gap: 4 }}
          >
            <View style={{ flexDirection: 'row', alignItems: 'center', gap: 4 }}>
              <Each of={currentTabs()} key={tab => tab.id}>
                {tabAccessor => {
                  const tab = () => tabAccessor();
                  const selected = () => activeTab()?.id === tab().id;
                  const connecting = () =>
                    tab().kind === 'pty' && (tab().status === 'connecting' || tab().status === 'reconnecting');
                  return (
                    <View
                      onMouseEnter={() => hoveredTabs.add(tab().id)}
                      onMouseLeave={() => hoveredTabs.delete(tab().id)}
                      style={{
                        height: 26,
                        maxWidth: 210,
                        flexShrink: 0,
                        overflow: 'hidden',
                        paddingLeft: 4,
                        paddingRight: 4,
                        borderRadius: 6,
                        flexDirection: 'row',
                        alignItems: 'center',
                        gap: 4,
                        backgroundColor: selected()
                          ? p().selection
                          : hoveredTabs.has(tab().id)
                            ? p().hover
                            : 'transparent',
                        ...DESKTOP_BTN_TRANSITION,
                      }}
                    >
                      <Button
                        testID={`desktop-terminal-tab-${tab().id}`}
                        style={{
                          height: 24,
                          flexShrink: 1,
                          minWidth: 0,
                          paddingHorizontal: 4,
                          backgroundColor: 'transparent',
                          flexDirection: 'row',
                          alignItems: 'center',
                          gap: 5,
                          ...DESKTOP_BTN_TRANSITION,
                        }}
                        hoverStyle={{ backgroundColor: 'transparent' }}
                        activeStyle={DESKTOP_SOLID_ACTIVE_STYLE}
                        onPress={() => {
                          suppressAutoFocusScope = null;
                          beginFocusReclaim();
                          setDesktopTerminalFocused(true, ownerWindowId, focusOwner);
                          const current = tab();
                          setActiveIdForScope(current.scopeKey, current.id);
                          refs.get(current.id)?.focus();
                          scheduleFocusTab(current.id, current.scopeKey, 16);
                        }}
                      >
                            <If
                              when={connecting()}
                              else={
                                <Icon
                                  name="terminal-box"
                                  size={12}
                                  color={selected() ? p().foreground : p().mutedForeground}
                                />
                              }
                            >
                              <DesktopSpinner
                                size={12}
                                color={selected() ? p().foreground : p().mutedForeground}
                              />
                            </If>
                        <Text
                          style={{
                            fontSize: 12,
                            color: selected() ? p().foreground : p().mutedForeground,
                            flexShrink: 1,
                            minWidth: 0,
                            maxWidth: 145,
                            numberOfLines: 1,
                            textOverflow: 'ellipsis',
                          }}
                        >
                          {tab().title}
                        </Text>
                      </Button>
                      <Button
                        accessibilityLabel={t('terminalView.tabs.closeTabTitle')}
                        style={{
                          width: 16,
                          height: 16,
                          flexShrink: 0,
                          borderRadius: 4,
                          alignItems: 'center',
                          justifyContent: 'center',
                          ...DESKTOP_BTN_TRANSITION,
                        }}
                        hoverStyle={{ backgroundColor: p().hover }}
                        activeStyle={DESKTOP_SOLID_ACTIVE_STYLE}
                        onPress={() => { void closeTab(tab()); }}
                      >
                        <Icon name="close" size={11} color={p().mutedForeground} />
                      </Button>
                    </View>
                  );
                }}
              </Each>
            </View>
          </Scroll>

          <Button
            testID="desktop-terminal-new-tab"
            accessibilityLabel={t('terminalView.tabs.newTabTitle')}
            style={{
              width: 26,
              height: 26,
              flexShrink: 0,
              borderRadius: 6,
              alignItems: 'center',
              justifyContent: 'center',
              ...desktopSpringTransition(),
            }}
            hoverStyle={desktopIconSpringHoverStyle()}
            activeStyle={DESKTOP_ICON_SPRING_ACTIVE_STYLE}
            onPress={() => {
              suppressAutoFocusScope = null;
              void spawnTab();
            }}
          >
            <Icon name="add" size={14} color={p().mutedForeground} />
          </Button>
        </View>

        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 4 }}>
          <Button
            accessibilityLabel={
              desktopState.bottomTerminalExpanded()
                ? t('terminalView.bottomDock.restoreAria')
                : t('terminalView.bottomDock.expandAria')
            }
            style={{
              width: 28,
              height: 28,
              borderRadius: 6,
              alignItems: 'center',
              justifyContent: 'center',
              ...desktopSpringTransition(),
            }}
            hoverStyle={desktopIconSpringHoverStyle()}
            activeStyle={DESKTOP_ICON_SPRING_ACTIVE_STYLE}
            onPress={() => {
              desktopState.bottomTerminalExpanded.set(!desktopState.bottomTerminalExpanded());
            }}
          >
            <Icon
              name={desktopState.bottomTerminalExpanded() ? 'fullscreen-exit' : 'fullscreen'}
              size={15}
              color={p().mutedForeground}
            />
          </Button>
          <Button
            testID="desktop-terminal-close"
            accessibilityLabel={t('terminalView.bottomDock.closeAria')}
            style={{
              width: 28,
              height: 28,
              borderRadius: 7,
              alignItems: 'center',
              justifyContent: 'center',
              ...desktopSpringTransition(),
            }}
            hoverStyle={desktopCloseButtonHoverStyle(false)}
            activeStyle={DESKTOP_CLOSE_ACTIVE_STYLE}
            onPress={desktopToggleBottomTerminal}
          >
            <Icon name="close" size={15} color={p().mutedForeground} />
          </Button>
        </View>
      </View>
      </If>

      {/* Active Terminal Viewport */}
      <View
        testID="desktop-terminal-viewport"
        onPressDown={() => {
          endFocusReclaim();
          setDesktopTerminalFocused(true, ownerWindowId, focusOwner);
        }}
        style={{
          flex: 1,
          paddingLeft: 16,
          paddingRight: 6,
          paddingTop: 8,
          paddingBottom: 12,
          backgroundColor: p().background,
        }}
      >
        <Each of={dock.tabs()} key={tab => tab.id}>
          {tabAccessor => {
            const tab = () => tabAccessor();
            const isSelected = () => tab().scopeKey === scopeKey() && activeTab()?.id === tab().id;
            return (
              <View style={{ flex: 1, position: 'relative', display: isSelected() ? 'flex' : 'none', flexDirection: 'column' }}>
                {/* PTY Connecting Overlay */}
                <If when={(tab().status === 'connecting' || tab().status === 'reconnecting')}>
                  <View
                    style={{
                      position: 'absolute',
                      top: 0,
                      right: 0,
                      bottom: 0,
                      left: 0,
                      zIndex: 5,
                      pointerEvents: 'none',
                      alignItems: 'center',
                      justifyContent: 'center',
                      flexDirection: 'row',
                      gap: 8,
                    }}
                  >
                    <DesktopSpinner size={12} color={p().mutedForeground} />
                    <Text style={{ fontSize: 12, color: p().mutedForeground }}>
                      {tab().status === 'reconnecting'
                        ? t('layout.browserProvider.status.reconnecting')
                        : t('mobile.connect.connecting')}
                    </Text>
                  </View>
                </If>

                {/* PTY Exited Banner */}
                <If when={tab().status === 'closed'}>
                  <View
                    style={{
                      flexShrink: 0,
                      paddingHorizontal: 10,
                      paddingVertical: 6,
                      marginBottom: 8,
                      borderRadius: 8,
                      backgroundColor: p().card,
                      borderWidth: 1,
                      borderColor: p().border,
                      flexDirection: 'row',
                      alignItems: 'center',
                      justifyContent: 'space-between',
                    }}
                  >
                    <Text style={{ fontSize: 12, color: p().mutedForeground }}>
                      {t('terminalView.error.sessionEnded')}
                    </Text>
                    <Button
                      style={{
                        height: 24,
                        paddingHorizontal: 10,
                        borderRadius: 6,
                        backgroundColor: p().buttonSolid,
                        alignItems: 'center',
                        justifyContent: 'center',
                        ...DESKTOP_BTN_TRANSITION,
                      }}
                      hoverStyle={{ backgroundColor: p().buttonSolidHover }}
                      activeStyle={DESKTOP_SOLID_ACTIVE_STYLE}
                      onPress={() => { void restartTab(tab()); }}
                    >
                      <Text style={{ fontSize: 11, fontWeight: '500', color: p().foreground }}>
                        {t('terminalView.actions.hardRestart')}
                      </Text>
                    </Button>
                  </View>
                </If>

                {/* PTY Error State */}
                <If when={tab().status === 'error'}>
                  <View style={{ flex: 1, alignItems: 'center', justifyContent: 'center', gap: 8 }}>
                    <Text style={{ fontSize: 13, color: p().error }}>{tab().error || t('terminalView.error.startSessionFailed')}</Text>
                    <Button
                      style={{
                        height: 30,
                        paddingHorizontal: 12,
                        borderRadius: 8,
                        backgroundColor: p().buttonSolid,
                        alignItems: 'center',
                        justifyContent: 'center',
                        ...DESKTOP_BTN_TRANSITION,
                      }}
                      hoverStyle={{ backgroundColor: p().buttonSolidHover }}
                      activeStyle={DESKTOP_SOLID_ACTIVE_STYLE}
                      onPress={() => { void restartTab(tab()); }}
                    >
                      <Text style={{ fontSize: 12, color: p().foreground }}>
                        {t('terminalView.actions.retry')}
                      </Text>
                    </Button>
                  </View>
                </If>

                {/* Native NSH <Terminal> Surface */}
                <If when={tab().status !== 'error'}>
                  <Terminal
                    testID={`desktop-terminal-surface-${tab().id}`}
                    ref={r => {
                      refs.set(tab().id, r);
                      const queued = pendingBuffers.get(tab().id);
                      if (queued?.length) {
                        for (const chunk of queued) r.write(chunk);
                        pendingBuffers.delete(tab().id);
                      }
                      if (
                        isSelected() &&
                        isOpen() &&
                        desktopState.activeMainTab() === 'chat' &&
                        suppressAutoFocusScope !== untracked(scopeKey)
                      ) {
                        r.focus();
                      }
                    }}
                    scrollback={10000}
                    fontSize={nativeAppearance.current()?.terminalFontSize ?? 12}
                    lineHeight={Math.round((nativeAppearance.current()?.terminalFontSize ?? 12) * 1.55)}
                    cursorStyle={{ width: 2, backgroundColor: p().foreground }
                    }
                    style={{ flex: 1, backgroundColor: p().background }}
                    onTitleChange={e => {
                      const nextTitle = e.title?.trim();
                      if (!nextTitle) return;
                      patchTabs(item => item.id === tab().id, { title: nextTitle });
                    }}
                    onData={e => {
                      const current = tab();
                      if (
                        current.kind !== 'pty' ||
                        !current.sessionId ||
                        current.status === 'reconnecting' ||
                        current.status === 'closed' ||
                        current.status === 'error' ||
                        !host.available()
                      ) {
                        return;
                      }
                      void host
                        .call('terminal.input', {
                          expectedHost: app.runtimeScope(),
                          sessionId: current.sessionId,
                          data: e.data,
                        })
                        .catch(() => {});
                    }}
                    onResize={e => {
                      const current = tab();
                      if (current.kind !== 'pty') return;
                      scheduleResize(current.id, current.sessionId, e.cols, e.rows);
                    }}
                  />
                </If>
              </View>
            );
          }}
        </Each>
      </View>
      </View>
    </View>
  );
}
