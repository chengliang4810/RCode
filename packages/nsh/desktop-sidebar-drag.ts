import type { desktopDrop, Payload } from './desktop-drop';
import { batch, signal, untracked, type GestureResponderEvent, type ListRef, type ScrollEvent, type ViewRef } from 'nsh';
import {
  createProjectsSessionDrag,
  type ProjectsOrderScroll,
  type ProjectsSessionDragProjection,
  type ProjectsSessionGeometry,
} from './projects-order-touch';

export type DesktopDragScopeConfig = {
  readonly ids: () => readonly string[];
  readonly onCommit: (activeKey: string, overKey: string, visibleKeys: readonly string[]) => void;
};

export type DesktopDragDropEdge = 'before' | 'after' | null;

type DragTouch = Parameters<ReturnType<typeof createProjectsSessionDrag>['start']>[1];

/**
 * Multi-scope drag coordinator for the desktop sidebar `<List>`.
 * Reuses `createProjectsSessionDrag` (mouse 5pt distance / touch hold and move, variable-height
 * measurement, lazy virtualized-list measurement, and edge auto-scrolling) while isolating
 * collision and commit handling to the row's owning scope (pinned, project, task, or projects).
 */
export function createDesktopSidebarDrag(options: {
  zoom: () => number;
  external?: { drop: ReturnType<typeof desktopDrop>; payload: (id: string) => Payload | null; outside: (x: number) => boolean };
  resolveScope: (scopeKey: string) => DesktopDragScopeConfig | null;
  current: () => boolean;
  generation: () => number;
}) {
  const geometry: ProjectsSessionGeometry = new Map();
  const dragging = signal(false);
  const overlay = signal<ProjectsSessionDragProjection | null>(null);
  const draggedKey = signal<string | null>(null);
  const overKey = signal<string | null>(null);
  const edge = signal<DesktopDragDropEdge>(null);

  let listNode: ListRef | null = null;
  let scrollOffset = 0;
  let scrollMax = 0;
  // NSH reports page positions in window points but bounds and list offsets in local points.
  let scale = 1;
  let activeScope: { key: string; config: DesktopDragScopeConfig } | null = null;

  const scroll: ProjectsOrderScroll = {
    async viewport() {
      const m = await listNode?.measure();
      return m ? { top: m.pagePosition.y, height: m.bounds.size.height * scale } : null;
    },
    offset: () => scrollOffset * scale,
    max: () => scrollMax * scale,
    scrollTo: y => listNode?.scrollTo({ y: y / scale, animated: false }),
    claim() {
      if (untracked(dragging)) return null;
      dragging.set(true);
      let released = false;
      return () => {
        if (!released) {
          released = true;
          dragging.set(false);
        }
      };
    },
  };

  const engine = createProjectsSessionDrag({
    ids: () => (activeScope ? [...activeScope.config.ids()] : []),
    geometry,
    current: () => options.current() && activeScope !== null && options.zoom() === scale,
    pageScale: () => scale,
    generation: options.generation,
    scroll,
    batch,

    allowPartialGeometry: true,
    changed(proj) {
      batch(() => {
        overlay.set(proj);
        const nextId = proj?.id ?? null;
        if (untracked(draggedKey) !== nextId) draggedKey.set(nextId);
        const nextOver = proj?.over ?? null;
        if (untracked(overKey) !== nextOver) overKey.set(nextOver);
        const nextEdge = proj?.edge === 'top' ? 'before' : proj?.edge === 'bottom' ? 'after' : null;
        if (untracked(edge) !== nextEdge) edge.set(nextEdge);
      });
    },
    commit(activeId, overId, visibleIDs) {
      const scope = activeScope;
      activeScope = null;
      if (!scope) return;
      scope.config.onCommit(activeId, overId, visibleIDs);
    },
  });

  function start(scopeKey: string, rowKey: string, e: DragTouch, canLeaveList: boolean) {
    const config = options.resolveScope(scopeKey);
    if (!config) {
      activeScope = null;
      engine.cancel();
      return;
    }
    scale = options.zoom();
    activeScope = { key: scopeKey, config };
    engine.start(rowKey, e, canLeaveList);
  }

  function cancel() {
    activeScope = null;
    engine.cancel();
  }

  function reconcile() {
    if (!activeScope) return;
    const config = options.resolveScope(activeScope.key);
    if (!config) {
      cancel();
      return;
    }
    activeScope = { key: activeScope.key, config };
    engine.reconcile([...config.ids()]);
  }

  function bindRowNode(key: string, node: ViewRef | null) {
    if (node) geometry.set(key, node);
    else geometry.delete(key);
  }

  function unbindRowNode(key: string, node: ViewRef | null) {
    if (!node) return;
    if (geometry.get(key) === node) geometry.delete(key);
  }

  function finish(rowKey: string, e: GestureResponderEvent) {
    engine.finish(rowKey, e);
    if (!engine.claimed(rowKey)) activeScope = null;
  }

  function rowHandlers(scopeKey: () => string | null, rowKey: () => string) {
    const external = options.external?.drop.handlers(() => options.external?.payload(rowKey()) ?? null);
    const claimed = () => engine.claimed(rowKey()) || !!external?.claimed();
    const move = (e: GestureResponderEvent) => {
      external?.move(e);
      engine.move(rowKey(), e);
    };
    const end = (e: GestureResponderEvent) => {
      if (external?.end(e) && options.external?.outside(e.pageX)) cancel();
      else finish(rowKey(), e);
    };
    const abort = () => { external?.cancel(); cancel(); };
    return {
      onTouchStartCapture: (e: GestureResponderEvent) => {
        const scope = scopeKey();
        if (!scope) return;
        start(scope, rowKey(), e, !!external?.start(e));
      },
      onTouchMoveCapture: move, onTouchEndCapture: end, onTouchCancelCapture: abort,
      onMoveShouldSetResponderCapture: claimed, onResponderGrant: claimed,
      onResponderMove: move, onResponderRelease: end, onResponderTerminate: abort,
      onResponderTerminationRequest: () => !claimed(),
    };
  }

  function dropEdgeFor(rowKey: string): DesktopDragDropEdge {
    return overKey() === rowKey ? edge() : null;
  }

  return {
    dragging,
    overlay,
    draggedKey,
    overKey,
    bindRowNode,
    unbindRowNode,
    rowHandlers,
    dropEdgeFor,
    consumeClick: (rowKey: string) => engine.consumeClick(rowKey),
    reconcile,
    cancel,
    dispose() {
      activeScope = null;
      engine.dispose();
      geometry.clear();
      listNode = null;
    },
    listRef: (node: ListRef | null) => {
      listNode = node;
    },
    onScroll: (e: ScrollEvent) => {
      scrollOffset = Math.max(0, e.offset.y);
      scrollMax = Math.max(0, e.contentSize.height - e.size.height);
    },
    scrollOffset: () => scrollOffset,
    onScrollDragStart: () => {
      if (!untracked(dragging)) cancel();
    },
    onListTouchStartCapture: (e: GestureResponderEvent) => {
      if (e.touches.length > 1) cancel();
    },
  };
}
