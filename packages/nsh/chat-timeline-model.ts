import { displayDate, displayClock, type ClockMode } from './shared/lib/time-format-core';
import type { Message } from './model';
import { nativeMessageEntry } from './transcript-body-model';
import { getFullText } from './shared/components/chat/lib/messagePreview';
import { normalizeUserDisplayParts } from './shared/components/chat/message/normalizeUserDisplayParts';

/** Same user-role filter, full text-part matching and authoritative order as Web. */
export function nativeTimelineEntries(messages: readonly Message[], search: string) {
  const query = search.trim().toLowerCase();
  return messages.flatMap(message => {
    const entry = nativeMessageEntry(message);
    if (entry.info.role !== 'user') return [];
    const text = getFullText(normalizeUserDisplayParts(entry.parts));
    return query && !text.toLowerCase().includes(query) ? [] : [{ id: message.id, message, text, created: message.time?.created }];
  });
}

export function nativeTimelineDate(timestamp: number, locale: string) {
  return displayDate(new Date(timestamp), locale);
}
export function nativeTimelineTime(timestamp: number, locale: string, mode: ClockMode) {
  return displayClock(new Date(timestamp), locale, mode);
}
