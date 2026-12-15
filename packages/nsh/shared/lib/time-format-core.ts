const pad2 = (value: number): string => String(value).padStart(2, '0');

export type ClockMode = '12h' | '24h';

export function clockMode(cycle: string): ClockMode {
  return cycle === 'h11' || cycle === 'h12' ? '12h' : '24h';
}

// NSH QuickJS can silently substitute English for a requested locale.
// Keep the numeric patterns and day periods independent of its ICU tables.
export function displayDate(date: Date, locale: string): string {
  if (!Number.isFinite(date.getTime())) return '';
  return calendarDate(date.getFullYear(), date.getMonth() + 1, date.getDate(), locale);
}

function calendarDate(y: number, m: number, d: number, locale: string): string {
  switch (locale.split('-')[0]) {
    case 'zh': case 'ja': return `${y}年${m}月${d}日`;
    case 'ko': return `${y}년 ${m}월 ${d}일`;
    case 'pl': case 'uk': return `${pad2(d)}.${pad2(m)}.${y}`;
    case 'en': if (!locale.startsWith('en-GB')) return `${pad2(m)}/${pad2(d)}/${y}`;
  }
  return `${pad2(d)}/${pad2(m)}/${y}`;
}

export function displayClock(date: Date, locale: string, mode: ClockMode): string {
  if (!Number.isFinite(date.getTime())) return '';
  return clockText(date.getHours(), date.getMinutes(), date.getSeconds(), locale, mode);
}

function clockText(h: number, minute: number, second: number, locale: string, mode: ClockMode): string {
  const tail = `:${pad2(minute)}:${pad2(second)}`;
  if (mode === '24h') return pad2(h) + tail;
  const time = (h % 12 || 12) + tail;
  switch (locale.split('-')[0]) {
    case 'zh': return (h < 12 ? '上午' : '下午') + time;
    case 'ja': return (h < 12 ? '午前' : '午後') + time;
    case 'ko': return (h < 12 ? '오전 ' : '오후 ') + time;
    case 'es': return time + (h < 12 ? ' a. m.' : ' p. m.');
    case 'uk': return time + (h < 12 ? ' дп' : ' пп');
    default: return time + (h < 12 ? ' AM' : ' PM');
  }
}

export function formatAbsoluteMessageTimestamp(timestamp: number, locale: string, mode: ClockMode): string {
  const date = new Date(timestamp);
  if (!Number.isFinite(date.getTime())) return '';
  return `${displayDate(date, locale)} ${displayClock(date, locale, mode)}`;
}

// Heatmap keys represent calendar days, not instants in the device zone.
export function calendarDayLabel(key: string, locale: string): string {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(key)) return key;
  const [year, month, day] = key.split('-').map(Number);
  return year && month && day ? calendarDate(year, month, day, locale) : '';
}

// A schedule's clock is already in the configured zone. Do not shift it again.
export function scheduleClock(value: string, locale: string, mode: ClockMode): string {
  if (!/^(?:[01]\d|2[0-3]):[0-5]\d$/.test(value)) return value;
  const [hour, minute] = value.split(':').map(Number);
  return clockText(hour, minute, 0, locale, mode);
}

export function chartMonth(key: string, locale: string): string {
  const month = Number(key.slice(5, 7));
  if (/^(zh|ja)/.test(locale)) return month + '月';
  if (locale === 'ko') return month + '월';
  return pad2(month);
}

// Extract wall-clock fields in the task's zone, never the device's zone.
export function scheduleTimestamp(date: Date, timeZone: string, locale: string, mode: ClockMode): string {
  const formatter = new Intl.DateTimeFormat('en-GB', {
    timeZone, year: 'numeric', month: '2-digit', day: '2-digit',
    hour: '2-digit', hourCycle: 'h23', minute: '2-digit', second: '2-digit',
  });
  const parts = Object.fromEntries(formatter.formatToParts(date).map(part => [part.type, Number(part.value)]));
  return `${calendarDate(parts.year, parts.month, parts.day, locale)} ${clockText(parts.hour, parts.minute, parts.second, locale, mode)}`;
}
