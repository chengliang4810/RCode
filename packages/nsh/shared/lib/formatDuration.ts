type ClockKey = 'chat.goal.clock.day' | 'chat.goal.clock.hour' | 'chat.goal.clock.minute' | 'chat.goal.clock.second';
export type ClockTranslate = (key: ClockKey) => string;

/** Retain each surface's precision and refresh interval. Use the active window's clock units. */
export function formatDuration(ms: number, t?: ClockTranslate, precision: 'compact' | 'sidebar' | 'tenths' | 'full' = 'compact'): string {
  const value = Number.isFinite(ms) ? Math.max(0, ms) : 0;
  const second = t?.('chat.goal.clock.second') ?? 's';
  const detailed = precision === 'tenths' || precision === 'full';
  if (detailed && value < 60_000) return (value / 1000).toFixed(1) + second;
  const total = precision === 'full' ? Math.round(value / 1000) : Math.floor(value / 1000);
  if (total < 60) return total + second;
  const minutes = Math.floor(total / 60), seconds = total % 60;
  const minute = t?.('chat.goal.clock.minute') ?? 'm';
  const gap = detailed && /^[a-z]$/i.test(minute) ? ' ' : '';
  if (minutes < 60) {
    return minutes + minute + (precision !== 'sidebar' && (seconds || precision === 'tenths') ? gap + seconds + second : '');
  }
  const hours = Math.floor(minutes / 60);
  const hour = t?.('chat.goal.clock.hour') ?? 'h';
  if (precision !== 'full') return hours + hour + (minutes % 60 ? gap + (minutes % 60) + minute : '');
  const days = Math.floor(hours / 24);
  return [days ? days + (t?.('chat.goal.clock.day') ?? 'd') : '', hours % 24 ? (hours % 24) + hour : '',
    minutes % 60 ? (minutes % 60) + minute : '', seconds ? seconds + second : ''].filter(Boolean).join(gap);
}
