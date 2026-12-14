import { expect, test } from 'vitest';
import { prepareCollectionSearchTarget, searchSettingsFields } from './settings-search-core';

test('collection search uses stable field IDs and prepares conditional editors', () => {
  expect(searchSettingsFields('子智能体', key => key).some(item => item.id === 'agents.name')).toBe(true);
  expect(prepareCollectionSearchTarget('agents', 'agents.mode')).toBeNull();
  expect(searchSettingsFields('default agent', key => key).some(item => item.id === 'sessions.default-agent')).toBe(false);
  expect(searchSettingsFields('variant', key => key).some(item => item.id === 'agents.model')).toBe(true);
  expect(prepareCollectionSearchTarget('agents', 'agents.model')).toEqual({ create: true, draft: {} });
  expect(prepareCollectionSearchTarget('mcp', 'mcp.advanced')).toEqual({ create: true, draft: { type: 'remote' } });
  expect(prepareCollectionSearchTarget('mcp', 'mcp.command')).toEqual({ create: true, draft: { type: 'local' } });
  expect(prepareCollectionSearchTarget('commands', 'agents.model')).toBeNull();
  for (const field of ['basic-information', 'description', 'instructions', 'supporting-files']) {
    expect(prepareCollectionSearchTarget('skills.installed', 'skills.' + field)).toEqual({ create: true, draft: {} });
  }
  expect(prepareCollectionSearchTarget('skills.installed', 'agents.model')).toBeNull();
  expect(prepareCollectionSearchTarget('agents', 'skills.instructions')).toBeNull();
});
