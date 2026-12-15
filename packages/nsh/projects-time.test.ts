import { expect, it, vi } from 'vitest';
import { ensureLocaleLoaded, formatRelativeCompact, language } from './i18n';

vi.mock('nsh', () => ({
  signal: (initial: string) => {
    let value = initial;
    return Object.assign(() => value, { set: (next: string) => { value = next; } });
  },
  locale: () => 'en', platform: { desktop: true },
}));

it('localizes compact project activity and bounds old or invalid timestamps', async () => {
  vi.useFakeTimers();
  try {
    vi.setSystemTime(new Date(2026, 10, 7, 12));
    language.set('zh-CN');
    await ensureLocaleLoaded('zh-CN');
    expect(formatRelativeCompact(Date.now())).toBe('刚刚');
    expect(formatRelativeCompact(Date.now() - 120000)).toBe('2 分钟前');
    expect(formatRelativeCompact(1000)).toMatch(/年/);
    expect(formatRelativeCompact(NaN)).toBe('');
    language.set('en');
    expect(formatRelativeCompact(Date.now())).toBe('Just now');
  } finally {
    vi.useRealTimers();
  }
});
