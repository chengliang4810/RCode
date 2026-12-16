import { describe, expect, it } from 'vitest';
import { formatDuration, type ClockTranslate } from './shared/lib/formatDuration';
import { formatCompactRunDuration } from './shared/lib/scheduledTaskRunDuration';
import { formatActivityDuration } from './shared/components/chat/message/parts/formatActivityDuration';
import { formatTurnDuration } from './shared/components/chat/message/turnDurationFormat';
import { formatAssistantTps } from './shared/components/chat/message/assistantTps';
import { formatAssistantRetryLabel } from './shared/components/chat/lib/assistantStatusLabel';
import { dict as zh } from './shared/lib/i18n/messages/zh-CN';
import { dict as en } from './shared/lib/i18n/messages/en';
import { nativeToolDuration } from './transcript-tools-model';

const chinese: ClockTranslate = key => zh[key];
const english: ClockTranslate = key => en[key];

describe('localized elapsed time', () => {
  it('uses the same units across chat, tools, activity, and scheduled runs', () => {
    const ms = 671_000;
    expect(formatDuration(ms, chinese)).toBe('11分11秒');
    expect(formatTurnDuration(ms, chinese)).toBe('11分11秒');
    expect(formatActivityDuration(ms, chinese)).toBe('11分11秒');
    expect(nativeToolDuration(0, ms, undefined, chinese)).toBe('11分11秒');
    expect(formatCompactRunDuration(ms, chinese)).toBe('11分11秒');
    expect(formatDuration(1_674_000, chinese)).toBe('27分54秒');
    expect(formatDuration(6_000, chinese)).toBe('6秒');
    expect(formatDuration(3_660_000, chinese, 'sidebar')).toBe('1时1分');
    expect(formatCompactRunDuration(999, chinese)).toBe('<1秒');
    expect(formatCompactRunDuration(null, chinese)).toBeNull();
    expect(formatAssistantTps(111.3, chinese('chat.goal.clock.second'))).toBe('111.3 tok/秒');
    expect(formatDuration(ms, english)).toBe('11m11s');
    expect(formatDuration(ms, chinese)).toBe('11分11秒');
  });

  it('does not repeat the relative-time suffix for a Chinese retry', () => {
    expect(formatAssistantRetryLabel({}, 5, 'zh-CN', (key, params) =>
      zh[key].replace('{duration}', String(params?.duration)))).toBe('5秒后重试');
  });

  it.each(['en', 'zh-CN', 'zh-TW', 'ja', 'ko', 'fr', 'pl', 'es', 'pt-BR', 'uk'])('uses %s clock translations', async locale => {
    const { dict } = await import('./shared/lib/i18n/messages/' + locale);
    const result = formatTurnDuration(93_784_000, key => dict[key]);
    expect(result.replace(/ /g, '')).toBe('1' + dict['chat.goal.clock.day'] + '2' + dict['chat.goal.clock.hour'] +
      '3' + dict['chat.goal.clock.minute'] + '4' + dict['chat.goal.clock.second']);
  });
});
