import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { beforeAll, describe, expect, it, vi } from 'vitest';

const state = vi.hoisted(() => ({
  locale: 'en-CN',
  preferredLanguages: ['zh-Hans-CN'] as string[],
  desktop: true,
}));

vi.mock('nsh', () => ({
  locale: () => state.locale,
  localeSettings: () => ({ languages: state.preferredLanguages }),
  platform: {
    get desktop() {
      return state.desktop;
    },
    os: 'macos',
  },
  signal: <T,>(initial: T) => {
    let value = initial;
    const read = () => value;
    return Object.assign(read, {
      set(next: T) {
        value = next;
      },
    });
  },
}));

import { language, preloadAllLocales, resolveSystemLocale, t } from './i18n';
import { connectionLabel } from './model';

describe('NSH desktop i18n locale resolution & parity', () => {
  beforeAll(async () => {
    await preloadAllLocales();
  });
  it('refreshes default local host labels across languages without rewriting saved names', () => {
    const previous = { desktop: state.desktop, language: language() };
    const local = Object.freeze({ id: 'local', label: 'This Computer' });
    const names = {
      en: 'Local', 'zh-CN': '本机', 'zh-TW': '本機', ja: 'ローカル', ko: '로컬',
      es: 'Local', fr: 'Local', pl: 'Lokalny', 'pt-BR': 'Local', uk: 'Цей комп’ютер',
    };
    try {
      for (const desktop of [true, false]) {
        state.desktop = desktop;
        for (const [locale, expected] of Object.entries(names)) {
          language.set(locale);
          expect(connectionLabel(local, t)).toBe(expected);
          expect(connectionLabel({ id: 'local', label: '' }, t)).toBe(expected);
          expect(connectionLabel({ id: 'local', label: 'Local' }, t)).toBe(expected);
          expect(connectionLabel({ id: 'local', label: '开发工作站' }, t)).toBe('开发工作站');
          expect(connectionLabel({ id: 'remote', label: 'Local' }, t)).toBe('Local');
          expect(connectionLabel({ id: 'remote', label: 'This Computer' }, t)).toBe('This Computer');
        }
      }
      language.set('zh-CN');
      expect(t('desktopHostSwitcher.actions.switchToLocal')).toBe('切换到本机');
    } finally {
      language.set(previous.language);
      state.desktop = previous.desktop;
    }
  });
  it('prefers OS preferredLanguages over region locale() when language is system', () => {
    language.set('system');
    state.locale = 'en-CN';
    state.preferredLanguages = ['zh-Hans-CN', 'en-US'];
    state.desktop = true;
    expect(t('chat.history.loadOlder')).toBe('加载更早的消息');
    expect(t('sessions.sidebar.header.actions.newSession')).toBe('新建对话');
  });

  it('resolves all supported language families and traditional Chinese scripts', () => {
    expect(resolveSystemLocale(['zh-Hans-CN'], 'en-US')).toBe('zh-CN');
    expect(resolveSystemLocale(['zh-Hant-TW'], 'en-US')).toBe('zh-TW');
    expect(resolveSystemLocale(['zh-HK'], 'en-US')).toBe('zh-TW');
    expect(resolveSystemLocale(['ja-JP'], 'en-US')).toBe('ja');
    expect(resolveSystemLocale(['pt-PT'], 'en-US')).toBe('pt-BR');
    expect(resolveSystemLocale(['ua'], 'en-US')).toBe('uk');
    expect(resolveSystemLocale(['de-DE', 'fr-FR'], 'en-US')).toBe('fr');
    expect(resolveSystemLocale([], 'zh_CN')).toBe('zh-CN');
  });

  it('skips mobile-only truncated overrides on desktop while preserving them on mobile', () => {
    language.set('zh-CN');
    state.desktop = true;
    const desktopLoadingMore = t('chat.history.loadingMore');
    state.desktop = false;
    const mobileLoadingMore = t('chat.history.loadingMore');
    expect(mobileLoadingMore).toBe('加载更多…');
    expect(desktopLoadingMore).not.toBe('加载更多…');
    language.set('system');
  });

  it('declares CFBundleLocalizations in macOS Info.plist template so macOS never forces GCodeNative.app to English', () => {
    const script = readFileSync(
      path.join(path.dirname(fileURLToPath(import.meta.url)), 'scripts', 'build-desktop.mjs'),
      'utf8',
    );
    expect(script).toContain('<key>CFBundleLocalizations</key>');
    expect(script).toContain('<string>zh-Hans</string>');
    expect(script).toContain('<string>zh-Hant</string>');
    expect(script).toContain('<string>ja</string>');
  });
});
