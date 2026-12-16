import { effect, signal, View, type ViewRef } from 'nsh';
import { desktopDrop } from './desktop-drop';
import { useDesktopWindowState } from './desktop-state';
import { DesktopTerminalDock } from './desktop-terminal-dock';

// Moving the native surface by its measured slot keeps the same PTY, scrollback and input.
export function TerminalSlot(props: { id: string; split?: boolean }) {
  const drop = desktopDrop(useDesktopWindowState());
  let node: ViewRef;
  const key = () => (props.split ? 'split:' : 'tab:') + props.id;
  function register() {
    if (!node) return;
    drop.slots.set(new Map(drop.slots()).set(key(), node));
  }
  effect(() => {
    const id = key();
    let active = true;
    queueMicrotask(() => { if (active) register(); });
    return () => {
      active = false;
      const slots = new Map(drop.slots());
      if (slots.get(id) === node) { slots.delete(id); drop.slots.set(slots); }
    };
  });
  return <View ref={r => { node = r; }} onLayout={register} style={{ flex: 1 }} />;
}

export function DesktopTerminalLayer(props: { active: boolean }) {
  const win = useDesktopWindowState();
  const drop = desktopDrop(win);
  let root: ViewRef;
  const layout = signal(0);
  return <View ref={r => { root = r; }} onLayout={() => layout.set(layout() + 1)}
    style={{ position: 'absolute', top: 0, bottom: 0, left: 0, right: 0, pointerEvents: 'box-none' }}>
    <Each of={drop.terminalTabs()} key={tab => win.boundConnectionId() + ':' + tab.id}>
      {item => {
        const id = item().id;
        const frame = signal<{ left: number; top: number; width: number; height: number } | null>(null);
        const selected = () => props.active && !!frame();
        effect(() => {
          layout();
          const split = drop.docked() === id;
          const slot = drop.slots().get((split ? 'split:' : 'tab:') + id);
          const scale = win.state.zoomFactor();
          win.state.sidebarWidth();
          win.state.sidebarOpen();
          win.state.contextPanelWidth();
          if (!slot || !root || !props.active || (split && win.state.contextPanelOpen() && win.state.contextPanelExpanded())) {
            frame.set(null);
            return;
          }
          let current = true;
          const update = async () => {
            try {
              const [base, m] = await Promise.all([root.measure(), slot.measure()]);
              if (current && base && m && m.bounds.size.width > 0 && m.bounds.size.height > 0) {
                frame.set({ left: (m.pagePosition.x - base.pagePosition.x) / scale,
                  top: (m.pagePosition.y - base.pagePosition.y) / scale, ...m.bounds.size });
              }
            } catch { if (current) frame.set(null); }
          };
          void update();
          const timer = setTimeout(update, 250);
          return () => { current = false; clearTimeout(timer); };
        });
        return <View style={{ position: 'absolute', overflow: 'hidden',
          ...(frame() ?? { left: 0, top: 0, width: 0, height: 0, display: 'none' as const }) }}>
          <DesktopTerminalDock sidebar={{ id, directory: item().directory, selected }} />
        </View>;
      }}
    </Each>
  </View>;
}

