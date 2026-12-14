import { expect, test } from 'vitest';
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

test('About-owned keys exist with real translations in all ten formal dictionaries', () => {
  const keys = Object.keys(en).filter(key => key.startsWith('settings.nsh.about.')) as (keyof typeof en)[];
  expect(keys).toContain('settings.nsh.about.clientUpdateReady');
  for (const dict of [zhCN, zhTW, ja, ko, fr, es, pl, ptBR, uk]) {
    for (const key of keys) { expect(dict[key]).toBeTruthy(); expect(dict[key]).not.toBe(en[key]); }
  }
});
