import { expect, it } from 'vitest';
import { dict as en } from './shared/lib/i18n/messages/en';
import { dict as zhCN } from './shared/lib/i18n/messages/zh-CN';
import { dict as zhTW } from './shared/lib/i18n/messages/zh-TW';
import { dict as ja } from './shared/lib/i18n/messages/ja';
import { dict as ko } from './shared/lib/i18n/messages/ko';
import { dict as fr } from './shared/lib/i18n/messages/fr';
import { dict as es } from './shared/lib/i18n/messages/es';
import { dict as pl } from './shared/lib/i18n/messages/pl';
import { dict as ptBR } from './shared/lib/i18n/messages/pt-BR';
import { dict as uk } from './shared/lib/i18n/messages/uk';

it('keeps shared status labels in all ten locale dictionaries after removing account actions', () => {
  const keys = Object.keys(en).filter(key => key.startsWith('settings.github.native.'));
  expect([...keys].sort()).toEqual(['settings.github.native.cancelling', 'settings.github.native.expired', 'settings.github.native.unknown']);
  const dictionaries: Record<string, Record<string, string>> = { en, 'zh-CN': zhCN, 'zh-TW': zhTW, ja, ko, fr, es, pl, 'pt-BR': ptBR, uk };
  for (const [locale, dictionary] of Object.entries(dictionaries)) {
    expect(Object.keys(dictionary).filter(key => key.startsWith('settings.github.native.'))).toEqual(keys);
    for (const key of keys) { expect(dictionary[key].length).toBeGreaterThan(0); if (locale !== 'en') expect(dictionary[key]).not.toBe(en[key as keyof typeof en]); }
  }
});
