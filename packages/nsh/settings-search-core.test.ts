import { describe, expect, it, vi } from 'vitest';
import { dict as en } from './shared/lib/i18n/messages/en';
import { dict as zhCN } from './shared/lib/i18n/messages/zh-CN';
import {
  createSettingsTargetNavigation,
  groupSettingsSearchResults,
  prepareCollectionSearchTarget,
  searchSettingsFields,
  settingsSearchItems,
} from './settings-search-core';

const t = (key: keyof typeof en) => en[key];

describe('Native Settings field search (streamlined 3-group layout)', () => {
  it.each(['自动归档', '自动清理调度器', 'auto archive'])('locates the automatic cleanup switch for %s', query => {
    for (const dictionary of [en, zhCN]) {
      expect(searchSettingsFields(query, key => dictionary[key])).toMatchObject([
        { page: 'general', id: 'sessions.autoDeleteEnabled' },
      ]);
    }
  });

  it('indexes streamlined General, AI & Models, MCP, and About fields without ghost entries', () => {
    const ids = new Set(settingsSearchItems.map(item => item.id));
    // Core retained fields
    expect(ids.has('appearance.theme-mode')).toBe(true);
    expect(ids.has('appearance.light-theme')).toBe(true);
    expect(ids.has('appearance.dark-theme')).toBe(true);
    expect(ids.has('appearance.effort-theme')).toBe(true);
    expect(ids.has('appearance.language')).toBe(true);
    expect(ids.has('appearance.sidebar-brand')).toBe(false);
    expect(ids.has('appearance.code-font')).toBe(true);
    for (const role of ['ui', 'chat', 'composer', 'editor', 'terminal']) expect(ids.has('appearance.' + role + '-font')).toBe(true);
    expect(ids.has('appearance.font-size')).toBe(true);
    expect(ids.has('appearance.code-font-size')).toBe(true);
    expect(ids.has('appearance.editor-font-size')).toBe(true);
    expect(ids.has('appearance.spacing-density')).toBe(true);
    expect(ids.has('chat.follow-up-behavior')).toBe(true);
    expect(ids.has('chat.reasoning-traces')).toBe(true);
    expect(ids.has('chat.subagent-read-only-banner')).toBe(true);
    expect(ids.has('chat.question-auto-delegate')).toBe(false);
    expect(ids.has('notifications.nativeNotificationsEnabled')).toBe(true);
    expect(ids.has('notifications.notifyOnPermission')).toBe(false);
    expect(ids.has('voice.sttProvider')).toBe(true);
    expect(ids.has('voice.voiceProvider')).toBe(false);
    expect(ids.has('sessions.default-model')).toBe(false);
    expect([...ids].filter(id => id.startsWith('behavior.'))).toEqual(['behavior.system-prompt']);
    expect(ids.has('mcp-servers.mcp')).toBe(true);
    expect(ids.has('about.clear-cache')).toBe(true);

    // Ghost / removed fields must not be indexed
    expect(ids.has('appearance.pwa-install-name')).toBe(false);
    expect(ids.has('appearance.pwa-orientation')).toBe(false);
    expect(ids.has('appearance.terminal-font-size')).toBe(false);
    expect(ids.has('git.github-account')).toBe(false);
    for (const id of ['/plan', '/goal']) expect(searchSettingsFields(id, t)).toContainEqual(expect.objectContaining({ page: 'commands', id }));
    expect(searchSettingsFields('/debug', t)).toMatchObject([{ page: 'commands', id: '/debug' }]);
    expect(searchSettingsFields('内置提示词', t)).toEqual([]);
    expect(ids.has('commands.name')).toBe(false);
    expect(ids.has('skills.basic-information')).toBe(false);
  });

  it('routes General, Personalization, MCP, and About queries to the right pages', () => {
    expect(searchSettingsFields('git commit', t).map(item => item.id)).toEqual([]);
    expect(searchSettingsFields('default model', t)).toEqual([]);
    expect(searchSettingsFields('AGENTS.md', t).map(item => item.page)).toContain('behavior');
    expect(searchSettingsFields('clear cache', t).map(item => item.page)).toContain('about');
    expect(searchSettingsFields('theme', t).map(item => item.page)).toContain('general');
    expect(searchSettingsFields('logo', t).map(item => item.id)).not.toContain('appearance.sidebar-brand');
    expect(searchSettingsFields('volcengine', t).map(item => item.page)).toContain('voice');
    expect(searchSettingsFields('approval', t).map(item => item.page)).not.toContain('notifications');
  });

  it('groups search matches preserving first-seen page order', () => {
    const matches = searchSettingsFields('model', t);
    const grouped = groupSettingsSearchResults(matches);
    expect(grouped.length).toBeGreaterThan(0);
    expect(grouped.flatMap(g => g.rows)).toEqual(matches);
  });

  it('prepares collection drafts for Agent and MCP creation targets', () => {
    expect(prepareCollectionSearchTarget('mcp', 'mcp.advanced')).toEqual({ create: true, draft: { type: 'remote' } });
    expect(prepareCollectionSearchTarget('mcp', 'mcp.command')).toEqual({ create: true, draft: { type: 'local' } });
    expect(prepareCollectionSearchTarget('agents', 'agents.name')).toEqual({ create: true, draft: {} });
    expect(prepareCollectionSearchTarget('mcp-servers', 'mcp-servers.mcp')).toBeNull();
  });

  it('measures target position and scrolls once inside createSettingsTargetNavigation', async () => {
    const scrollTo = vi.fn();
    const scroll = {
      measure: vi.fn().mockResolvedValue({ pagePosition: { y: 100 } }),
      scrollTo,
    };
    const nav = createSettingsTargetNavigation(() => scroll, () => true);
    nav.onScroll({ offset: { y: 40 } });
    await nav.reveal({ measure: vi.fn().mockResolvedValue({ pagePosition: { y: 360 } }) });
    expect(scrollTo).toHaveBeenCalledExactlyOnceWith({ y: 300, animated: false });
  });
});
