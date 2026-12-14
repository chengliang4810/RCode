import type { I18nKey } from './shared/lib/i18n/messages/en';
import type { Icon } from './Icon';

export type SettingsPageID =
  | 'general'
  | 'projects'
  | 'instances'
  | 'providers'
  | 'behavior'
  | 'agents'
  | 'commands'
  | 'mcp-servers'
  | 'about'
  // Retained route IDs for deep links, secondary triggers, and MCP item editing:
  | 'notifications'
  | 'voice'
  | 'retention'
  | 'mcp'
  | 'archived-sessions'
  | 'assistants'
  | 'usage-insights'
  | 'skills.installed';

export type SettingsGroupID = 'general' | 'ai' | 'engine';

type IconName = Parameters<typeof Icon>[0]['name'];
export type SettingsEntry = {
  page: SettingsPageID;
  title: I18nKey;
  group: SettingsGroupID;
  icon: IconName;
};

const ENTRY_SPECS: readonly (readonly [SettingsPageID, I18nKey, SettingsGroupID, IconName])[] = [
  ['general', 'settings.nsh.page.general.title', 'general', 'settings-2'],
  ['notifications', 'settings.page.notifications.title', 'general', 'notification-3'],
  ['voice', 'settings.page.voice.title', 'general', 'mic'],
  ['instances', 'mobile.connect.saved.title', 'general', 'server'],
  ['providers', 'settings.page.providers.title', 'general', 'cloud'],
  ['behavior', 'settings.behavior.page.title', 'ai', 'brain'],
  ['agents', 'settings.page.agents.title', 'ai', 'node-tree'],
  ['commands', 'settings.page.commands.title', 'ai', 'terminal-box'],
  ['mcp-servers', 'settings.page.mcp.title', 'engine', 'file-code'],
  ['about', 'settings.page.about.title', 'engine', 'information'],
];

export const SETTINGS_ENTRIES: readonly SettingsEntry[] = ENTRY_SPECS.map(
  ([page, title, group, icon]) => ({ page, title, group, icon }),
);

/** Resolve settings page IDs to their navigation targets. */
export function normalizeSettingsPage(page: SettingsPageID, options?: { hasEntity?: boolean; create?: boolean }): SettingsPageID {
  if (page === 'mcp' && !options?.hasEntity && !options?.create) return 'mcp-servers';
  return page;
}
