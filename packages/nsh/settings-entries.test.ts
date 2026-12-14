import { describe, expect, it } from 'vitest';
import { normalizeSettingsPage, SETTINGS_ENTRIES } from './settings-entries';

describe('streamlined NSH settings entries contract', () => {
  it('exposes exactly 3 groups and 10 shared entries (projects moved to context menu; notifications, voice under general; AI grouped; runtime isolated)', () => {
    const groups = [...new Set(SETTINGS_ENTRIES.map(e => e.group))];
    expect(groups).toEqual(['general', 'ai', 'engine']);

    expect(SETTINGS_ENTRIES.filter(e => e.group === 'general').map(e => e.page)).toEqual([
      'general',
      'notifications',
      'voice',
      'instances',
      'providers',
    ]);
    expect(SETTINGS_ENTRIES.filter(e => e.group === 'ai').map(e => e.page)).toEqual([
      'behavior',
      'agents',
      'commands',
    ]);
    expect(SETTINGS_ENTRIES.filter(e => e.group === 'engine').map(e => e.page)).toEqual([
      'mcp-servers',
      'about',
    ]);
  });

  it('preserves current pages and routes only the MCP root to the server list', () => {
    for (const { page } of SETTINGS_ENTRIES) expect(normalizeSettingsPage(page)).toBe(page);
    for (const page of ['projects', 'archived-sessions', 'assistants', 'usage-insights', 'skills.installed'] as const) {
      expect(normalizeSettingsPage(page)).toBe(page);
    }
    expect(normalizeSettingsPage('mcp')).toBe('mcp-servers');
    expect(normalizeSettingsPage('mcp', { hasEntity: true })).toBe('mcp');
    expect(normalizeSettingsPage('mcp', { create: true })).toBe('mcp');
  });
});
