import { spawnSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, test } from 'vitest';
import { calendarDayLabel, clockMode, formatAbsoluteMessageTimestamp, scheduleClock, scheduleTimestamp } from './shared/lib/time-format-core';

function runQuickJS(steps: string[]) {
  const result = spawnSync(process.env.NSH_BIN || 'nsh', ['test', 'tests/transcript-time-app.tsx'], {
    cwd: path.dirname(fileURLToPath(import.meta.url)), encoding: 'utf8', timeout: 60_000, maxBuffer: 4 * 1024 * 1024,
    input: steps.join('\n'),
  });
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
  return result.stdout + result.stderr;
}

test('system cycle and application language change independently in QuickJS', () => {
  runQuickJS([
    'await app.setLocaleSettings({ hourCycle: "h23" });',
    'await app.waitFor("text:2026年12月15日 08:23:07");',
    'expect(app.texts()).toContain("context:2026年12月15日 08:23:07");',
    'await app.setLocaleSettings({ hourCycle: "h12" });',
    'await app.waitFor("text:2026年12月15日 上午8:23:07");',
    'await app.press("id:clock-noon");',
    'await app.waitFor("text:2026年12月15日 下午12:00:01");',
    'await app.press("id:clock-english");',
    'await app.waitFor("text:12/15/2026 12:00:01 PM");',
    'await app.setLocaleSettings({ hourCycle: "h23" });',
    'await app.waitFor("text:12/15/2026 12:00:01");',
    'expect(app.texts()).toContain("context:12/15/2026 12:00:01");',
  ]);
}, 75_000);

test('uses local fields across midnight, noon and year boundaries in all application languages', () => {
  const dates = { en: '01/02/2027', 'zh-CN': '2027年1月2日', 'zh-TW': '2027年1月2日', ja: '2027年1月2日',
    ko: '2027년 1월 2일', es: '02/01/2027', fr: '02/01/2027', 'pt-BR': '02/01/2027', pl: '02.01.2027', uk: '02.01.2027' };
  for (const [locale, day] of Object.entries(dates)) {
    for (const cycle of ['h11', 'h12', 'h23', 'h24']) {
      const mode = clockMode(cycle);
      for (const h of [0, 1, 11, 12, 13, 23]) {
        const stamp = formatAbsoluteMessageTimestamp(new Date(2027, 0, 2, h, 4, 5).getTime(), locale, mode);
        expect(stamp.startsWith(day + ' ')).toBe(true);
        expect(stamp).toContain((mode === '12h' ? String(h % 12 || 12) : String(h).padStart(2, '0')) + ':04:05');
      }
      for (const invalid of [NaN, Infinity, -Infinity, 9e20]) expect(formatAbsoluteMessageTimestamp(invalid, locale, mode)).toBe('');
    }
  }
  expect(scheduleTimestamp(new Date('2026-12-31T16:00:00Z'), 'Asia/Shanghai', 'zh-CN', '12h')).toBe('2027年1月1日 上午12:00:00');
});

test('preserves calendar keys and schedule wall times without timezone shifts', () => {
  expect(calendarDayLabel('2026-12-15', 'zh-CN')).toBe('2026年12月15日');
  expect(scheduleClock('00:05', 'zh-TW', '12h')).toBe('上午12:05:00');
  expect(scheduleClock('13:05', 'en', '24h')).toBe('13:05:00');
  expect(scheduleClock('13:05', 'en', '12h')).toBe('1:05:00 PM');
  expect(scheduleClock('--:--', 'en', '12h')).toBe('--:--');
});
