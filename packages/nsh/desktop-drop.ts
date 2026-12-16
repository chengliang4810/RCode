import { signal, type GestureResponderEvent, type ViewRef } from 'nsh';
import type { Session } from './model';
import type { ReferenceCandidate } from './composer-references';
import type { DesktopWindowState, DesktopContextTab } from './desktop-state';

export type Edge = 'left' | 'right' | 'top' | 'bottom';
export type Pane = 'main' | 'side';
export type Payload = { kind: 'session'; session: Session } | { kind: 'file'; path: string; name: string; directory: string }
  | { kind: 'terminal'; id: string; title: string } | { kind: 'pane'; pane: Pane; title: string; terminal: boolean };
type Box = { x: number; y: number; width: number; height: number };
type Zone = { pane: Pane; edge: Edge | 'center'; swap?: boolean };
export function dropEdge(box: Box, x: number, y: number, kind: Payload['kind']): Zone['edge'] | null {
  const u = (x - box.x) / box.width, v = (y - box.y) / box.height;
  if (!(u >= 0 && u <= 1 && v >= 0 && v <= 1)) return null;
  if (kind === 'file') return 'center';
  const dist = Math.min(u, v, 1 - u, 1 - v);
  if (dist >= .25 && kind !== 'terminal') return 'center';
  return dist === u ? 'left' : dist === 1 - u ? 'right' : dist === v ? 'top' : 'bottom';
}
export const opposite = { left: 'right', right: 'left', top: 'bottom', bottom: 'top' } as const;

function createDropController(win: DesktopWindowState) {
  const preview = signal<Zone | null>(null);
  // Session rows already own a measured, full-row overlay in the sidebar sorter.
  const floating = signal<{ x: number; y: number; payload: Exclude<Payload, { kind: 'session' }>; cancel: () => void } | null>(null);
  const panes = new Map<Pane, ViewRef>();
  const composers = new Map<string, (candidate: ReferenceCandidate) => boolean>();
  const controller = {
    preview, floating, panes, composers,
    terminalTabs: signal<Extract<DesktopContextTab, { kind: 'terminal' }>[]>([]),
    slots: signal(new Map<string, ViewRef>()),
    docked: signal(''),
    returnTerminal: () => {},
    adoptDraft: (_session: Session) => {},
    openGrouped: (_id: string) => false,
    allowed: (_payload: Payload, _zone: Zone) => false,
    commit: (_payload: Payload, _zone: Zone) => {},
    handlers,
  };
  let serial = 0;
  function handlers(get: () => Payload | null) {
    let drag: { payload: Payload; finger: number; x: number; y: number; token: number; moving: boolean;
      boxes: Promise<[Pane, Box][]>; host: string | null; owner?: string } | undefined;
    let suppressed = false;
    function cancel() {
      if (drag?.token === serial) { serial++; floating.set(null); preview.set(null); }
      drag = undefined;
    }
    function start(e: GestureResponderEvent) {
      cancel();
      suppressed = false;
      if (e.pointerType !== 'mouse' && e.pointerType !== 'pen' || e.modifiers?.control || e.touches.length !== 1) return;
      const payload = get();
      if (!payload) return;
      floating.set(null);
      preview.set(null);
      const scale = win.state.zoomFactor();
      const boxes = Promise.all([...panes].map(async ([pane, node]): Promise<[Pane, Box]> => {
        const m = await node.measure();
        if (!m) return [pane, { x: 0, y: 0, width: 0, height: 0 }];
        return [pane, { x: m.pagePosition.x, y: m.pagePosition.y, width: m.bounds.size.width * scale, height: m.bounds.size.height * scale }];
      })).catch(() => []);
      drag = { payload, finger: e.identifier, x: e.pageX, y: e.pageY, token: ++serial, moving: false, boxes,
        host: win.boundConnectionId(), owner: win.state.activeChat()?.id };
      return true;
    }
    function track(e: GestureResponderEvent, finish = false) {
      const d = drag;
      if (!d || d.token !== serial || d.finger !== e.identifier) return false;
      if (!finish && e.touches.length !== 1) { cancel(); return false; }
      const x = e.pageX, y = e.pageY;
      if (!d.moving && Math.hypot(x - d.x, y - d.y) < 5) {
        if (finish) cancel();
        return false;
      }
      d.moving = true;
      suppressed = true;
      if (finish) {
        floating.set(null);
        drag = undefined;
      } else if (d.payload.kind !== 'session') {
        floating.set({ x, y, payload: d.payload, cancel });
      }
      void d.boxes.then(boxes => {
        if (d.token !== serial) return;
        let hit: Zone | null = null;
        if (d.host === win.boundConnectionId() && d.owner === win.state.activeChat()?.id) {
          for (const [pane, box] of boxes) {
            const edge = dropEdge(box, x, y, d.payload.kind);
            if (edge && controller.allowed(d.payload, { pane, edge })) { hit = { pane, edge, swap: d.payload.kind === 'pane' && edge === 'center' }; break; }
          }
        }
        const last = preview();
        if (finish) {
          preview.set(null);
          if (hit) controller.commit(d.payload, hit);
        } else if (hit?.pane !== last?.pane || hit?.edge !== last?.edge) preview.set(hit);
      });
      return true;
    }
    const move = (e: GestureResponderEvent) => track(e);
    const end = (e: GestureResponderEvent) => track(e, true);
    const claimed = () => !!drag?.moving;
    return { start, move, end, cancel, claimed, suppressed: () => suppressed,
      events: {
        onTouchStartCapture: start, onTouchMoveCapture: move, onTouchEndCapture: end, onTouchCancelCapture: cancel,
        onMoveShouldSetResponderCapture: claimed, onResponderGrant: claimed, onResponderMove: move, onResponderRelease: end,
        onResponderTerminate: cancel, onResponderTerminationRequest: () => !claimed(),
      } };
  }
  return controller;
}
const windows = new WeakMap<DesktopWindowState, ReturnType<typeof createDropController>>();
export function desktopDrop(win: DesktopWindowState) {
  let drop = windows.get(win);
  if (!drop) { drop = createDropController(win); windows.set(win, drop); }
  return drop;
}

