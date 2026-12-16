import { cleanup, computed, Overlay, windowSize, View, Text, type GestureResponderEvent, type ViewRef } from 'nsh';
import { desktopDrop, type Pane } from './desktop-drop';
import { useDesktopWindowState } from './desktop-state';
import { Icon } from './Icon';
import { desktopInterfaceFont, desktopPalette, DESKTOP_GEOMETRY } from './desktop-theme';
import { t } from './i18n';
import { token } from './appearance-colors';

export function WorkspaceDragOverlay() {
  const { floating } = desktopDrop(useDesktopWindowState());
  const payload = computed(() => floating()?.payload);
  const title = computed(() => {
    const item = payload();
    return item?.kind === 'file' ? item.name : item?.title || t('sessions.switcher.draftTitle');
  });
  const icon = computed(() => {
    const item = payload();
    if (item?.kind === 'file') return 'file-text';
    return item?.kind === 'terminal' || item?.terminal ? 'terminal-box' : 'chat-thread';
  });
  const width = 184, height = 32;
  return <If when={!!floating()}>
    <Overlay testID="desktop-workspace-drag-overlay" onCancel={() => floating()?.cancel()}
      style={{ position: 'absolute', pointerEvents: 'none', width, height,
        left: Math.max(0, Math.min(windowSize().width - width, (floating()?.x ?? 0) - width / 2)),
        top: (floating()?.y ?? 0) >= height + 12 ? (floating()?.y ?? 0) - height - 12 : (floating()?.y ?? 0) + 12 }}>
      <View style={{ flex: 1, flexDirection: 'row', alignItems: 'center', gap: 8, paddingHorizontal: 10,
        borderRadius: 8, borderWidth: 1, borderColor: desktopPalette().border, backgroundColor: desktopPalette().elevated }}>
        <Icon name={icon()} size={14} color={desktopPalette().mutedForeground} />
        <Text style={{ flex: 1, minWidth: 0, fontFamily: desktopInterfaceFont(), fontSize: 13,
          color: desktopPalette().foreground, numberOfLines: 1, textOverflow: 'ellipsis' }}>{title()}</Text>
      </View>
    </Overlay>
  </If>;
}

export function PaneOverlay(props: { pane: Pane; split: boolean; title: string; terminal?: boolean }) {
  const drop = desktopDrop(useDesktopWindowState());
  const drag = drop.handlers(() => ({ kind: 'pane', pane: props.pane, title: props.title, terminal: !!props.terminal }));
  const edge = computed(() => drop.preview()?.pane === props.pane ? drop.preview()?.edge : undefined);
  let ref: ViewRef;
  cleanup(() => { drag.cancel(); if (drop.panes.get(props.pane) === ref) drop.panes.delete(props.pane); });
  return <View ref={node => { ref = node; drop.panes.set(props.pane, node); }}
    testID={'desktop-drop-' + props.pane} style={{ position: 'absolute', zIndex: DESKTOP_GEOMETRY.headerZIndex + 1, top: 0, bottom: 0, left: 0, right: 0, pointerEvents: 'box-none' }}>
    <If when={props.split}>
      <View {...drag.events} desktop={{ windowDrag: false }} testID={'desktop-move-' + props.pane}
        style={{ position: 'absolute', left: '50%', marginLeft: -34, width: 68, height: 18, top: 0, cursor: 'grab',
          alignItems: 'center', justifyContent: 'center' }}>
        <View style={{ width: 38, height: 3, borderRadius: 2, backgroundColor: desktopPalette().mutedForeground, opacity: .55 }} />
      </View>
    </If>
    <If when={!!edge()}>
      {/* Keep the whole pane as the hit target, but draw below the header and above its fade. */}
      <View style={{ position: 'absolute', top: DESKTOP_GEOMETRY.headerHeight, bottom: 0, left: 0, right: 0, pointerEvents: 'none' }}>
        <View testID={'desktop-drop-preview-' + props.pane} style={{ position: 'absolute', pointerEvents: 'none',
          left: edge() === 'right' ? '50%' : 5, right: edge() === 'left' ? '50%' : 5,
          top: edge() === 'bottom' ? '50%' : 5, bottom: edge() === 'top' ? '50%' : 5,
          borderWidth: 2, borderColor: token('primary'), borderRadius: 12, alignItems: 'center', justifyContent: 'center',
          backgroundColor: 'color-mix(in srgb, ' + token('primary') + ' 12%, transparent)' }}>
          <View class="bg-background rounded-lg px-3 py-2"><Text class="text-foreground">{drop.preview()?.swap ? t('desktop.drop.swap') : t(`desktop.drop.${edge() ?? 'center'}`)}</Text></View>
        </View>
      </View>
    </If>
  </View>;
}

export function PaneDivider(props: { vertical: boolean; reversed: boolean; length: number; ratio: number; resize: (ratio: number) => void }) {
  const win = useDesktopWindowState();
  let start = 0, initial = .5;
  const axis = (e: GestureResponderEvent) => props.vertical ? e.pageY : e.pageX;
  const move = (e: GestureResponderEvent) => {
    const span = props.length * win.state.zoomFactor();
    if (!span) return;
    const min = Math.min(.46, (props.vertical ? 180 : DESKTOP_GEOMETRY.primaryChatMinWidth) / props.length);
    props.resize(Math.max(min, Math.min(1 - min, initial + (axis(e) - start) * (props.reversed ? -1 : 1) / span)));
  };
  return <View testID="desktop-pane-divider" desktop={{ windowDrag: false }}
    onStartShouldSetResponder={() => true} onResponderGrant={e => { start = axis(e); initial = props.ratio; }}
    onResponderMove={move} onResponderRelease={move} onResponderTerminationRequest={() => false}
    style={{ flexShrink: 0, alignItems: 'center', justifyContent: 'center',
      ...(props.vertical ? { height: 7, cursor: 'row-resize' as const } : { width: 7, cursor: 'col-resize' as const }) }}
    hoverStyle={{ backgroundColor: token('accent') }}>
    <View style={{ width: props.vertical ? '100%' : 1, height: props.vertical ? 1 : '100%', backgroundColor: token('border') }} />
  </View>;
}

