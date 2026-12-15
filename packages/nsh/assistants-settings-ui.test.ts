import { runSettingsEngineFixture } from './tests/settings-engine-fixture-runner.mjs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { expect, test } from 'vitest';
import { dict as english } from './shared/lib/i18n/messages/en';

const directory = path.dirname(fileURLToPath(import.meta.url));
test('native Bot settings collection routes to configuration, confirms destructive wipe', () => {
  const steps = [
    'await app.setViewport(350, 750);',
    'await app.waitFor("text:HTTP 503: fixture_catalog_offline");',
    'expect(app.enabled("id:assistant-settings-create")).toBe(false);',
    'expect(app.shows("id:assistant-settings-retry")).toBe(false);',
    'await app.press("id:assistants-settings-fixture-leave");', 'await app.waitFor("id:assistants-settings-away");', 'await app.back();',
    'await app.waitFor("id:assistant-settings-edit-bot/a");',
    'const group = app.layout("id:assistant-settings-group"), first = app.layout("id:assistant-settings-edit-bot/a"), second = app.layout("id:assistant-settings-edit-bot/b");',
    'expect([group.x, group.width, first.x, first.width, second.x, second.width]).toEqual([16, 318, 17, 317, 17, 317]);',
    'expect(second.y - first.y - first.height).toBe(0);',
    'expect(app.layout("id:assistant-settings-create").y < first.y).toBe(true);',
    'expect(app.accessibility("id:assistant-settings-edit-bot/b").label).toContain("Another bot with a long display name");',
    'await app.press("id:assistant-settings-edit-bot/a");',
    'await app.waitFor("id:features-bot-save");',
    'expect(app.shows("text:Message channels")).toBe(false);',
    'const botSave = app.layout("id:features-bot-save"); expect([botSave.width, botSave.height]).toEqual([40, 40]);',
    'expect(app.shows("id:features-model-picker")).toBe(true);',
    'expect(app.texts()).not.toContain("Back to chat");',
    'expect(app.texts()).not.toContain("Retry");',
    'expect(app.texts()).not.toContain("Try again");',
    'expect(app.texts()).not.toContain("Bots are unavailable on this instance.");',
    'expect(app.shows("id:opened-contact")).toBe(false);',
    'await app.waitUntil(() => app.texts().some(text => text.includes("Every 90 s after completion (UTC)")));',
    'expect(app.shows("id:assistant-tasks-error")).toBe(true);',
    'expect(app.texts()).not.toContain("Invalid interval");',
    'const audit = () => JSON.parse(app.texts().find(text => text.startsWith("{\\"requests\\":")) ?? "{}");',
    'await app.press("id:assistants-settings-fixture-audit");',
    'await app.waitUntil(() => audit().taskReads === 1);',
    'await app.setLifecycle("background"); await app.setLifecycle("active");',
    'await app.waitFor("text:Linked native schedule");',
    'await app.press("id:assistants-settings-fixture-audit");',
    'await app.waitUntil(() => audit().auditReads === 2);',
    'expect(audit()).toMatchObject({ taskReads: 2, clearAttempts: 0 });',
    'await app.press("text:Linked native schedule");',
    'await app.waitFor("text:Fixture linked schedule prompt");',
    'expect(app.texts()).toContain("/workspace/project");',
    'await app.back();',
    'expect(app.shows("id:features-bot-cancel")).toBe(false);',
    'const actionsCard = app.layout("id:features-bot-actions"), clearBtn = app.layout("id:assistant-clear-history"), deleteBtn = app.layout("id:features-bot-delete");',
    'expect(clearBtn.y).toBeGreaterThanOrEqual(actionsCard.y);',
    'expect(deleteBtn.y).toBeGreaterThanOrEqual(clearBtn.y + clearBtn.height - 1);',
    'expect(deleteBtn.y + deleteBtn.height).toBeLessThanOrEqual(actionsCard.y + actionsCard.height + 1);',
    'const beforeCancel = app.host.calls().length;',
    'await app.press("id:assistant-clear-history");',
    'await app.waitFor("id:native-confirm-action-cancel"); await app.press("id:native-confirm-action-cancel");',
    'expect(app.host.calls().length).toBe(beforeCancel);',
    'await app.press("id:assistants-settings-fixture-audit");',
    'await app.waitUntil(() => audit().auditReads === 3);',
    'expect(audit()).toMatchObject({ taskReads: 3, clearAttempts: 0 });',
    'await app.press("id:assistant-clear-history");',
    'await app.waitFor("id:native-confirm-action-clear"); await app.press("id:native-confirm-action-clear");',
    'await app.waitFor("text:Chat history cleared");',
    'await app.press("id:assistants-settings-fixture-audit");',
    'await app.waitUntil(() => app.texts().some(text => text.includes("\\"clearAttempts\\":1")));',
    'expect(JSON.parse(app.texts().find(text => text.startsWith("{\\"requests\\":")))).toMatchObject({clearAttempts:1,contactReads:0});',
    'expect(app.texts().join("\\n")).not.toContain("Unexpected assistant fixture request");',
    'await app.back();',
    'await app.waitFor("id:assistant-settings-catalog");',
    'await app.press("id:assistant-settings-create");',
    'await app.waitFor("text:Generate a random avatar");',
  ];
  const result = runSettingsEngineFixture(directory, 'assistants-settings-test-app.tsx', 'tests/assistants-settings-host.js', steps, 60_000, [], 'ios');
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
}, 75_000);

test('native Bot history reset keeps an unknown result after empty history checks and never replays the confirmed reset', () => {
  const steps = [
    'await app.waitFor("text:HTTP 503: fixture_catalog_offline");',
    'await app.press("id:assistants-settings-fixture-leave");', 'await app.waitFor("id:assistants-settings-away");', 'await app.back();',
    'await app.waitFor("id:assistant-settings-edit-bot/a");',
    'await app.press("id:assistant-settings-edit-bot/a");',
    'await app.waitFor("id:assistant-clear-history");',
    'await app.press("id:assistants-settings-fixture-unknown-reset");',
    'await app.waitFor("text:Unknown reset scenario armed");',
    'await app.press("id:assistant-clear-history");',
    'await app.waitFor("id:native-confirm-action-clear"); await app.press("id:native-confirm-action-clear");',
    'await app.waitFor("text:HTTP 500: fixture_clear_failed");',
    'expect(app.shows("id:assistant-clear-history")).toBe(true);',
    'expect(app.shows("text:Chat history cleared")).toBe(false);',
    'const confirmedDialogs = app.dialogs().length;',
    'await app.press("id:assistants-settings-fixture-audit");',
    'await app.waitUntil(() => app.texts().some(text => text.includes("\\"clearAttempts\\":1")));',
    'expect(JSON.parse(app.texts().find(text => text.startsWith("{\\"requests\\":")))).toMatchObject({clearAttempts:1,contactReads:0});',
    'await app.press("id:assistant-clear-history");',
    `await app.waitFor(${JSON.stringify('text:' + english['assistants.state.unavailable'])});`,
    'await app.press("id:assistants-settings-fixture-audit");',
    'await app.waitUntil(() => app.texts().some(text => text.includes("\\"contactReads\\":1")));',
    'expect(JSON.parse(app.texts().find(text => text.startsWith("{\\"requests\\":")))).toMatchObject({clearAttempts:1,contactReads:1});',
    'await app.press("id:assistant-clear-history");',
    'await app.press("id:assistants-settings-fixture-audit");',
    'await app.waitUntil(() => app.texts().some(text => text.includes("\\"contactReads\\":2")));',
    'expect(JSON.parse(app.texts().find(text => text.startsWith("{\\"requests\\":")))).toMatchObject({clearAttempts:1,contactReads:2});',
    'expect(app.dialogs().length).toBe(confirmedDialogs);',
    'expect(app.shows("text:Chat history cleared")).toBe(false);',
    'expect(app.texts().join("\\n")).not.toContain("Unexpected assistant fixture request");',
  ];
  const result = runSettingsEngineFixture(directory, 'assistants-settings-test-app.tsx', 'tests/assistants-settings-host.js', steps, 60_000, [], 'ios');
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
}, 75_000);
