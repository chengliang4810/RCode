import type { App } from '../.nsh/types/nsh/test';

export type SettingsNavigationAudit = {
  writes: Array<{ path: string; directory: string; body: unknown }>;
  requests: Array<{ path: string; resource: string; method: string; body?: unknown; expectedHost?: { hostID: string; lease: string } }>;
  runtimeScope: { hostID: string; lease: string } | null;
  rejected: unknown[]; settingsReads: number;
  notification: { configurations: unknown[]; osAuthorization: string; scheduled: number };
};
type Check = (value: unknown) => { toBe: (value: unknown) => void; toEqual: (value: unknown) => void; toHaveLength: (value: number) => void; toContain: (value: unknown) => void };

/** NSH's public Keyboard.press models a hardware keyboard, including one attached to iOS. */
export async function verifyCommandPaletteToggle(app: Pick<App, 'waitFor' | 'value'> & { keyboard: Pick<App['keyboard'], 'press'> }, check: Check) {
  await app.keyboard.press('mod+p');
  await app.waitFor('id:projects-global-search');
  await app.keyboard.press('mod+p');
  await app.waitFor('id:projects-global-search', { state: 'gone' });
  await app.waitFor('id:composer');
  check(app.value('id:composer')).toBe('Unsaved actual worktree draft');
}

/** Headless texts expose content only, not NavPage's system navigation title. UIKit owns that title's visual acceptance. */
export function verifySettingsHomeContent(app: Pick<App, 'shows' | 'texts'>, check: Check) {
  check(app.shows('id:settings-search')).toBe(true);
  check(app.texts().filter(value => value === 'Settings')).toHaveLength(0);
}

/** The task list identifies the session picker even when native navigation titles are omitted. */
export async function verifySessionSwitcherBack(app: Pick<App, 'waitFor' | 'value' | 'back' | 'shows'> & { keyboard: Pick<App['keyboard'], 'press'> }, check: Check) {
  await app.keyboard.press('mod+b');
  await app.waitFor('id:session-switcher-tasks');
  check(app.shows('id:composer')).toBe(false);
  await app.back();
  await app.waitFor('id:session-switcher-tasks', { state: 'gone' });
  await app.waitFor('id:composer');
  check(app.value('id:composer')).toBe('Unsaved actual worktree draft');
}

/** Public session row under its owning project. No route/state injection. */
export async function enterActualChat(app: App, check: Check) {
  await app.waitFor('text:Actual parent project');
  const session = 'id:projects-card-second >> id:project-session-ses_actual';
  await app.waitFor(session);
  await app.press(session);
  await app.waitFor('id:composer');
  await app.type('id:composer', 'Unsaved actual worktree draft');
  check(app.value('id:composer')).toBe('Unsaved actual worktree draft');
}

/** Keep ordinary character-stream typing; a keyboard-only suffix probes focus without targeting/focusing a replacement editor. */
export async function typeSettingsURL(app: Pick<App, 'clear' | 'type' | 'value'> & { keyboard: Pick<App['keyboard'], 'press'> }, check: Check) {
  const url = 'https://mcp.example.invalid/edited';
  await app.clear('id:settings-url');
  await app.type('id:settings-url', url);
  check(app.value('id:settings-url')).toBe(url);
  await app.keyboard.press('x');
  check(app.value('id:settings-url')).toBe(url + 'x');
  await app.keyboard.press('backspace');
  check(app.value('id:settings-url')).toBe(url);
}

/** File demand is explicit user input; local command selection is allowed to cancel its own pending debounce. */
export async function verifyActualFileSearch(app: Pick<App, 'type' | 'clear' | 'value' | 'waitFor' | 'shows'>, audit: () => SettingsNavigationAudit, check: Check) {
  await app.type('id:projects-global-search', 'worktree-scope-proof');
  check(app.value('id:projects-global-search')).toBe('worktree-scope-proof');
  await app.waitFor('id:projects-search-file:/fixture/second/.worktrees/topic:notes/worktree-scope-proof.txt');
  await app.waitFor('text:Loading...', { state: 'gone' });
  check(app.shows('id:projects-search-retry')).toBe(false);
  check(audit().requests.some(row => row.path === '/api/fs/find' && row.method === 'GET' && row.resource === '/api/fs/find?location%5Bdirectory%5D=%2Ffixture%2Fsecond%2F.worktrees%2Ftopic&query=worktree-scope-proof&limit=40&type=file')).toBe(true);
  await app.clear('id:projects-global-search');
}

/** Chat's real native/headless header menu; no synthetic settings trigger. */
export async function chatMcpScenario(app: App, audit: () => SettingsNavigationAudit, check: Check) {
  await enterActualChat(app, check);
  await app.press('id:chat-header-root >> id:chat-header-options');
  await app.waitFor('id:chat-menu-mcp');
  await app.press('id:chat-menu-mcp');
  const toggle = 'id:chat-mcp-toggle-scope-mcp';
  await app.waitFor(toggle);
  await app.waitUntil(() => app.enabled(toggle));
  await app.press(toggle);
  const disconnect = '/api/experimental/mcp/scope-mcp/disconnect';
  const scope = '?location%5Bdirectory%5D=%2Ffixture%2Fsecond%2F.worktrees%2Ftopic';
  await app.waitUntil(() => {
    const requests = audit().requests;
    const index = requests.findIndex(row => row.path === disconnect && row.method === 'POST' && row.resource === disconnect + scope);
    return index >= 0 && app.enabled(toggle) && requests.slice(index + 1).some(row => row.method === 'GET' && row.resource === '/api/mcp' + scope);
  });
  check(app.shows('id:chat-mcp-unconfirmed')).toBe(false);
  await app.press('id:chat-mcp-close');
  await app.waitFor('id:chat-mcp-sheet', { state: 'gone' });
  await app.waitFor('id:composer');
  check(app.value('id:composer')).toBe('Unsaved actual worktree draft');
  const value = audit();
  check(value.requests.filter(row => row.path === disconnect).length).toBe(1);
  check(value.writes).toEqual([]);
  check(value.rejected).toEqual([]);
  check(value.notification.osAuthorization).toBe('unknown');
  check(value.notification.scheduled).toBe(0);
}

/** All entries and list->editor callbacks belong to the mounted production Settings owners. */
export async function scopedSettingsScenario(app: App, audit: () => SettingsNavigationAudit, check: Check, searchSelector = '', viaSwitcher = false) {
  await enterActualChat(app, check);
  await verifyCommandPaletteToggle(app, check);
  if (viaSwitcher) {
    await verifySessionSwitcherBack(app, check);
    await app.keyboard.press('mod+p');
  } else if (searchSelector) {
    // Optional only for an actual existing visual entry; the default is the Web hardware shortcut.
    if (!app.shows(searchSelector) && searchSelector.startsWith('id:chat-menu-')) await app.press('id:chat-header-root >> id:chat-header-options');
    await app.waitFor(searchSelector);
    await app.press(searchSelector);
    if (app.shows('id:projects-open-search')) await app.press('id:projects-open-search');
  } else await app.keyboard.press('mod+p');
  await app.waitFor('id:projects-global-search');
  await verifyActualFileSearch(app, audit, check);
  await app.type('id:projects-global-search', 'Open Settings');
  await app.waitFor('id:projects-search-command:open-settings');
  await app.press('id:projects-search-command:open-settings');
  await app.waitFor('id:settings-search');
  verifySettingsHomeContent(app, check);

  await app.press('text:Subagents');
  await app.waitFor('text:global-agent');
  await app.press('text:global-agent');
  await app.waitUntil(() => app.value('id:settings-description') === 'Unscoped user agent');
  await app.clear('id:settings-description');
  await app.type('id:settings-description', 'Saved globally');
  check(audit().writes).toHaveLength(0);
  await app.type('id:settings-steps', '');
  await app.waitUntil(() => audit().writes.length === 1);
  await app.waitFor('id:settings-feedback', { state: 'gone' });
  await app.back();
  await app.back();
  await app.waitFor('id:settings-search');

  for (let step = 0; step < 3 && !app.shows('id:composer'); step++) await app.back();
  await app.waitFor('id:composer');
  check(app.value('id:composer')).toBe('Unsaved actual worktree draft');
  await app.waitFor('text:global-skill');
  await app.press('text:global-skill');
  await app.waitUntil(() => app.value('id:settings-instructions') === 'Global instructions');
  await app.clear('id:settings-instructions');
  await app.type('id:settings-instructions', 'Global instructions edited');
  check(audit().writes).toHaveLength(1);
  await app.type('id:settings-description', '');
  await app.waitUntil(() => audit().writes.length === 2);
  await app.waitFor('id:settings-feedback', { state: 'gone' });
  await app.back();
  await app.waitFor('id:composer');
  check(app.value('id:composer')).toBe('Unsaved actual worktree draft');
  await app.keyboard.press('mod+p');
  await app.waitFor('id:projects-global-search');
  await app.type('id:projects-global-search', 'Open Settings');
  await app.waitFor('id:projects-search-command:open-settings');
  await app.press('id:projects-search-command:open-settings');
  await app.waitFor('id:settings-search');
  await app.press('text:MCP');
  await app.waitFor('text:global-mcp');
  await app.press('text:global-mcp');
  await app.waitUntil(() => app.value('id:settings-url') === 'https://mcp.example.invalid/global');
  await typeSettingsURL(app, check);
  check(audit().writes).toHaveLength(2);
  await app.type('id:settings-timeout', '');
  await app.waitUntil(() => audit().writes.length === 3);
  await app.waitFor('id:settings-feedback', { state: 'gone' });
  await app.back();
  await app.back();
  await app.waitFor('id:settings-search');
  verifySettingsHomeContent(app, check);
  for (let step = 0; step < 3 && !app.shows('id:composer'); step++) await app.back();
  await app.waitFor('id:composer');
  check(app.value('id:composer')).toBe('Unsaved actual worktree draft');
  const value = audit();
  check(value.writes).toEqual([
    { path: '/api/config/agents/global-agent', body: { native: { description: 'Saved globally' }, scope: 'user' } },
    { path: '/api/config/skills/global-skill', body: { instructions: 'Global instructions edited', targetPath: '/fixture/home/.agents/skills/global-skill/SKILL.md' } },
    { path: '/api/config/mcp/global-mcp', body: { url: 'https://mcp.example.invalid/edited', scope: 'user' } },
  ]);
  check(value.rejected).toEqual([]);
  check(value.requests.some(row => row.path === '/api/fs/find' && row.resource.includes('location%5Bdirectory%5D=%2Ffixture%2Fsecond%2F.worktrees%2Ftopic'))).toBe(true);
  check(value.requests.filter(row => row.path === '/api/fs/find').every(row => row.method === 'GET' && row.resource.startsWith('/api/fs/find?location%5Bdirectory%5D=%2Ffixture%2Fsecond%2F.worktrees%2Ftopic&query=') && row.resource.endsWith('&limit=40&type=file'))).toBe(true);
}

export async function chatSkillScenario(app: App, audit: () => SettingsNavigationAudit, check: Check) {
  await enterActualChat(app, check);
  const from = audit().requests.length;
  await app.waitFor('text:shared-skill');
  await app.press('text:shared-skill');
  await app.waitFor('text:Project instructions only');
  check(app.shows('id:settings-instructions')).toBe(false);
  check(app.shows('id:settings-entity-delete')).toBe(false);
  await app.press('text:guide.txt');
  await app.waitFor('text:Project file only');
  check(app.shows('id:settings-skill-file-content')).toBe(false);
  check(app.shows('id:settings-skill-file-save')).toBe(false);
  await app.press('id:settings-skill-file-close');
  await app.waitFor('id:settings-skill-file-editor', { state: 'gone' });
  await app.back();
  await app.waitFor('id:composer');
  check(app.value('id:composer')).toBe('Unsaved actual worktree draft');
  const value = audit();
  const reads = value.requests.slice(from).filter(row => row.path.startsWith('/api/config/skills'));
  const scope = 'directory=%2Ffixture%2Fsecond%2F.worktrees%2Ftopic';
  check(reads.map(row => row.path)).toEqual(['/api/config/skills', '/api/config/skills/shared-skill', '/api/config/skills/shared-skill/files/guide.txt']);
  check(reads.every(row => row.method === 'GET' && row.resource.includes(scope))).toBe(true);
  check(value.writes).toEqual([]);
  check(value.rejected).toEqual([]);
}

export async function globalSkillsScenario(app: App, audit: () => SettingsNavigationAudit, check: Check) {
  await app.waitFor('text:global-skill');
  await app.press('text:global-skill');
  await app.waitUntil(() => app.value('id:settings-instructions') === 'Global instructions');
  await app.back();
  await app.waitFor('text:shared-skill');
  await app.press('text:shared-skill');
  await app.waitUntil(() => app.value('id:settings-instructions') === 'Global instructions only');
  check(app.enabled('id:settings-instructions')).toBe(true);
  check(app.shows('text:guide.txt')).toBe(false);
  await app.back();
  await app.back();
  await app.waitFor('id:settings-search');
  const value = audit();
  const calls = value.requests.filter(row => row.path.startsWith('/api/config/skills'));
  for (const resource of ['/api/config/skills?summary=true', '/api/config/skills/global-skill', '/api/config/skills/shared-skill']) check(calls.some(row => row.method === 'GET' && row.resource === resource)).toBe(true);
  check(calls.every(row => !row.resource.includes('directory'))).toBe(true);
  check(value.requests.some(row => row.path === '/api/location' || row.path === '/api/permission/saved')).toBe(false);
  check(value.writes).toEqual([]);
  check(value.rejected).toEqual([]);
}

export async function globalSettingsScenario(app: App, audit: () => SettingsNavigationAudit, check: Check) {
  await app.waitFor('id:settings-search');
  await app.waitFor('text:Settings');
  check(app.shows('text:Skills')).toBe(false);
  check(app.shows('id:settings-nav-skills.installed')).toBe(false);
  for (const [entry, row, field, expected] of [
    ['Subagents', 'global-agent', 'settings-description', 'Unscoped user agent'],
    ['MCP', 'global-mcp', 'settings-url', 'https://mcp.example.invalid/global'],
  ]) {
    await app.press('text:' + entry);
    await app.waitFor('text:' + row);
    await app.press('text:' + row);
    await app.waitUntil(() => app.value('id:' + field) === expected);
    await app.back();
    await app.back();
    await app.waitFor('id:settings-search');
  }
  const value = audit();
  check(value.requests.some(row => row.path.startsWith('/api/config/skills'))).toBe(false);
  const calls = value.requests.filter(row => ['/api/agent', '/api/config/agents/metadata', '/api/config/agents/global-agent/config', '/api/config/mcp', '/api/mcp'].includes(row.path));
  check(calls.length > 0).toBe(true);
  for (const path of ['/api/config/agents/global-agent/config', '/api/config/mcp']) check(calls.some(row => row.path === path)).toBe(true);
  check(calls.every(row => !row.resource.includes('directory'))).toBe(true);
  check(value.requests.some(row => row.path === '/api/location' || row.path === '/api/permission/saved')).toBe(false);
  check(value.writes).toEqual([]);
  check(value.rejected).toEqual([]);
}
