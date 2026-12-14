import { expect, test } from 'vitest';
import { retentionObject } from './settings-retention-core';
import { retentionSearchItems } from './settings-retention-search';
import { settingsSearchItems } from './settings-search-core';
import { isVisibleGlobalSession } from './shared/lib/session-retention-policy';

test.each([null, [], { partial: true }, { error: 'failed' }, { errors: ['invalid'] }, { success: false }, { ok: false }, { failed: true }])('reject incomplete retention responses %j', body => {
  expect(() => retentionObject(body)).toThrow();
});
test('the existing General page exposes all four retention controls exactly once', () => {
  expect(retentionSearchItems).toHaveLength(4);
  for (const item of retentionSearchItems) {
    expect(item.page).toBe('general');
    expect(settingsSearchItems.filter(i => i.id === item.id)).toEqual([item]);
  }
});
test('removing the frontend cleanup strategy preserves global session visibility', () => {
  expect(isVisibleGlobalSession({ title: 'ordinary' })).toBe(true);
  expect(isVisibleGlobalSession({ parentID: 'parent' })).toBe(false);
  expect(isVisibleGlobalSession({ metadata: { gcode: { assigned: { from: 'contact' } } } })).toBe(true);
  expect(isVisibleGlobalSession({ metadata: { gcode: { scheduledTask: { taskID: 'task' } } } })).toBe(false);
});
