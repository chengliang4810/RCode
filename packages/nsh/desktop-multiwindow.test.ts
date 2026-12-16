import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { desktopWindowRuntime as hoisted } from './tests/desktop-window-runtime';
import {
  createDesktopWindowState,
  DESKTOP_WINDOW_SESSION_STORAGE_KEY,
  desktopCollapsedProjectKeys,
  desktopOpenCommandPalette,
  desktopOpenBrowserTab,
  desktopOpenContextTab,
  desktopOpenMainTab,
  desktopOpenRightSidebar,
  desktopOpenSession,
  desktopOpenSettings,
  desktopOpenSubagentTab,
  desktopOpenTurnDiff,
  desktopResetForHostSwitch,
  desktopSelectContextTab,
  desktopState,
  desktopToggleBrowserTab,
  desktopToggleContextUsageTab,
  desktopToggleProjectCollapsed,
  desktopUpdateBrowserTabUrl,
  DesktopWindowStateProvider,
  desktopZoomIn,
  desktopZoomOut,
  disposeDesktopWindowState,
  flushAllDesktopLayouts,
  freezeDesktopWindowSessionForQuit,
  getDesktopWindowState,
  getFocusedDesktopWindowId,
  hydrateDesktopLayout,
  isDesktopWindowSessionFrozen,
  listDesktopWindowIds,
  persistDesktopWindowSession,
  planDesktopWindowRestore,
  readPersistedDesktopWindowSession,
  runWithDesktopWindowState,
  setDesktopState,
  setDesktopWindowSessionRestoring,
  setFocusedDesktopWindowId,
  unfreezeDesktopWindowSession,
  useDesktopWindowState,
  useDesktopWindowActions,
} from './desktop-state';

function resetAllWindows() {
  unfreezeDesktopWindowSession();
  setDesktopWindowSessionRestoring(false);
  setFocusedDesktopWindowId(null);
  for (const id of [...listDesktopWindowIds()]) {
    disposeDesktopWindowState(id);
  }
  createDesktopWindowState('main');
}

describe('Desktop multi-window state isolation and transparent routing', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    hoisted.resetRuntime();
    resetAllWindows();
  });

  afterEach(() => {
    resetAllWindows();
    vi.useRealTimers();
  });

  it('isolates sessions, tabs, panels, modals, zoom, pins, and bound connections across windows', () => {
    const winMain = createDesktopWindowState('main', { initialConnectionId: 'local' });
    const win2 = createDesktopWindowState('main-2', { initialConnectionId: 'relay-1' });
    const win3 = createDesktopWindowState('main-3', { initialConnectionId: 'remote-devbox' });

    expect(listDesktopWindowIds()).toEqual(['main', 'main-2', 'main-3']);
    expect(winMain.boundConnectionId()).toBe('local');
    expect(win2.boundConnectionId()).toBe('relay-1');
    expect(win3.boundConnectionId()).toBe('remote-devbox');

    runWithDesktopWindowState('main', () => {
      desktopOpenSession({ id: 'ses-local', title: 'Local Work', directory: '/local/repo', updated: 10 });
      desktopOpenContextTab({ id: 'file:a', kind: 'file', title: 'a.ts', directory: '/local/repo', path: 'a.ts' });
      desktopZoomIn();
      desktopToggleProjectCollapsed('proj-1');
    });

    runWithDesktopWindowState('main-2', () => {
      desktopOpenMainTab('usage');
      desktopOpenSettings({ page: 'providers' });
      desktopZoomOut();
      desktopToggleProjectCollapsed('proj-2');
    });

    runWithDesktopWindowState('main-3', () => {
      desktopOpenSession({ id: 'ses-remote', title: 'Direct Prod', directory: '/srv/app', updated: 20 });
      desktopOpenCommandPalette(true);
    });

    // Window 1 state
    expect(winMain.state.activeChat()?.id).toBe('ses-local');
    expect(winMain.state.activeMainTab()).toBe('chat');
    expect(winMain.state.contextTabs().map(t => t.id)).toEqual(['file:a']);
    expect(winMain.state.settingsOpen()).toBe(false);
    expect(winMain.state.commandPaletteOpen()).toBe(false);
    expect(winMain.state.zoomFactor()).toBe(1.1);
    expect(winMain.collapsedProjectKeys.has('proj-1')).toBe(true);
    expect(winMain.collapsedProjectKeys.has('proj-2')).toBe(false);

    // Window 2 state
    expect(win2.state.activeChat()).toBeNull();
    expect(win2.state.activeMainTab()).toBe('usage');
    expect(win2.state.contextTabs()).toEqual([]);
    expect(win2.state.settingsOpen()).toBe(true);
    expect(win2.state.zoomFactor()).toBe(0.9);
    expect(win2.collapsedProjectKeys.has('proj-2')).toBe(true);
    expect(win2.collapsedProjectKeys.has('proj-1')).toBe(false);

    // Window 3 state
    expect(win3.state.activeChat()?.id).toBe('ses-remote');
    expect(win3.state.commandPaletteOpen()).toBe(true);
    expect(win3.state.settingsOpen()).toBe(false);
    expect(win3.state.zoomFactor()).toBe(1);

    // Host switch reset on window 3 does not touch window 1 or window 2
    runWithDesktopWindowState('main-3', () => desktopResetForHostSwitch());
    expect(win3.state.activeChat()).toBeNull();
    expect(winMain.state.activeChat()?.id).toBe('ses-local');
    expect(win2.state.activeMainTab()).toBe('usage');
  });

  it('keeps deferred UI actions in the originating window after focus moves', async () => {
    const main = createDesktopWindowState('main');
    const other = createDesktopWindowState('main-2', { initialConnectionId: 'relay-1' });
    const actions = runWithDesktopWindowState(other, useDesktopWindowActions);
    setFocusedDesktopWindowId('main');
    await Promise.resolve();
    actions.desktopOpenSettings();
    actions.desktopState.settingsRoute.set({ page: 'providers' });
    expect(other.state.settingsOpen()).toBe(true);
    expect(other.state.settingsRoute().page).toBe('providers');
    expect(main.state.settingsOpen()).toBe(false);
    expect(main.state.settingsRoute().page).toBe('general');
    actions.desktopOpenCommandPalette();
    expect(other.state.commandPaletteOpen()).toBe(true);
    expect(main.state.commandPaletteOpen()).toBe(false);
    actions.desktopOpenSession({ id: 'only-other', directory: '/other', title: 'Other', updated: 1 });
    actions.desktopOpenContextTab({ id: 'file:b', kind: 'file', title: 'b', path: '/other/b', directory: '/other' });
    expect(other.state.activeChat()?.id).toBe('only-other');
    expect(other.state.contextTabs().map(tab => tab.id)).toEqual(['file:b']);
    expect(main.state.activeChat()).toBeNull();
    expect(main.state.contextTabs()).toEqual([]);
    disposeDesktopWindowState('main-2');
    const replacement = createDesktopWindowState('main-2');
    actions.desktopOpenSettings();
    expect(replacement.state.settingsOpen()).toBe(false);
    expect(main.state.settingsOpen()).toBe(false);
  });

  it('resolves routing precedence: explicit stack > NSH context > focused window > default main', () => {
    const winMain = createDesktopWindowState('main', { initialConnectionId: 'local' });
    const win2 = createDesktopWindowState('main-2', { initialConnectionId: 'relay-1' });
    const win3 = createDesktopWindowState('main-3', { initialConnectionId: 'remote-devbox' });

    // 4. Default falls back to 'main'
    expect(useDesktopWindowState().windowId).toBe('main');
    desktopOpenSession({ id: 'ses-main', title: 'Main', directory: '/main', updated: 1 });
    expect(winMain.state.activeChat()?.id).toBe('ses-main');

    // 3. Focused window routes top-level helpers when no Provider or stack is active
    setFocusedDesktopWindowId('main-2');
    expect(getFocusedDesktopWindowId()).toBe('main-2');
    expect(useDesktopWindowState().windowId).toBe('main-2');
    desktopOpenSession({ id: 'ses-focus-2', title: 'Focused 2', directory: '/w2', updated: 2 });
    expect(win2.state.activeChat()?.id).toBe('ses-focus-2');
    expect(winMain.state.activeChat()?.id).toBe('ses-main');
    expect(desktopState.activeChat()?.id).toBe('ses-focus-2');

    // 2. NSH Context Provider overrides focused window
    const observed = DesktopWindowStateProvider({
      value: win3,
      children: () => {
        const viaContext = useDesktopWindowState().windowId;
        desktopToggleProjectCollapsed('proj-ctx-3');
        // 1. Explicit runWithDesktopWindowState overrides NSH Context Provider
        const viaStack = runWithDesktopWindowState('main', () => {
          desktopToggleProjectCollapsed('proj-main-stack');
          return useDesktopWindowState().windowId;
        });
        return { viaContext, viaStack } as any;
      },
    }) as unknown as { viaContext: string; viaStack: string };

    expect(observed).toEqual({ viaContext: 'main-3', viaStack: 'main' });
    expect(win3.collapsedProjectKeys.has('proj-ctx-3')).toBe(true);
    expect(win2.collapsedProjectKeys.has('proj-ctx-3')).toBe(false);
    expect(winMain.collapsedProjectKeys.has('proj-main-stack')).toBe(true);

    // Focused window disposal falls back cleanly to 'main'
    disposeDesktopWindowState('main-2');
    expect(getDesktopWindowState('main-2')).toBeUndefined();
    expect(listDesktopWindowIds()).toEqual(['main', 'main-3']);
    expect(getFocusedDesktopWindowId()).toBe('main');
    expect(useDesktopWindowState().windowId).toBe('main');
    expect(desktopCollapsedProjectKeys.has('proj-main-stack')).toBe(true);
    expect(desktopCollapsedProjectKeys.has('proj-ctx-3')).toBe(false);
  });

  it('preserves legacy main storage key and inherits main layout defaults for new windows', async () => {
    hoisted.rt.Storage._map.set(
      'gcode.nsh.desktop.layout.v1',
      JSON.stringify({ sidebarWidth: 320, sidebarView: 'tasks', zoomFactor: 1.2 }),
    );

    await hydrateDesktopLayout();
    expect(desktopState.sidebarWidth()).toBe(320);
    expect(desktopState.sidebarView()).toBe('tasks');
    expect(desktopState.zoomFactor()).toBe(1.2);

    const win2 = createDesktopWindowState('main-2');
    expect(win2.layoutStorageKey).toBe('gcode.nsh.desktop.layout.v1:main-2');
    expect(win2.state.sidebarWidth()).toBe(320);
    expect(win2.state.sidebarView()).toBe('tasks');
    expect(win2.state.zoomFactor()).toBe(1.2);

    // Changing win2 zoom persists only to win2's key, never clobbering main's legacy key
    runWithDesktopWindowState('main-2', () => {
      setDesktopState('sidebarWidth', 280);
      desktopZoomOut();
    });
    await vi.advanceTimersByTimeAsync(250);

    const mainSaved = JSON.parse(hoisted.rt.Storage._map.get('gcode.nsh.desktop.layout.v1')!);
    const win2Saved = JSON.parse(hoisted.rt.Storage._map.get('gcode.nsh.desktop.layout.v1:main-2')!);
    expect(mainSaved.zoomFactor).toBe(1.2);
    expect(win2Saved.zoomFactor).toBe(1.1);
    expect(win2Saved.sidebarWidth).toBe(280);
  });
});

describe('Multi-window session persistence, quit-freeze protection, and restart restore plan', () => {
  beforeEach(() => {
    hoisted.resetRuntime();
    resetAllWindows();
  });

  afterEach(() => {
    resetAllWindows();
  });

  it('survives full Quit -> sequential window close -> restart restore across local, relay, and Direct windows', async () => {
    const winMain = createDesktopWindowState('main', {
      initialConnectionId: 'local',
      placement: { x: 100, y: 80, width: 1280, height: 800 },
    });
    const win2 = createDesktopWindowState('main-2', {
      initialConnectionId: 'relay-1',
      placement: { x: 240, y: 120, width: 1180, height: 760 },
    });
    const win3 = createDesktopWindowState('main-3', {
      initialConnectionId: 'remote-devbox',
      placement: { x: 380, y: 160, width: 1100, height: 740 },
    });

    runWithDesktopWindowState(winMain, () => {
      desktopOpenSession({
        kind: 'session',
        id: 'ses-local-1',
        title: 'Local Feature',
        directory: '/Users/dev/gcode',
      });
    });

    runWithDesktopWindowState(win2, () => {
      desktopOpenSession({
        kind: 'session',
        id: 'ses-relay-remote',
        title: 'Remote Studio',
        directory: '/srv/studio',
      });
    });

    runWithDesktopWindowState(win3, () => {
      desktopOpenSession({
        kind: 'assistant',
        id: 'bot-devbox',
        title: 'Devbox Assistant',
        directory: '/home/dev/work',
      });
      desktopOpenMainTab('assistant');
    });

    // Step 1: User triggers Quit -> freeze captures all 3 windows atomically.
    await freezeDesktopWindowSessionForQuit();
    expect(isDesktopWindowSessionFrozen()).toBe(true);

    // Step 2: OS closes windows one by one during shutdown; subsequent persists MUST be ignored.
    disposeDesktopWindowState('main-3');
    await persistDesktopWindowSession();
    disposeDesktopWindowState('main-2');
    await persistDesktopWindowSession();
    disposeDesktopWindowState('main');
    await persistDesktopWindowSession();

    expect(listDesktopWindowIds()).toEqual([]);

    // Verify Storage still holds all 3 windows intact.
    const rawStored = hoisted.rt.Storage._map.get(DESKTOP_WINDOW_SESSION_STORAGE_KEY);
    expect(rawStored).toBeTruthy();

    // Step 3: Simulate app restart.
    unfreezeDesktopWindowSession();
    expect(isDesktopWindowSessionFrozen()).toBe(false);

    // During startup restore, persistDesktopWindowSession must be suppressed so partial
    // window mounting cannot overwrite the saved multi-window session.
    setDesktopWindowSessionRestoring(true);
    createDesktopWindowState('main', { initialConnectionId: 'local' });
    await persistDesktopWindowSession();
    setDesktopWindowSessionRestoring(false);

    const saved = await readPersistedDesktopWindowSession();
    expect(saved).toHaveLength(3);

    const plan = planDesktopWindowRestore(saved, ['local', 'relay-1', 'remote-devbox']);
    expect(plan).toHaveLength(3);

    expect(plan[0]).toEqual({
      windowId: 'main',
      connectionId: 'local',
      mainTab: 'chat',
      activeChat: {
        kind: 'session',
        id: 'ses-local-1',
        title: 'Local Feature',
        directory: '/Users/dev/gcode',
      },
      placement: { x: 100, y: 80, width: 1280, height: 800 },
      fallbackApplied: false,
    });

    expect(plan[1]).toEqual({
      windowId: 'main-2',
      connectionId: 'relay-1',
      mainTab: 'chat',
      activeChat: {
        kind: 'session',
        id: 'ses-relay-remote',
        title: 'Remote Studio',
        directory: '/srv/studio',
      },
      placement: { x: 240, y: 120, width: 1180, height: 760 },
      fallbackApplied: false,
    });

    expect(plan[2]).toEqual({
      windowId: 'main-3',
      connectionId: 'remote-devbox',
      mainTab: 'assistant',
      activeChat: {
        kind: 'assistant',
        id: 'bot-devbox',
        title: 'Devbox Assistant',
        directory: '/home/dev/work',
      },
      placement: { x: 380, y: 160, width: 1100, height: 740 },
      fallbackApplied: false,
    });
  });

  it('keeps the saved local workspace while the managed server starts', () => {
    const activeChat = { kind: 'session' as const, id: 'ses-local', title: 'Local chat', directory: '/workspace/local' };
    expect(planDesktopWindowRestore([{ windowId: 'main', connectionId: 'local', activeChat }], ['relay-alive'])).toEqual([
      { windowId: 'main', connectionId: 'local', activeChat, fallbackApplied: false },
    ]);
  });

  it('deduplicates windowIds, promotes main to first slot, and safely falls back deleted connections', () => {
    const plan = planDesktopWindowRestore(
      [
        {
          windowId: 'main-2',
          connectionId: 'deleted-relay',
          mainTab: 'chat',
          activeChat: { kind: 'session', id: 'stale-ses', title: 'Stale', directory: '/stale' },
          placement: { x: 50, y: 50 },
        },
        {
          windowId: 'main-2', // duplicate windowId must be dropped
          connectionId: 'local',
          mainTab: 'usage',
        },
        {
          windowId: 'main',
          connectionId: 'remote-removed-host',
          mainTab: 'schedule',
          activeChat: { kind: 'session', id: 'gone-remote', title: 'Gone', directory: '/gone' },
          placement: { x: 10, y: 10 },
        },
      ],
      ['local', 'relay-alive'],
    );

    expect(plan).toHaveLength(2);
    // 'main' is promoted to index 0 and falls back to 'local' since 'removed-host' is deleted
    expect(plan[0]).toEqual({
      windowId: 'main',
      connectionId: 'local',
      mainTab: 'schedule',
      activeChat: null,
      placement: { x: 10, y: 10 },
      fallbackApplied: true,
    });
    // 'main-2' also falls back safely to 'local'
    expect(plan[1]).toEqual({
      windowId: 'main-2',
      connectionId: 'local',
      mainTab: 'chat',
      activeChat: null,
      placement: { x: 50, y: 50 },
      fallbackApplied: true,
    });

    // When no 'main' exists in saved entries, the first window becomes 'main' and preserves its connection
    const noMainPlan = planDesktopWindowRestore(
      [{ windowId: 'win-only', connectionId: 'relay-alive', mainTab: 'usage' }],
      ['relay-alive'],
      [],
    );
    expect(noMainPlan).toEqual([
      {
        windowId: 'main',
        connectionId: 'relay-alive',
        mainTab: 'usage',
        fallbackApplied: false,
      },
    ]);

    // Empty saved entries still produce a single default 'main' window
    const emptyPlan = planDesktopWindowRestore([], ['relay-only'], []);
    expect(emptyPlan).toEqual([
      {
        windowId: 'main',
        connectionId: 'relay-only',
        fallbackApplied: false,
      },
    ]);
  });

  it('persists and restores right sidebar document tabs, active tab, browser URL, and per-session snapshots across restart', async () => {
    const winMain = createDesktopWindowState('main', { initialConnectionId: 'local' });

    runWithDesktopWindowState(winMain, () => {
      desktopOpenSession({ kind: 'session', id: 'ses-a', title: 'Session A', directory: '/repo' });
      desktopOpenContextTab({
        id: 'file:/repo/a.ts',
        kind: 'file',
        title: 'a.ts',
        directory: '/repo',
        path: '/repo/a.ts',
        targetLine: 18,
        targetColumn: 4,
      });
      desktopOpenTurnDiff(
        {
          kind: 'turn',
          directory: '/repo',
          sessionID: 'ses-a',
          messageID: 'msg-1',
          files: [{ path: 'src/a.ts', status: 'modified', additions: 3, deletions: 1, patch: '@@ -1 +1 @@\n-old\n+new\n' }],
          loadFile: async () => undefined,
        },
        'Turn Changes',
      );
      desktopToggleBrowserTab('/repo', 'Browser');
      desktopUpdateBrowserTabUrl('browser:/repo', 'http://localhost:3000/docs');
      desktopToggleContextUsageTab('ses-a', '/repo', 'Context');
      desktopOpenSubagentTab({ kind: 'session', id: 'ses-sub', title: 'Researcher', directory: '/repo' });
      // Transient BTW tab must be excluded from persistence.
      desktopOpenContextTab({ id: 'btw:ses-a', kind: 'btw', title: 'Ask', sessionId: 'ses-a', directory: '/repo' });
      desktopSelectContextTab('browser:/repo');

      // Switch to Session B with its own file + git rail so Session A moves into sessionWorkspaceSnapshots.
      desktopOpenSession({ kind: 'session', id: 'ses-b', title: 'Session B', directory: '/another' });
      desktopOpenRightSidebar('git', { toggle: false });
      desktopOpenContextTab({
        id: 'file:/another/b.ts',
        kind: 'file',
        title: 'b.ts',
        directory: '/another',
        path: '/another/b.ts',
      });
    });

    await flushAllDesktopLayouts();

    // Verify stored payload stripped heavy diff patch bodies & transient BTW tabs.
    const rawSaved = JSON.parse(hoisted.rt.Storage._map.get('gcode.nsh.desktop.layout.v1')!);
    expect(rawSaved.contextPanelOpen).toBe(true);
    expect(rawSaved.contextTabsConnectionId).toBe('local');
    expect(rawSaved.contextTabs.map((t: { id: string }) => t.id)).toEqual(['file:/another/b.ts']);
    expect(rawSaved.sessionWorkspaces['session:ses-a'].contextTabs.some((t: { kind: string }) => t.kind === 'btw')).toBe(false);
    const savedDiff = rawSaved.sessionWorkspaces['session:ses-a'].contextTabs.find((t: { kind: string }) => t.kind === 'diff');
    expect(savedDiff.turnSource.files[0].patch).toBeUndefined();
    expect(savedDiff.turnSource.files[0].path).toBe('src/a.ts');

    // Simulate full restart into a clean window instance.
    disposeDesktopWindowState('main');
    const restarted = createDesktopWindowState('main', { initialConnectionId: 'local' });
    await restarted.hydrateLayout();

    // Active Session B sidebar restores immediately with its file tab and git rail.
    expect(restarted.state.contextPanelOpen()).toBe(true);
    expect(restarted.state.rightSidebarOpen()).toBe(true);
    expect(restarted.state.rightSidebarTab()).toBe('git');
    expect(restarted.state.contextTabs().map(t => t.id)).toEqual(['file:/another/b.ts']);
    expect(restarted.state.activeContextTabId()).toBe('file:/another/b.ts');

    // Switching back to Session A restores Session A's tabs, browser URL, and active tab.
    runWithDesktopWindowState(restarted, () => {
      restarted.setState('activeChat', { kind: 'session', id: 'ses-b', title: 'Session B', directory: '/another' });
      desktopOpenSession({ kind: 'session', id: 'ses-a', title: 'Session A', directory: '/repo' });
    });
    expect(restarted.state.contextPanelOpen()).toBe(true);
    expect(restarted.state.rightSidebarOpen()).toBe(false);
    expect(restarted.state.contextTabs().map(t => t.id)).toEqual([
      'file:/repo/a.ts',
      'browser:/repo',
      'diff:/repo',
      'context:ses-a',
      'session:ses-sub',
    ]);
    expect(restarted.state.activeContextTabId()).toBe('browser:/repo');
    const restoredBrowser = restarted.state.contextTabs().find(t => t.kind === 'browser');
    expect(restoredBrowser && restoredBrowser.kind === 'browser' ? restoredBrowser.url : undefined).toBe(
      'http://localhost:3000/docs',
    );
  });

  it('prevents blank workbench on legacy or btw-only persisted layouts and clears tabs on host mismatch', async () => {
    // 1. Legacy persisted layout: contextPanelOpen: true, rightSidebarOpen: false, no contextTabs key.
    hoisted.rt.Storage._map.set(
      'gcode.nsh.desktop.layout.v1',
      JSON.stringify({ contextPanelOpen: true, rightSidebarOpen: false, rightSidebarTab: 'files' }),
    );
    await hydrateDesktopLayout();
    expect(desktopState.contextPanelOpen()).toBe(false);
    expect(desktopState.contextTabs()).toEqual([]);

    // 2. Rail-only persisted layout stays open.
    disposeDesktopWindowState('main');
    createDesktopWindowState('main');
    hoisted.rt.Storage._map.set(
      'gcode.nsh.desktop.layout.v1',
      JSON.stringify({ contextPanelOpen: true, rightSidebarOpen: true, rightSidebarTab: 'git' }),
    );
    await hydrateDesktopLayout();
    expect(desktopState.contextPanelOpen()).toBe(true);
    expect(desktopState.rightSidebarOpen()).toBe(true);
    expect(desktopState.rightSidebarTab()).toBe('git');

    // 3. BTW-only + malformed tabs normalize contextPanelOpen to false.
    disposeDesktopWindowState('main');
    createDesktopWindowState('main');
    hoisted.rt.Storage._map.set(
      'gcode.nsh.desktop.layout.v1',
      JSON.stringify({
        contextPanelOpen: true,
        rightSidebarOpen: false,
        contextTabs: [
          { id: 'btw:ses-1', kind: 'btw', title: 'Ask', sessionId: 'ses-1', directory: '/repo' },
          { id: '', kind: 'file', path: '' },
          null,
        ],
        activeContextTabId: 'btw:ses-1',
      }),
    );
    await hydrateDesktopLayout();
    expect(desktopState.contextPanelOpen()).toBe(false);
    expect(desktopState.contextTabs()).toEqual([]);
    expect(desktopState.activeContextTabId()).toBeNull();

    // 4. Persisted tabs from another host are dropped on reconcile/mismatch.
    disposeDesktopWindowState('main');
    const win = createDesktopWindowState('main');
    hoisted.rt.Storage._map.set(
      'gcode.nsh.desktop.layout.v1',
      JSON.stringify({
        contextPanelOpen: true,
        rightSidebarOpen: false,
        contextTabsConnectionId: 'relay-1',
        contextTabs: [{ id: 'file:/srv/x.ts', kind: 'file', title: 'x.ts', directory: '/srv', path: '/srv/x.ts' }],
        activeContextTabId: 'file:/srv/x.ts',
      }),
    );
    await win.hydrateLayout();
    expect(win.state.contextTabs().map(t => t.id)).toEqual(['file:/srv/x.ts']);
    win.reconcilePersistedWorkspaceConnection('local');
    expect(win.state.contextTabs()).toEqual([]);
    expect(win.state.contextPanelOpen()).toBe(false);
  });

  it('keeps background reads out of the open window registry after the last close', () => {
    for (const id of listDesktopWindowIds()) disposeDesktopWindowState(id);
    expect(useDesktopWindowState().state.activeChat()).toBeNull();
    expect(listDesktopWindowIds()).toEqual([]);
    const restored = createDesktopWindowState('main-2', { initialConnectionId: 'local' });
    expect(useDesktopWindowState()).toBe(restored);
    expect(listDesktopWindowIds()).toEqual(['main-2']);
  });

  it('shares project tabs across worktrees without exposing another session’s usage or turn', () => {
    const win = createDesktopWindowState('main', { initialConnectionId: 'local' });
    const first = { id: 'one', directory: '/repo', projectID: 'project', title: 'First', updated: 1 };
    runWithDesktopWindowState(win, () => {
      desktopOpenSession(first);
      desktopOpenContextTab({ id: 'term:1', kind: 'terminal', title: 'Shell', directory: '/repo' });
      desktopToggleContextUsageTab('one', '/repo', 'Context');
      desktopOpenSession({ ...first, directory: '/worktree', id: 'two' });
      expect(win.state.contextTabs().map(t => t.id)).toEqual(['term:1']);
      desktopOpenSession({ ...first, id: 'three', projectID: 'other' });
      expect(win.state.contextTabs()).toEqual([]);
      desktopOpenSession(first);
      expect(win.state.contextTabs().map(t => t.id)).toEqual(['term:1', 'context:one']);
    });
  });

  it('keeps draft terminals across conversations in one project and isolates other projects', () => {
    const win = createDesktopWindowState('main', { initialConnectionId: 'local' });
    const first = { id: 'first', directory: '/repo', title: 'First', updated: 1 };
    runWithDesktopWindowState(win, () => {
      desktopOpenContextTab({ id: 'term:1', kind: 'terminal', title: 'Shell', directory: '/repo' });
      desktopOpenSession(first, { firstSend: { messageID: 'send-1', text: 'hello', files: [], quotes: [], createdAt: 1 } });
      expect(win.state.activeContextTabId()).toBe('term:1');
      desktopOpenSession({ ...first, id: 'second' });
      expect(win.state.activeContextTabId()).toBe('term:1');
      desktopOpenSession({ ...first, directory: '/other', id: 'other' });
      expect(win.state.contextTabs()).toEqual([]);
      desktopOpenSession(first);
      expect(win.state.contextTabs().map(tab => tab.id)).toEqual(['term:1']);
      expect(win.state.activeContextTabId()).toBe('term:1');
    });
  });

  it('desktopOpenBrowserTab opens and navigates existing browser tab without closing panel', () => {
    const win = createDesktopWindowState('main', { initialConnectionId: 'relay:box' });

    runWithDesktopWindowState(win, () => {
      desktopOpenBrowserTab('/repo', 'Browser', 'http://127.0.0.1:4173/');
    });
    expect(win.state.contextPanelOpen()).toBe(true);
    expect(win.state.activeContextTabId()).toBe('browser:/repo');
    const first = win.state.contextTabs().find(t => t.id === 'browser:/repo');
    expect(first?.kind === 'browser' ? first.url : undefined).toBe('http://127.0.0.1:4173/');
    expect(win.boundConnectionId()).toBe('relay:box');
    expect(first).not.toHaveProperty('remote');
    const firstNonce = first?.kind === 'browser' ? first.navigationNonce : 0;

    // Clicking a second local-service link keeps the panel open, updates URL, and bumps navigationNonce.
    runWithDesktopWindowState(win, () => {
      desktopOpenBrowserTab('/repo', 'Browser', 'http://127.0.0.1:4173/en/');
    });
    expect(win.state.contextPanelOpen()).toBe(true);
    expect(win.state.activeContextTabId()).toBe('browser:/repo');
    const second = win.state.contextTabs().find(t => t.id === 'browser:/repo');
    expect(second?.kind === 'browser' ? second.url : undefined).toBe('http://127.0.0.1:4173/en/');
    expect(second?.kind === 'browser' ? second.navigationNonce : 0).toBeGreaterThan(firstNonce ?? 0);
  });
});
