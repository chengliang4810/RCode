import { expect, test } from 'vitest';
import { remoteDesktopMessageKey } from './remote-desktop-core';
import { dict as en } from './shared/lib/i18n/messages/en';
import { dict as es } from './shared/lib/i18n/messages/es';
import { dict as fr } from './shared/lib/i18n/messages/fr';
import { dict as ja } from './shared/lib/i18n/messages/ja';
import { dict as ko } from './shared/lib/i18n/messages/ko';
import { dict as pl } from './shared/lib/i18n/messages/pl';
import { dict as ptBR } from './shared/lib/i18n/messages/pt-BR';
import { dict as uk } from './shared/lib/i18n/messages/uk';
import { dict as zhCN } from './shared/lib/i18n/messages/zh-CN';
import { dict as zhTW } from './shared/lib/i18n/messages/zh-TW';

test.each(Object.entries({ en, es, fr, ja, ko, pl, ptBR, uk, zhCN, zhTW }))('%s remote desktop notices match the settings path and both desktop platforms', (_, dict) => {
  const disabled = dict[remoteDesktopMessageKey('disabled')];
  expect(disabled).toContain(dict['settings.page.remoteInstances.title']);
  expect(disabled).not.toMatch(/Mac|Windows/i);
  expect(dict[remoteDesktopMessageKey('permission_denied')]).not.toMatch(/Mac|Windows/i);
  for (const code of ['unsupported', 'helper_unavailable', 'permission_required']) {
    const guidance = dict[remoteDesktopMessageKey(code)];
    expect(guidance).toContain('Windows');
    expect(guidance).toContain('macOS');
  }
});
