import { host, signal, untracked, type Bounds } from 'nsh';
import { isAvailable as isDesktopAvailable, Window, type WindowPlacement, type WindowRef } from 'nsh/desktop';
import { isSupportedConnection, type ChatTarget, type Connection } from './model';
import { flushAllDrafts } from './drafts';
import { native } from './runtime';
import { app, loadConnections } from './state';
import {
  collectOpenDesktopWindowSessionEntries,
  createDesktopWindowState,
  disposeDesktopWindowState,
  flushAllDesktopLayouts,
  freezeDesktopWindowSessionForQuit,
  getDesktopWindowState,
  getFocusedDesktopWindowId,
  listDesktopWindowIds,
  persistDesktopWindowSession,
  planDesktopWindowRestore,
  readPersistedDesktopWindowSession,
  setDesktopWindowSessionRestoring,
  setFocusedDesktopWindowId,
  unfreezeDesktopWindowSession,
  type DesktopWindowState,
  type DesktopMainTab,
  type PersistedDesktopWindowEntry,
  type PlannedDesktopWindowRestore,
} from './desktop-state';
import { desktopHostPool, type HostPoolConnectionSnapshot } from './desktop-host-pool';

const MAIN_WINDOW_ID = 'main';
export const WORKSPACE_WINDOW_SIZE = { width: 1280, height: 800 };

// Resolve once before mounting a new window. Never reposition an existing one on focus.
export function newWorkspacePosition(area: Bounds, occupied: Bounds[]) {
  const roomX = Math.max(0, area.size.width - WORKSPACE_WINDOW_SIZE.width);
  const roomY = Math.max(0, area.size.height - WORKSPACE_WINDOW_SIZE.height);
  const center = { x: area.origin.x + roomX / 2, y: area.origin.y + roomY / 2 };
  for (let step = 0; step <= 2 * occupied.length; step++) {
    const offset = Math.ceil(step / 2) * 32 * (step % 2 ? 1 : -1);
    const x = center.x + Math.max(-roomX / 2, Math.min(roomX / 2, offset));
    const y = center.y + Math.max(-roomY / 2, Math.min(roomY / 2, offset));
    if (!occupied.some(({ origin }) => Math.abs(origin.x - x) < 24 && Math.abs(origin.y - y) < 24)) return { x, y };
  }
  return center;
}

type DesktopInstanceChoice = Pick<Connection, 'id' | 'label' | 'url' | 'transport'>;
const LOCAL_INSTANCE_CHOICE: DesktopInstanceChoice = { id: 'local', label: '', url: '' };

export function desktopInstanceChoices(): readonly DesktopInstanceChoice[] {
  const connections = app.connections();
  return connections.some(conn => conn.id === 'local') ? connections : [LOCAL_INSTANCE_CHOICE, ...connections];
}

const secondaryWindowIdsSignal = signal<string[]>([]);
let nextWindowSequence = 2;
let lastClosedWindow: PersistedDesktopWindowEntry | undefined;

const windowRefs = new Map<string, WindowRef>();
const miniChatOwners = new Map<string, string>(); // miniChatWindowId -> connectionId

export const secondaryDesktopWindowIds = secondaryWindowIdsSignal;

export function allocateDesktopWindowId(): string {
  const existing = new Set<string>([
    MAIN_WINDOW_ID,
    ...untracked(secondaryWindowIdsSignal),
    ...listDesktopWindowIds(),
  ]);
  while (existing.has(`main-${nextWindowSequence}`)) {
    nextWindowSequence++;
  }
  const id = `main-${nextWindowSequence}`;
  nextWindowSequence++;
  return id;
}

export function registerDesktopWindowRef(windowId: string, ref: WindowRef | null): void {
  if (!ref) {
    windowRefs.delete(windowId);
    return;
  }
  windowRefs.set(windowId, ref);
}

export function getDesktopWindowRef(windowId: string): WindowRef | null {
  return windowRefs.get(windowId) ?? (isDesktopAvailable ? Window.get(windowId) : null);
}

export function syncDesktopWindowPlacement(windowId: string, ref?: WindowRef | null): void {
  const winState = getDesktopWindowState(windowId);
  if (!winState) return;
  const targetRef = ref ?? getDesktopWindowRef(windowId);
  const placement = targetRef?.state()?.placement;
  if (placement) {
    winState.placement.set(placement);
  }
}

export function captureAllWindowPlacements(): void {
  for (const windowId of listDesktopWindowIds()) {
    syncDesktopWindowPlacement(windowId);
  }
}

export function registerMiniChatWindowOwner(winId: string, connectionId: string): void {
  miniChatOwners.set(winId, connectionId);
}

export function unregisterMiniChatWindowOwner(winId: string): void {
  miniChatOwners.delete(winId);
}

export function listMiniChatWindowOwners(): ReadonlyMap<string, string> {
  return miniChatOwners;
}

export function closeMiniChatWindowsForConnection(connectionId: string): string[] {
  const closed: string[] = [];
  for (const [winId, ownerConnId] of [...miniChatOwners.entries()]) {
    if (ownerConnId !== connectionId) continue;
    miniChatOwners.delete(winId);
    closed.push(winId);
    if (isDesktopAvailable) {
      try {
        Window.get(winId)?.close();
      } catch {
        // Window may already be closed.
      }
    }
  }
  return closed;
}

export async function syncHostPoolFromNative(): Promise<HostPoolConnectionSnapshot | null> {
  try {
    const raw = (await native('connection.list')) as HostPoolConnectionSnapshot | null;
    if (!raw || !Array.isArray(raw.connections)) return null;
    const prevIds = new Set(desktopHostPool.activeConnectionIds());
    desktopHostPool.syncConnections(raw);
    const nextIds = new Set(raw.connections.map((c: Connection) => c.id));
    for (const id of prevIds) {
      if (!nextIds.has(id)) {
        closeMiniChatWindowsForConnection(id);
      }
    }
    return { ...raw, connections: raw.connections.filter(isSupportedConnection) };
  } catch {
    return null;
  }
}

export type OpenDesktopWindowOptions = {
  windowId?: string;
  connectionId?: string | null;
  mainTab?: DesktopMainTab;
  activeChat?: ChatTarget | null;
  placement?: unknown;
  persist?: boolean;
};

export function openNewDesktopWindow(options: OpenDesktopWindowOptions = {}): string {
  const windowId = options.windowId?.trim() || allocateDesktopWindowId();
  const { connectionId: targetConnectionId = 'local' } = options;

  const winState = createDesktopWindowState(windowId, {
    initialConnectionId: targetConnectionId,
    ...(options.placement !== undefined ? { placement: options.placement } : {}),
  });
  if (targetConnectionId !== null && untracked(winState.boundConnectionId) !== targetConnectionId) {
    winState.boundConnectionId.set(targetConnectionId);
  }
  if (options.mainTab) {
    winState.setState('activeMainTab', options.mainTab);
  }
  if (options.activeChat !== undefined) {
    winState.setState({
      activeChat: options.activeChat,
      newSessionDraftOpen: options.activeChat === null,
    });
  }

  if (windowId !== MAIN_WINDOW_ID) {
    const currentList = untracked(secondaryWindowIdsSignal);
    if (!currentList.includes(windowId)) {
      secondaryWindowIdsSignal.set([...currentList, windowId]);
    } else if (isDesktopAvailable) {
      Window.get(windowId)?.focus();
    }
  } else if (isDesktopAvailable) {
    Window.get(MAIN_WINDOW_ID)?.focus();
  }

  setFocusedDesktopWindowId(windowId);
  if (options.persist !== false) {
    void persistDesktopWindowSession();
  }
  return windowId;
}

type ConfirmFileDiscard = (windowId: string, count: number) => Promise<boolean>;
const closingWindows = new WeakSet<DesktopWindowState>();

export async function requestDesktopWindowClose(
  owner: DesktopWindowState,
  confirm: ConfirmFileDiscard,
  lastWindow: 'hide' | 'close',
) {
  const id = owner.windowId;
  const ref = getDesktopWindowRef(id);
  if (!ref || getDesktopWindowState(id) !== owner || closingWindows.has(owner)) return;
  const hideLast = () => {
    if (lastWindow !== 'hide' || listDesktopWindowIds().some(other => other !== id && Window.get(other))) return false;
    ref.hide();
    return true;
  };
  if (hideLast()) return;
  closingWindows.add(owner);
  try {
    const drafts = owner.fileDrafts.snapshot();
    if (!drafts.current()) return;
    if (drafts.count && !(await confirm(id, drafts.count))) return;
    if (getDesktopWindowState(id) === owner && getDesktopWindowRef(id) === ref && drafts.current() && !hideLast()) ref.close();
  } finally {
    closingWindows.delete(owner);
  }
}

export async function prepareDesktopQuit(confirm: ConfirmFileDiscard) {
  const windows = listDesktopWindowIds().map(id => {
    const owner = getDesktopWindowState(id)!;
    return { id, owner, drafts: owner.fileDrafts.snapshot() };
  });
  const current = () => windows.length === listDesktopWindowIds().length &&
    windows.every(({ id, owner, drafts }) => getDesktopWindowState(id) === owner && drafts.current() && !closingWindows.has(owner));
  for (const { id, drafts } of windows) {
    if (!current()) return false;
    if (drafts.count && !(await confirm(id, drafts.count))) return false;
  }
  if (!current()) return false;
  await handleDesktopQuitFreeze();
  if (current()) return true;
  unfreezeDesktopWindowSession();
  return false;
}

export function closeDesktopMainWindow(windowId: string, expected?: DesktopWindowState): void {
  const win = getDesktopWindowState(windowId);
  if (!win || (expected && expected !== win)) return;
  lastClosedWindow = listDesktopWindowIds().length === 1 ? collectOpenDesktopWindowSessionEntries()[0] : undefined;
  void win.flushPersistLayout();
  windowRefs.delete(windowId);
  const current = untracked(secondaryWindowIdsSignal);
  if (current.includes(windowId)) {
    secondaryWindowIdsSignal.set(current.filter(id => id !== windowId));
  }
  disposeDesktopWindowState(windowId);
  void flushAllDrafts().catch(() => {});
  void persistDesktopWindowSession(lastClosedWindow ? [lastClosedWindow] : undefined);
}

export async function switchDesktopWindowConnection(
  connectionId: string,
  winState: DesktopWindowState,
): Promise<void> {
  const id = connectionId.trim();
  const resolvedWindowId = winState.windowId;
  if (!id || getDesktopWindowState(resolvedWindowId) !== winState) return;
  const prevConnId = untracked(winState.boundConnectionId);

  if (id === 'local') {
    await native('desktop.localServer.ensure', {
      select: resolvedWindowId === MAIN_WINDOW_ID,
    }, { timeout: 0 });
  }

  let snapshot: HostPoolConnectionSnapshot | null = null;
  try {
    const activated = (await native('connection.activate', { id })) as {
      snapshot?: HostPoolConnectionSnapshot;
    } | null;
    if (activated?.snapshot) {
      snapshot = activated.snapshot;
    }
  } catch {
    // Legacy host without connection.activate falls back to connection.select.
    if (resolvedWindowId === MAIN_WINDOW_ID) {
      await native('connection.select', { id }).catch(() => {});
    }
  }

  if (snapshot) {
    desktopHostPool.syncConnections(snapshot);
  } else {
    snapshot = await syncHostPoolFromNative();
  }
  if (id === 'local' && !snapshot?.connections.some(conn => conn.id === id)) {
    throw new Error('local_connection_unavailable');
  }

  // Keep global connection list fresh without forcing other windows off their bound hosts.
  await loadConnections().catch(() => {});

  if (getDesktopWindowState(resolvedWindowId) !== winState || untracked(winState.boundConnectionId) !== prevConnId) return;
  if (prevConnId !== id) {
    winState.boundConnectionId.set(id);
  }
  const rt = desktopHostPool.getOrCreate(id);
  void rt.refresh().catch(() => {});
  await persistDesktopWindowSession();
}

export async function handleDesktopQuitFreeze(): Promise<PersistedDesktopWindowEntry[]> {
  captureAllWindowPlacements();
  const entries = collectOpenDesktopWindowSessionEntries();
  if (!entries.length && lastClosedWindow) entries.push(lastClosedWindow);
  await Promise.all([
    freezeDesktopWindowSessionForQuit(entries),
    flushAllDesktopLayouts().catch(() => {}),
    flushAllDrafts().catch(() => {}),
  ]);
  return entries;
}

export function focusAnyOpenDesktopWindow(): boolean {
  if (!isDesktopAvailable) return false;
  const preferred = getFocusedDesktopWindowId();
  const ids = listDesktopWindowIds();
  if (preferred && ids.includes(preferred)) ids.unshift(preferred);
  for (const id of new Set(ids)) {
    const ref = Window.get(id);
    if (!ref) continue;
    ref.show();
    ref.focus();
    return true;
  }
  return false;
}

export function restoreDesktopWindow(): void {
  if (!isDesktopAvailable || focusAnyOpenDesktopWindow()) return;
  // A second launch delivers reopen and secondInstance before the new window may have mounted.
  if (untracked(secondaryWindowIdsSignal).some(id => !windowRefs.has(id))) return;
  openNewDesktopWindow({ connectionId: desktopHostPool.selectedConnectionId() ?? 'local' });
}

export type DesktopRestoreExecutionResult = {
  plan: PlannedDesktopWindowRestore[];
};

/**
 * Restores all persisted main windows and their bound connections after a full Quit + relaunch.
 * - Normal saved connections (`local` / `direct` / `relay`) activate concurrently.
 */
export async function restoreDesktopWindowSessionOnStartup(options: {
  ensureLocalReady: (forceSelect: boolean) => Promise<void>;
  connectRemotePrimary?: (conn: Connection) => Promise<void>;
}): Promise<DesktopRestoreExecutionResult> {
  unfreezeDesktopWindowSession();
  setDesktopWindowSessionRestoring(true);

  try {
    const [savedEntries, rawSnapshot] = await Promise.all([
      readPersistedDesktopWindowSession(),
      syncHostPoolFromNative(),
    ]);

    const connections = rawSnapshot?.connections ?? untracked(app.connections);
    const availableConnectionIds = new Set(connections.map(c => c.id));

    // If there is no prior multi-window session yet, preserve legacy single-window startup semantics.
    if (savedEntries.length === 0) {
      const mainWin = createDesktopWindowState(MAIN_WINDOW_ID);
      setDesktopWindowSessionRestoring(false);
      const currentConn = rawSnapshot
        ? connections.find(c => c.id === rawSnapshot.selected)
        : untracked(app.connection);
      if (currentConn && currentConn.id !== 'local') {
        mainWin.boundConnectionId.set(currentConn.id);
        mainWin.reconcilePersistedWorkspaceConnection(currentConn.id);
        await options.connectRemotePrimary?.(currentConn);
      } else {
        await options.ensureLocalReady(!currentConn);
        const resolvedId = untracked(app.connection)?.id ?? 'local';
        mainWin.boundConnectionId.set(resolvedId);
        mainWin.reconcilePersistedWorkspaceConnection(resolvedId);
      }
      return {
        plan: [
          {
            windowId: MAIN_WINDOW_ID,
            connectionId: untracked(mainWin.boundConnectionId) ?? 'local',
            fallbackApplied: false,
          },
        ],
      };
    }

    const plan = planDesktopWindowRestore(savedEntries, availableConnectionIds);
    const main = plan[0]!;
    const connectRemotePrimary = options.connectRemotePrimary;

    // 1. Apply window states and open all restored windows immediately (so each window binds its host cleanly).
    const secondaryIds: string[] = [];
    for (const item of plan) {
      const winState = createDesktopWindowState(item.windowId, {
        initialConnectionId: item.connectionId,
        ...(item.placement !== undefined ? { placement: item.placement } : {}),
      });
      winState.boundConnectionId.set(item.connectionId);
      winState.reconcilePersistedWorkspaceConnection(item.connectionId, {
        clearMismatched: item.fallbackApplied,
      });
      if (item.mainTab) {
        winState.setState('activeMainTab', item.mainTab);
      }
      if (item.activeChat !== undefined) {
        winState.setState({
          activeChat: item.activeChat as ChatTarget | null,
          newSessionDraftOpen: item.activeChat === null,
        });
      }
      if (item.windowId === MAIN_WINDOW_ID) {
        // The packaged host fitted "main" before showing it. Only a promoted
        // secondary or the dev server needs the workspace snapshot here.
        const promoted = !savedEntries.some(entry => entry.windowId === MAIN_WINDOW_ID);
        if (isDesktopAvailable && item.placement && (promoted || host.params?.devMode === true)) {
          try {
            Window.get(MAIN_WINDOW_ID)?.setPlacement(item.placement as WindowPlacement);
          } catch {
            // Placement may be stale on changed display topology.
          }
        }
      } else {
        secondaryIds.push(item.windowId);
      }
    }
    secondaryWindowIdsSignal.set(secondaryIds);
    setDesktopWindowSessionRestoring(false);

    const tasks: Array<Promise<unknown>> = [];
    if (main.connectionId === 'local') {
      tasks.push(options.ensureLocalReady(true));
    }

    const directOrRelayIds = [
      ...new Set(
        plan
          .map(item => item.connectionId)
          .filter(id => id !== 'local' && availableConnectionIds.has(id)),
      ),
    ];
    for (const connId of directOrRelayIds) {
      let activation = native('connection.activate', { id: connId })
        .then(res => {
          const snap = (res as { snapshot?: HostPoolConnectionSnapshot } | null)?.snapshot;
          if (snap) desktopHostPool.syncConnections(snap);
        })
        .catch(() => {});
      if (connectRemotePrimary && connId === main.connectionId) {
        const connection = connections.find(c => c.id === connId);
        if (connection) activation = activation.then(() => connectRemotePrimary(connection));
      }
      tasks.push(activation);
    }

    await Promise.allSettled(tasks);
    await syncHostPoolFromNative();
    await loadConnections().catch(() => {});

    // Trigger initial refresh on all restored bound hosts.
    const uniqueBoundIds = [...new Set(plan.map(item => item.connectionId))];
    for (const connId of uniqueBoundIds) {
      if (connectRemotePrimary && connId === main.connectionId && connId !== 'local') continue;
      const rt = desktopHostPool.getOrCreate(connId);
      void rt.refresh().catch(() => {});
    }

    return { plan };
  } finally {
    setDesktopWindowSessionRestoring(false);
    void persistDesktopWindowSession();
  }
}

export function resetDesktopWindowManagerForTest(): void {
  lastClosedWindow = undefined;
  secondaryWindowIdsSignal.set([]);
  nextWindowSequence = 2;
  windowRefs.clear();
  miniChatOwners.clear();
}
