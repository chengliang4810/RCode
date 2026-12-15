import { effortWheel, snapEase } from './effort-slider';
import { cleanup, computed, effect, keymap, lifecycle, platform, reduceMotion, signal, Text, View, type WheelEvent } from 'nsh';
import { Popover, Slider } from 'nsh/base';
import { colorScheme, token } from './appearance-colors';
import { desktopGlassActiveFill, desktopGlassDividerColor, desktopGlassHoverFill, desktopGlassInsetFill, desktopGlassPopoverStyle } from './desktop-theme';
import { desktopWindowAcceptsKeys } from './desktop-window-keyboard';
import { deviceAppearance } from './device-appearance';
import { effortLabel } from './effort-label';
import { EffortCaption, EffortFlow, StopRipple } from './effort-motion';
import { effortPalette } from './effort-theme';
import { Icon } from './Icon';
import { t } from './i18n';

export function DesktopThinkingPicker(props: {
  testID: string;
  options: readonly string[];
  placement?: 'top' | 'bottom';
  value?: string;
  disabled?: boolean;
  onChange: (variant: string) => void;
}) {
  const open = signal(false), dragging = signal(false), hover = signal(false);
  const preview = signal<number | null>(null);
  const last = () => props.options.length - 1;
  const current = computed(() => Math.max(0, props.options.indexOf(props.value ?? '')));
  const position = () => preview() ?? current();
  const index = computed(() => dragging() ? Math.round(position()) : current());
  const label = () => effortLabel(props.options[index()]);
  const off = computed(() => props.options[index()]?.toLowerCase() === 'none');
  const strength = computed(() => off() ? 0 : index() / Math.max(1, last()));
  const fraction = () => position() / Math.max(1, last());
  const palette = computed(() => effortPalette(deviceAppearance()?.effortTheme));
  const dark = () => colorScheme() === 'dark';
  const animate = computed(() => open() && desktopWindowAcceptsKeys() && !reduceMotion() && lifecycle() === 'active');
  let frame: number | undefined;
  let remainder = 0;
  const stopSnap = () => {
    if (frame !== undefined) cancelAnimationFrame(frame);
    frame = undefined;
  };
  cleanup(stopSnap);
  const commit = (value: number) => {
    const target = Math.round(value), next = props.options[target];
    const from = dragging() ? value : position();
    stopSnap();
    dragging.set(false);
    if (!next || props.disabled) { preview.set(null); return; }
    if (target !== current()) props.onChange(next);
    if (target === from || !animate() || typeof requestAnimationFrame !== 'function') {
      preview.set(null);
      return;
    }
    const start = Date.now();
    const snap = () => {
      const progress = Math.min(1, Math.max(0, (Date.now() - start) / 200));
      if (progress < 1) {
        preview.set(from + (target - from) * snapEase(progress));
        frame = requestAnimationFrame(snap);
      } else {
        frame = undefined;
        preview.set(null);
      }
    };
    snap();
  };
  const step = (delta: number) => {
    if (dragging()) return;
    const next = current() + delta;
    if (next >= 0 && next <= last()) commit(next);
  };
  const wheel = (e: WheelEvent) => {
    if (!open() || props.disabled || dragging() || !e.delta.y || Math.abs(e.delta.x) > Math.abs(e.delta.y) || e.modifiers.control) return;
    const move = effortWheel(e.delta.y, e.deltaMode, remainder);
    remainder = move.remainder;
    if (move.step) step(move.step);
  };
  effect(() => {
    if (last() < 1 || props.disabled) open.set(false);
    if (!open() || lifecycle() !== 'active') {
      stopSnap();
      dragging.set(false);
      hover.set(false);
      preview.set(null);
      remainder = 0;
    }
  });
  effect(() => {
    if (!open() || lifecycle() !== 'active' || !desktopWindowAcceptsKeys()) return;
    cleanup(keymap.bind({
      left: () => step(-1), right: () => step(1),
      home: () => commit(0), end: () => commit(last()),
    }, { when: 'always', overFocused: true }));
  });
  const thumbShadow = () => [
    `0 1px ${dragging() ? 18 : 11}px ${off() ? 'transparent' : palette().glow}`,
    dark() ? '0 2px 6px rgba(0,0,0,.28)' : '0 2px 8px rgba(0,0,0,.16)',
    'inset 0 1px 1px rgba(255,255,255,.85)',
  ].join(', ');
  return <If when={platform.desktop && last() >= 0}>
    <If when={last() > 0} else={<Text testID={props.testID} style={{ fontSize: 13, color: token('muted-foreground'), maxWidth: 116, numberOfLines: 1, textOverflow: 'ellipsis' }}>{label()}</Text>}>
      <Popover open={open()} placement={props.placement ?? 'top'} align="end" offset={6} margin={12} closeOnEscape closeOnPressOutside
        onOpenChange={e => open.set(!props.disabled && e.open)}
        popupStyle={{ ...desktopGlassPopoverStyle(12), width: 256, maxWidth: '94%', padding: 4 }}
        trigger={<View testID={props.testID} role="button" disabled={props.disabled}
          accessibilityLabel={t('chat.modelControls.showThinkingModes') + ' ' + label()}
          style={{ height: 28, flexDirection: 'row', alignItems: 'center', gap: 4, paddingHorizontal: 6, borderRadius: 8, maxWidth: 116, flexShrink: 0, backgroundColor: open() ? desktopGlassActiveFill() : 'transparent' }}
          hoverStyle={{ backgroundColor: desktopGlassHoverFill() }}>
          <Icon name="brain-ai-3" size={14} color={token('muted-foreground')} />
          <Text style={{ fontSize: 13, color: token('muted-foreground'), flexShrink: 1, numberOfLines: 1, textOverflow: 'ellipsis' }}>{label()}</Text>
          <View style={{ position: 'absolute', left: 6, right: 6, bottom: 1, height: 2, borderRadius: 1, backgroundColor: desktopGlassDividerColor() }}>
            <If when={!off()}><View style={{ height: 2, borderRadius: 1, width: `${100 * (index() + 1) / props.options.length}%`, backgroundImage: palette().gradient }} /></If>
          </View>
        </View>}>
        <View class="px-2 pb-1">
          <EffortCaption text={label()} index={index()} animate={animate()} />
          <View style={{ height: 36 }} onWheel={wheel} onMouseEnter={() => hover.set(true)} onMouseLeave={() => { hover.set(false); remainder = 0; }}>
            <View class="absolute inset-0" style={{ pointerEvents: 'none' }}>
              <View class="absolute left-0 right-0" style={{ top: 4, height: 28, borderRadius: 14, borderWidth: 1, borderColor: desktopGlassDividerColor(), backgroundColor: desktopGlassInsetFill(),
                boxShadow: dark() ? 'inset 0 1px 1px rgba(255,255,255,.08)' : 'inset 0 1px 4px rgba(0,0,0,.1), inset 0 -1px 1px rgba(255,255,255,.6)' }} />
              <View class="absolute" style={{ top: 4, left: 22, right: 22, height: 28 }}>
                <View class="absolute" style={{ left: -22, right: `${(1 - fraction()) * 100}%`, marginRight: -14, height: 28, borderRadius: 14,
                  backgroundImage: off() ? undefined : palette().gradient, boxShadow: off() ? undefined : `0 2px 10px ${palette().glow}, inset 0 1px 1px rgba(255,255,255,.32)`, overflow: 'hidden' }}>
                  <If when={!off()}>
                    <View class="absolute inset-0" style={{ borderRadius: 14, backgroundImage: 'linear-gradient(180deg, #ffffff44, #ffffff00)',
                      animationName: animate() ? 'pulse' : 'none', animationDuration: 3100 - strength() * 1500, animationIterationCount: 'infinite' }} />
                    <View style={{ position: 'absolute', right: 18, height: 28, width: 54, backgroundImage: `linear-gradient(90deg, transparent, ${palette().ink})`, opacity: .35 + .45 * strength() }} />
                    <If when={animate() && strength() > 0}><EffortFlow strength={strength()} ink={palette().ink} /></If>
                  </If>
                </View>
                <Each of={props.options}>{(_, i) => <View class="absolute" style={{ width: 4, height: 4, borderRadius: 2, top: 12,
                  left: `${100 * i() / Math.max(1, last())}%`, marginLeft: -2, backgroundColor: i() <= position() && !off() ? palette().ink : token('muted-foreground'),
                  opacity: i() <= position() ? 1 : .32 + .68 * Math.max(0, 1 - Math.abs(i() - position()) * 2) }}>
                  <If when={animate() && dragging() && index() === i()}><StopRipple ink={palette().halo} /></If>
                </View>}</Each>
              </View>
            </View>
            <Slider testID={`${props.testID}-slider`} accessibilityLabel={t('chat.unifiedControls.effort.title') + ' ' + label()}
              min={0} max={Math.max(0, last())} step={0} value={position()} disabled={props.disabled}
              class="w-full h-9" trackStyle={{ width: '100%', height: 36, paddingHorizontal: 22, justifyContent: 'center' }}
              indicatorStyle={{ width: '100%', height: 28, backgroundColor: 'transparent' }} rangeStyle={{ backgroundColor: 'transparent' }}
              thumbClass={reduceMotion() ? '' : 'hover:scale-105 data-dragging:scale-95'}
              thumbStyle={{ width: 44, height: 32, borderRadius: 16, borderWidth: 1, borderColor: 'rgba(0,0,0,.12)',
                backgroundImage: dark() ? 'linear-gradient(180deg, #f4f5f9, #cdd1df)' : 'linear-gradient(180deg, #ffffff, #f6f6f6)',
                boxShadow: thumbShadow(), transitionProperty: 'transform', transitionDuration: reduceMotion() ? 0 : 160 }}
              renderThumb={() => <View testID={`${props.testID}-thumb`} class="absolute inset-0" style={{ borderRadius: 16,
                backgroundImage: off() ? undefined : `linear-gradient(115deg, ${palette().tint}, transparent, ${palette().sheen}, ${palette().tint})` }}>
                <View style={{ position: 'absolute', top: 2, left: 6 + fraction() * 15, width: 17, height: 3, borderRadius: 2, backgroundColor: '#ffffffbb' }} />
                <View class="absolute inset-0" style={{ borderRadius: 16, boxShadow: off() ? undefined : `0 0 ${hover() ? 16 : 10}px ${palette().glow}`,
                  animationName: animate() && !off() ? 'pulse' : 'none', animationDuration: 2400, animationIterationCount: 'infinite' }} />
              </View>}
              onChange={e => { if (typeof e.value === 'number') { stopSnap(); dragging.set(true); preview.set(e.value); } }}
              onChangeEnd={e => { if (typeof e.value === 'number') commit(e.value); }} />
          </View>
        </View>
      </Popover>
    </If>
  </If>;
}
