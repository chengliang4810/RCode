import { cleanup, effect, keymap, Overlay, Scroll, signal, Text, View, windowSize, type Point } from 'nsh';
import { Button } from 'nsh/base';
import { desktopWindowAcceptsKeys } from './desktop-window-keyboard';
import { useDesktopWindowState } from './desktop-state';
import { desktopColorWithAlpha, desktopGlassDividerColor, desktopGlassPopoverStyle, desktopPalette } from './desktop-theme';
import { Icon } from './Icon';

export function createDesktopContextMenu(prefix: string) {
  const window = useDesktopWindowState();
  const current = signal<{ items: DesktopContextMenuItem[]; at: Point } | null>(null);
  const close = () => current.set(null);
  const open = (items: DesktopContextMenuItem[], at: Point = { x: 16, y: 72 }) => current.set({ items, at });
  effect(() => { if (!window.windowFocused()) close(); });
  function Host() {
    return <If when={current()}>{menu => <DesktopContextMenu prefix={prefix} items={menu().items} at={menu().at} close={close} />}</If>;
  }
  return { open, close, Host };
}

export type DesktopContextMenuItem = { type: 'separator' } | {
  label: string;
  icon: Parameters<typeof Icon>[0]['name'];
  disabled?: boolean;
  destructive?: boolean;
  onSelect: () => void;
};

function DesktopContextMenu(props: { prefix: string; items: DesktopContextMenuItem[]; at: Point; close: () => void }) {
  const p = () => desktopPalette();
  const selected = signal(-1);
  const choose = (index: number) => {
    const item = props.items[index];
    if (!item || 'type' in item || item.disabled) return;
    props.close();
    item.onSelect();
  };
  function move(delta: number) {
    const n = props.items.length;
    let index = selected() < 0 && delta < 0 ? 0 : selected();
    for (let i = 0; i < n; i++) {
      index = (index + delta + n) % n;
      const item = props.items[index];
      if (!('type' in item) && !item.disabled) { selected.set(index); return; }
    }
  }
  effect(() => {
    if (!desktopWindowAcceptsKeys()) return;
    for (const [key, fn] of Object.entries({ escape: props.close, up: () => move(-1), down: () => move(1), enter: () => choose(selected()) })) {
      cleanup(keymap.bind(key, fn, { when: 'always' }));
    }
  });
  return (
    <Overlay testID={props.prefix + '-context-menu'} anchor={{ origin: props.at, size: { width: 1, height: 1 } }}
      placement="bottom" align="start" margin={8} offset={2} onCancel={props.close} onPressOutside={props.close}>
      <View style={{ ...desktopGlassPopoverStyle(13), width: Math.min(246, windowSize().width - 16), padding: 5 }}>
        <Scroll style={{ maxHeight: Math.max(40, windowSize().height - 30) }}>
          <Each of={props.items}>{(read, index) => {
            const item = read();
            if ('type' in item) return <View style={{ height: 1, marginVertical: 4, marginHorizontal: 7, backgroundColor: desktopGlassDividerColor() }} />;
            const highlight = () => item.destructive ? desktopColorWithAlpha(p().error, 0.12) : p().hover;
            return <Button testID={props.prefix + '-menu-' + item.icon} disabled={item.disabled} accessibilityLabel={item.label}
              onMouseEnter={() => selected.set(index())} onMouseLeave={() => { if (selected() === index()) selected.set(-1); }}
              style={{ flexDirection: 'row', alignItems: 'center', minHeight: 34, borderRadius: 8, paddingHorizontal: 10, paddingVertical: 6, gap: 10,
                opacity: item.disabled ? 0.45 : 1, backgroundColor: selected() === index() && !item.disabled ? highlight() : 'transparent' }}
              hoverStyle={{ backgroundColor: highlight() }} onPress={() => choose(index())}>
              <Icon name={item.icon} size={16} color={item.destructive ? p().error : p().mutedForeground} />
              <Text style={{ flex: 1, fontSize: 13, color: item.destructive ? p().error : p().foreground }}>{item.label}</Text>
            </Button>;
          }}</Each>
        </Scroll>
      </View>
    </Overlay>
  );
}
