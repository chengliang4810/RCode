import { formatAbsoluteMessageTimestamp, displayClock, displayDate, type ClockMode } from './shared/lib/time-format-core';
import { sameContactLocalDay } from './shared/components/assistants/contactMessageTime';

export { formatAbsoluteMessageTimestamp };

export function chatTimestamp(timestamp: number, locale: string, mode: ClockMode, now = new Date()): string {
  const date = new Date(timestamp);
  if (!Number.isFinite(date.getTime())) return '';
  const time = displayClock(date, locale, mode);
  if (date.getFullYear() !== now.getFullYear()) return displayDate(date, locale) + ' ' + time;
  const sameMonth = date.getMonth() === now.getMonth();
  if (sameMonth && date.getDate() === now.getDate()) {
    if (date.getHours() !== now.getHours() || date.getTimezoneOffset() !== now.getTimezoneOffset()) return time;
    return displayClock(date, locale, '24h').slice(3);
  }
  const month = date.getMonth() + 1, day = date.getDate();
  const language = locale.split('-')[0];
  if (language === 'zh' || language === 'ja') return (sameMonth ? '' : month + '月') + day + '日 ' + time;
  if (language === 'ko') return (sameMonth ? '' : month + '월 ') + day + '일 ' + time;
  const partial = displayDate(date, locale).slice(0, -5);
  return (sameMonth ? String(day).padStart(2, '0') : partial) + ' ' + time;
}

/** Prefer completion time, then creation time. */
export function formatAssistantFooterTimestamp(time: { completed?: number; created?: number } | undefined, locale: string, mode: ClockMode, now = new Date()): string | undefined {
  const ts = typeof time?.completed === 'number' && time.completed > 0
    ? time.completed
    : typeof time?.created === 'number' && time.created > 0
      ? time.created
      : undefined;
  if (ts === undefined) return undefined;
  return chatTimestamp(ts, locale, mode, now) || undefined;
}

export function createNativeContactDateFormatter(locale: string, todayLabel: string, yesterdayLabel: string, now: Date) {
  const yesterday = new Date(now);
  yesterday.setDate(yesterday.getDate() - 1);
  return (ts: number) => {
    const date = new Date(ts);
    if (sameContactLocalDay(date, now)) return todayLabel;
    if (sameContactLocalDay(date, yesterday)) return yesterdayLabel;
    return displayDate(date, locale);
  };
}
