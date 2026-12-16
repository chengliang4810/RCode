import { cleanup, computed, effect, Scroll, signal, Text, View } from 'nsh';
import { Popover } from 'nsh/base';
import { Icon } from './Icon';
import { token } from './appearance-colors';
import { nativeChatTextStyle } from './appearance';
import { desktopGlassPopoverStyle } from './desktop-theme';
import { effectiveLocale, t } from './i18n';
import { createTimeout } from './kit';
import { formatDuration } from './shared/lib/formatDuration';
import type { TurnRecord } from './shared/components/chat/lib/turns/types';
import { metricNumber, turnStatistics } from './turn-statistics';

type Panel = 'usage' | 'elapsed';
const duration = (ms?: number) => ms === undefined ? '—' : ms > 0 && ms < 1000 ? t('sessions.scheduledTasks.history.duration.milliseconds', { count: Math.round(ms) }) : formatDuration(ms, t);
const muted = () => ({ ...nativeChatTextStyle('meta'), color: token('muted-foreground') });

export function DesktopTurnStatistics(props: { turn: TurnRecord; onActiveChange: (active: boolean) => void }) {
  const stats = computed(() => turnStatistics(props.turn));
  const open = signal<Panel | null>(null), focused = signal(false), delay = createTimeout();
  effect(() => props.onActiveChange(!!open() || focused()));
  cleanup(() => props.onActiveChange(false));
  const close = () => { delay.clear(); open.set(null); };
  const leave = () => delay.schedule(close, 180);
  const total = () => stats().total;
  const tokens = (count: number) => metricNumber(count, effectiveLocale().startsWith('zh'));
  const usage = () => total().hasInput || total().hasOutput
    ? tokens(total().input + total().output) + ' Token' : '—';
  const field = (label: string, value: string) => <View class="flex-row items-center gap-3">
    <Text style={{ ...muted(), flexShrink: 1 }}>{label}</Text>
    <Text class="text-foreground" style={{ ...nativeChatTextStyle('meta'), flex: 1, textAlign: 'right' }}>{value}</Text>
  </View>;
  const fields = (c: ReturnType<typeof total>) => <>
    {field(t('chat.turnStats.input'), c.hasInput ? tokens(c.input) : '—')}
    {field(t('chat.turnStats.cached'), c.hasCache ? tokens(c.cached) : '—')}
    {field(t('chat.turnStats.output'), c.hasOutput ? tokens(c.output) : '—')}
    {field(t('chat.turnStats.hit'), c.cacheInput ? (100 * c.cached / c.cacheInput).toFixed(1) + '%' : '—')}
  </>;
  const panel = (kind: Panel) => {
    const time = kind === 'elapsed';
    const label = () => time ? t('chat.turnStats.elapsed') : t('chat.turnStats.usage');
    const value = () => time ? duration(stats().duration) : usage();
    return <Popover placement="top" align="start" margin={10} offset={5} closeOnEscape closeOnPressOutside
      open={open() === kind} onOpenChange={e => { delay.clear(); if (e.open) open.set(kind); else if (open() === kind) close(); }}
      popupStyle={{ ...desktopGlassPopoverStyle(12), width: 320, maxWidth: '92%', overflow: 'hidden' }}
      trigger={<View role="button" focusable onFocus={() => focused.set(true)} onBlur={() => focused.set(false)} testID={`turn-${kind}-${props.turn.turnId}`} class="min-h-6 min-w-0 shrink flex-row items-center gap-1 rounded-md"
        onMouseEnter={() => { delay.clear(); open.set(kind); }} onMouseLeave={leave}
        accessibilityLabel={label() + ' ' + value()}>
        <Icon name={time ? 'time' : 'bar-chart-2'} size={13} color={token('muted-foreground')} />
        <Text style={{ ...muted(), numberOfLines: 1, flexShrink: 1 }}>{label() + ' ' + value()}</Text>
      </View>}>
      <Scroll style={{ maxHeight: 340 }}>
        <View class="gap-2 p-4" testID={`turn-panel-${kind}`} onMouseEnter={delay.clear} onMouseLeave={leave}>
          {field(time ? label() : t('chat.turnStats.title'), value())}
          <If when={time} else={<>
            <If when={stats().models.length === 1}>{field(t('chat.turnStats.model'), stats().models[0]?.[0] ?? '—')}</If>
            {fields(total())}
            <If when={stats().models.length > 1}><Each of={stats().models}>{model => <View class="gap-2 pt-2 border-t border-border">
              {field(t('chat.turnStats.model'), model()[0])}{fields(model()[1])}
            </View>}</Each></If>
          </>}>
            {field(t('chat.turnStats.steps'), '1 / ' + stats().requests)}
            {field(t('chat.turnStats.request'), duration(stats().requestMs))}
            {field(t('chat.turnStats.tools'), duration(stats().toolMs))}
            {field(t('chat.turnStats.first'), duration(stats().firstMs))}
            {field(t('chat.turnStats.decode'), duration(stats().decodeMs))}
            {field(t('chat.turnStats.speed'), stats().speed === undefined ? '—' : Number(stats().speed!.toFixed(1)) + ' Token/' + t('chat.goal.clock.second'))}
          </If>
        </View>
      </Scroll>
    </Popover>;
  };
  return <If when={stats().requests > 0}><View class="min-w-0 shrink flex-row items-center gap-2">{panel('usage')}{panel('elapsed')}</View></If>;
}
