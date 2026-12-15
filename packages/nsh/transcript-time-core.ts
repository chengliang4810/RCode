import { formatAbsoluteMessageTimestamp, displayDate, type ClockMode } from './shared/lib/time-format-core';
import { sameContactLocalDay } from './shared/components/assistants/contactMessageTime';

export { formatAbsoluteMessageTimestamp };

/** Prefer completion time, then creation time. */
export function formatAssistantFooterTimestamp(time: { completed?: number; created?: number } | undefined, locale: string, mode: ClockMode): string | undefined {
  const ts = typeof time?.completed === 'number' && time.completed > 0
    ? time.completed
    : typeof time?.created === 'number' && time.created > 0
      ? time.created
      : undefined;
  if (ts === undefined) return undefined;
  return formatAbsoluteMessageTimestamp(ts, locale, mode) || undefined;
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
