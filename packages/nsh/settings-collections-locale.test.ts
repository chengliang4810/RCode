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

test('subagent settings name the four built-in roles consistently and omit obsolete mode and permission controls', () => {
  const descriptions = [
    'settings.agents.builtin.scout.description',
    'settings.agents.builtin.planner.description',
    'settings.agents.builtin.worker.description',
    'settings.agents.builtin.reviewer.description',
  ] as const;
  expect(zhCN['settings.page.agents.title']).toBe('子智能体');
  expect(descriptions.map(key => zhCN[key])).toEqual([
    '搜索代码、收集上下文', '分析需求、制定实施计划', '执行具体开发任务', '审查代码、发现问题',
  ]);
  for (const dict of [en, zhCN, zhTW, ja, ko, fr, es, pl, ptBR, uk]) {
    const title = dict['chat.workStatus.section.subagents'];
    expect(dict['settings.page.agents.title']).toBe(title);
    expect(dict['settings.agents.sidebar.title']).toBe(title);
    expect(dict['settings.view.home.cards.agents.title']).toBe(title);
    const labels = descriptions.map(key => dict[key]);
    expect(new Set(labels).size).toBe(descriptions.length);
    for (const key of descriptions) {
      expect(dict[key].trim()).not.toBe('');
      if (dict !== en) expect(dict[key]).not.toBe(en[key]);
    }
    expect(Object.keys(dict).filter(key => /^settings\.agents\.page\.(mode\.|field\.mode(?:Tooltip)?$|permissions\.|section\.toolPermissions|toast\.permissionNameRequired)/.test(key))).toEqual([]);
  }
});

test('the collection-owned import error exists and is translated in all ten dictionaries', () => {
  const key = 'settings.nsh.collections.importInvalid';
  expect(en[key]).toContain('{reason}');
  for (const dict of [zhCN, zhTW, ja, ko, fr, es, pl, ptBR, uk]) {
    expect(dict[key]).toContain('{reason}');
    expect(dict[key]).not.toBe(en[key]);
  }
});
