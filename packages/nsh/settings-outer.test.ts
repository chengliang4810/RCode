import { runSettingsEngineFixture } from './tests/settings-engine-fixture-runner.mjs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { expect, test } from 'vitest';

const directory = path.dirname(fileURLToPath(import.meta.url));
function nativeTest(steps: string[], platform = 'ios') {
  const result = runSettingsEngineFixture(directory, 'settings-outer-test-app.tsx', 'tests/settings-outer-native-host.js', steps, 35_000, ['notification.status', 'notification.openSettings', 'notification.configure', 'connection.select'], platform);
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
}
const providerAudit = (visibilityAttempts: number, modelAttempts: number) => [
  'await app.press("id:settings-provider-fixture-audit");',
  `await app.waitUntil(() => app.texts().some(text => text.startsWith(${JSON.stringify(`{"visibilityAttempts":${visibilityAttempts},"modelAttempts":${modelAttempts},`)})));`,
];
const providerSnapshot = 'JSON.parse(app.texts().find(text => text.startsWith("{\\"visibilityAttempts\\":")))';

test('project settings has a real list/editor, retains a failed draft and round-trips only its metadata', () => {
  nativeTest([
    'await app.waitUntil(() => app.enabled("id:settings-project-fixture-open"));',
    'await app.press("id:settings-project-fixture-open");',
    'await app.waitFor("text:Native workspace");',
    'await app.press("text:Native workspace");',
    'await app.waitFor("id:settings-project-label");',
    'await app.type("id:settings-project-label", "Edited project");',
    'const draft = app.value("id:settings-project-label");',
    'await app.submit("id:settings-project-label");',
    'await app.waitFor("text:HTTP 409: Fixture project conflict");',
    'expect(app.value("id:settings-project-label")).toBe(draft);',
    'await app.press("id:settings-project-retry");',
    'await app.waitFor("text:Saved");',
    'await app.back();',
    'await app.waitFor("text:" + draft);',
    'await app.press("text:" + draft);',
    'await app.waitFor("id:settings-project-label");',
    'expect(app.value("id:settings-project-label")).toBe(draft);',
  ]);
}, 45_000);

test('behavior saves the global document alone and refreshes its revision for the next edit', () => {
  nativeTest([
    'await app.press("text:Personalization");',
    'const editor = "id:settings-behavior-prompt";',
    'await app.waitFor(editor);',
    'for (const edit of ["First edit", "Second edit"]) {',
    '  await app.type(editor, edit);',
    '  const draft = app.value(editor);',
    '  await app.type("id:settings-fixture-focus", "");',
    '  await app.waitFor("text:Personalization settings saved");',
    '  await app.back();',
    '  await app.press("text:Personalization");',
    '  await app.waitFor(editor);',
    '  expect(app.value(editor)).toBe(draft.endsWith("\\n") ? draft : draft + "\\n");',
    '}',
  ]);
}, 45_000);

test('personalization retries document readback without rewriting AGENTS.md', () => {
  nativeTest([
    'await app.setViewport(350, 560);',
    'await app.waitFor("text:Personalization");',
    'await app.press("text:Personalization");',
    'await app.waitFor("id:settings-behavior-prompt");',
    'expect(app.shows("id:settings-basics-save")).toBe(false);',
    'const editor = app.layout("id:settings-behavior-prompt");',
    'expect(editor.height).toBeGreaterThanOrEqual(160);',
    'const field = "id:settings-behavior-prompt", original = "Original rules\\n";',
    'await app.waitUntil(() => app.value(field) === original);',
    'const addition = "\\nNative fixture rules\\n" + "Preserve this long instruction line.\\n".repeat(14);',
    'const expected = addition + original;',
    'await app.paste(field, { text: addition });',
    'expect(app.value(field)).toBe(expected);',
    'await app.type("id:settings-fixture-focus", "");',
    'await app.waitFor("id:settings-behavior-retry");',
    'await app.waitUntil(() => app.enabled("id:settings-behavior-retry"));',
    'expect(app.value(field)).toBe(expected);',
    'await app.press("id:settings-behavior-retry");',
    'await app.waitFor("text:Personalization settings saved");',
    'expect(app.value(field)).toBe(expected);',
    'await app.back();',
    'await app.press("text:Personalization");',
    'await app.waitFor("id:settings-behavior-prompt");',
    'expect(app.value(field)).toBe(expected);',
  ]);
}, 45_000);

test('instances keeps saved connections in bounded rows and cancelling deletion leaves the exact instance intact', () => {
  nativeTest([
    'await app.setViewport(350, 650);',
    'await app.press("id:settings-nav-instances");',
    'const first = "id:connection-row-outer-settings-fixture";',
    'const other = "id:connection-row-outer-settings-fixture-other";',
    'const remove = "id:connection-delete-outer-settings-fixture-other";',
    'await app.waitFor(other);',
    'expect(app.layout(first).x).toBe(17);',
    'expect(app.layout(first).width).toBe(317);',
    'expect(app.layout(other).y).toBe(app.layout(first).y + app.layout(first).height);',
    'expect(app.layout(remove).width).toBe(36);',
    'expect(app.accessibility(remove).label).toContain("Synthetic B");',
    'expect(app.enabled("id:connection-switch-outer-settings-fixture")).toBe(false);',
    'expect(app.enabled("id:connection-switch-outer-settings-fixture-other")).toBe(true);',
    'expect(app.texts().some(text => text.includes("https://settings-"))).toBe(false);',
    'expect(app.shows("id:connection-rename-outer-settings-fixture")).toBe(false);',
    'await app.press("id:connection-edit-outer-settings-fixture");',
    'await app.waitFor("text:edit:outer-settings-fixture");',
    'await app.press("id:connection-edit-outer-settings-fixture-other");',
    'await app.waitFor("text:edit:outer-settings-fixture-other");',
    'app.onDialog(() => "Cancel");',
    'await app.press(remove);',
    'expect(app.dialogs().length).toBe(1);',
    'expect(JSON.stringify(app.dialogs()[0])).toContain("Synthetic B");',
    'expect(app.shows(other)).toBe(true);',
    'expect(app.shows(first)).toBe(true);',
    'await app.press("id:settings-instances-use-link");',
    'await app.waitFor("id:welcome-pairing-link");',
    'expect(app.shows("id:welcome-open-history")).toBe(false);',
    'await app.type("id:welcome-pairing-link", "invalid");',
    'await app.press("id:welcome-pairing-submit");',
    'await app.waitFor("id:welcome-sheet-error");',
    'await app.press("id:welcome-sheet-close");',
    'await app.waitUntil(() => app.enabled("id:settings-instances-use-link"));',
    'expect(app.shows(other)).toBe(true);',
    'const switchTarget = "id:connection-switch-outer-settings-fixture-other";',
    'await app.press(switchTarget);',
    'await app.waitFor("text:Could not reach that GCode server.");',
    'expect(app.enabled("id:connection-switch-outer-settings-fixture")).toBe(false);',
    'await app.press(switchTarget);',
    'await app.waitFor("id:settings-nav-instances");',
    'await app.press("id:settings-nav-instances");',
    'await app.waitFor(switchTarget);',
    'expect(app.enabled(switchTarget)).toBe(false);',
  ]);
}, 45_000);

test('built-in skills and supporting files remain readable without exposing writable controls', () => {
  nativeTest([
    'await app.waitFor("id:fixture-skills");',
    'await app.press("id:fixture-skills");',
    'await app.waitFor("text:builtin-fixture");',
    'await app.press("text:builtin-fixture");',
    'await app.waitFor("text:Read only fixture instructions");',
    'expect(app.texts().includes("Save")).toBe(false);',
    'expect(app.texts().includes("Delete")).toBe(false);',
    'await app.press("text:reference.md");',
    'await app.waitFor("text:Read only supporting file");',
    'expect(app.texts().includes("Save")).toBe(false);',
    'expect(app.texts().includes("Delete")).toBe(false);',
    'await app.back();',
    'await app.waitFor("text:Read only fixture instructions");',
  ]);
}, 45_000);

test('native notification permission and immediate saves preserve the notification focus mode', () => {
  nativeTest([
    'await app.waitFor("text:Notifications");',
    'await app.press("text:Notifications");',
    'await app.waitFor("text:Denied — enable notifications in iOS Settings.");',
    'await app.waitUntil(() => app.enabled("id:notification-enable-off"));',
    'expect(app.shows("id:settings-notifications-focused")).toBe(false);',
    'await app.waitFor("id:notification-native-policy");',
    'await app.press("id:notification-enable-off");',
    'await app.waitFor("text:Saved");',
    'await app.back();',
    'await app.press("id:settings-outer-audit");',
    'await app.waitUntil(() => app.texts().some(text => text.includes("\\\"writes\\\":1")));',
    `const off = JSON.parse(app.texts().find(text => text.startsWith(${JSON.stringify('{"enabled":')})));`,
    'expect(off).toEqual({enabled:false,notificationMode:"hidden-only",writes:1,configurations:2,authorization:"denied"});',
    'await app.press("text:Notifications");',
    'await app.waitFor("text:Denied — enable notifications in iOS Settings.");',
    'await app.setViewport(390, 844);',
    'const openSettingsBtn = app.layout("id:notification-settings");',
    'const testNotificationBtn = app.layout("id:notification-test");',
    'expect(openSettingsBtn.x).toBeGreaterThanOrEqual(16);',
    'expect(openSettingsBtn.x + openSettingsBtn.width).toBeLessThanOrEqual(374);',
    'expect(openSettingsBtn.clipped).toBe(false);',
    'expect(testNotificationBtn.x).toBeGreaterThanOrEqual(16);',
    'expect(testNotificationBtn.x + testNotificationBtn.width).toBeLessThanOrEqual(374);',
    'expect(testNotificationBtn.clipped).toBe(false);',
    'const lightBtnBg = app.viewStyle("id:notification-settings").backgroundColor;',
    'await app.setColorScheme("dark");',
    'const darkBtnBg = app.viewStyle("id:notification-settings").backgroundColor;',
    'expect(lightBtnBg).toBe("#78788024");',
    'expect(darkBtnBg).toBe("#76768047");',
    'await app.setColorScheme("light");',
    'await app.press("id:notification-enable-on");',
    'await app.waitFor("id:notification-error");',
    'await app.press("id:notification-settings");',
    'await app.back();',
    'await app.press("text:Notifications");',
    'await app.waitFor("text:Allowed");',
    'await app.press("id:notification-enable-on");',
    'await app.waitFor("text:Saved");',
    'await app.back();',
    'await app.press("id:settings-outer-audit");',
    'await app.waitUntil(() => app.texts().some(text => text.includes("\\\"writes\\\":2")));',
    `const on = JSON.parse(app.texts().find(text => text.startsWith(${JSON.stringify('{"enabled":')})));`,
    'expect(on).toEqual({enabled:true,notificationMode:"hidden-only",writes:2,configurations:3,authorization:"authorized"});',
  ]);
}, 45_000);

test('back from the native model editor dismisses only its Sheet and discards the unsaved edit', () => {
  nativeTest([
    'await app.waitFor("text:Custom providers");',
    'await app.press("text:Custom providers");',
    'await app.waitFor("text:Fixture provider");',
    'await app.press("text:Fixture provider");',
    'await app.waitFor("text:Fixture model");',
    'await app.press("text:Fixture model");',
    'await app.waitFor("id:settings-model-name");',
    'await app.type("id:settings-model-name", "Discard this edit");',
    'await app.back();',
    'await app.waitFor("id:settings-model-name", { state: "gone" });',
    'await app.waitFor("id:settings-provider-toggle-model");',
    'await app.press("text:Fixture model");',
    'await app.waitFor("id:settings-model-name");',
    'expect(app.value("id:settings-model-name")).toBe("Fixture model");',
  ], 'macos');
}, 45_000);

test('Provider model add/remove keeps its row on failure and round-trips the shared picker preference', () => {
  nativeTest([
    'await app.waitFor("text:Custom providers");',
    'await app.press("text:Custom providers");',
    'await app.waitFor("text:Fixture provider");',
    'await app.press("text:Fixture provider");',
    'await app.waitFor("id:settings-provider-toggle-model");',
    'await app.waitUntil(() => app.enabled("id:settings-provider-toggle-model"));',
    'expect(app.accessibility("id:settings-provider-toggle-model").label).toBe("Remove model");',
    'await app.press("id:settings-provider-fixture-preflight");',
    'await app.waitFor("text:Visibility preflight armed");',
    'await app.press("id:settings-provider-toggle-model");',
    'await app.waitFor("text:HTTP 500: Failed to read settings");',
    'expect(app.accessibility("id:settings-provider-toggle-model").label).toBe("Remove model");',
    ...providerAudit(0, 0),
    `expect(${providerSnapshot}.hiddenModels).toEqual([{providerID:"unrelated",modelID:"preserved"}]);`,
    'await app.press("id:settings-provider-toggle-model");',
    'await app.waitFor("text:Removed model");',
    'expect(app.accessibility("id:settings-provider-toggle-model").label).toBe("Add model");',
    ...providerAudit(1, 0),
    `expect(${providerSnapshot}.hiddenModels).toEqual([{providerID:"unrelated",modelID:"preserved"},{providerID:"fixture",modelID:"model"}]);`,
    'await app.back();',
    'await app.press("text:Fixture provider");',
    'await app.waitFor("id:settings-provider-toggle-model");',
    'expect(app.accessibility("id:settings-provider-toggle-model").label).toBe("Add model");',
    'await app.press("id:settings-provider-toggle-model");',
    'await app.waitFor("text:Models · 1 added");',
    'expect(app.accessibility("id:settings-provider-toggle-model").label).toBe("Remove model");',
    ...providerAudit(2, 0),
    `expect(${providerSnapshot}.hiddenModels).toEqual([{providerID:"unrelated",modelID:"preserved"}]);`,
  ], 'macos');
}, 45_000);

test('model Sheet shows a rejected save in place, preserves the draft and refreshes its catalog after retry', () => {
  nativeTest([
    'await app.waitFor("text:Custom providers");',
    'await app.press("text:Custom providers");',
    'await app.waitFor("text:Fixture provider");',
    'await app.press("text:Fixture provider");',
    'await app.waitFor("text:Fixture model");',
    'await app.press("text:Fixture model");',
    'await app.waitFor("id:settings-model-name");',
    'await app.type("id:settings-model-name", "Native model edit");',
    'const draft = app.value("id:settings-model-name");',
    'await app.press("id:settings-provider-model-save");',
    'await app.waitFor("text:Enter a valid model ID and positive whole-number token limits. Output cannot exceed context.");',
    'expect(app.value("id:settings-model-name")).toBe(draft);',
    'expect(app.shows("text:Edit model")).toBe(true);',
    'expect(app.shows("id:settings-provider-model-id")).toBe(true);',
    'expect(app.value("id:settings-provider-model-id")).toBe("model");',
    'expect(app.shows("id:settings-model-name")).toBe(true);',
    'expect(app.shows("id:settings-provider-model-save")).toBe(true);',
    'await app.waitFor("id:settings-feedback", { state: "gone" });',
    'await app.press("id:settings-provider-model-save");',
    'await app.waitFor("id:settings-provider-toggle-model");',
    'expect(app.shows("id:settings-model-name")).toBe(false);',
    'await app.waitFor("text:" + draft);',
    'await app.waitFor("id:settings-feedback", { state: "gone" });',
    ...providerAudit(0, 2),
    `expect(${providerSnapshot}.model.name).toBe(draft.trim());`,
    'await app.press("text:" + draft);',
    'await app.waitFor("id:settings-model-name");',
    'expect(app.value("id:settings-model-name")).toBe(draft);',
  ], 'macos');
}, 45_000);

test('Settings field search carries a stable target into the General page for follow-up behavior', () => {
  nativeTest([
    'await app.waitFor("id:settings-search");',
    'await app.type("id:settings-search", "steer");',
    'await app.waitFor("id:settings-search-chat.follow-up-behavior");',
    'await app.press("id:settings-search-chat.follow-up-behavior");',
    'await app.waitFor("id:settings-target-chat.follow-up-behavior");',
    'await app.waitFor("text:Follow-up behavior");',
  ]);
}, 45_000);

test('Settings root search and navigation use mobile geometry and restore the list after clearing', () => {
  nativeTest([
    'await app.setViewport(390, 844);',
    'await app.waitFor("id:settings-search");',
    'expect(app.layout("id:settings-search-field").height).toBe(44);',
    'expect(app.layout("id:settings-search-field").width).toBe(358);',
    'expect(app.layout("id:settings-nav-general").height).toBe(55);',
    'expect(app.layout("id:settings-nav-notifications").y - app.layout("id:settings-nav-general").y).toBe(55);',
    'expect(app.accessibility("id:settings-nav-instances").label).toBe("Switch instance");',
    'expect(app.viewStyle("id:outer-header-fade").opacity).toBe(0);',
    'await app.scroll("id:settings-home-scroll", 80);',
    'await app.waitUntil(() => app.viewStyle("id:outer-header-fade").opacity === 1);',
    'await app.scroll("id:settings-home-scroll", -80);',
    'await app.waitUntil(() => app.viewStyle("id:outer-header-fade").opacity === 0);',
    'expect(app.accessibility("id:settings-search").label).toBe("Search settings");',
    'await app.type("id:settings-search", "not-a-setting");',
    'await app.waitFor("id:settings-search-empty");',
    'expect(app.shows("id:settings-nav-general")).toBe(false);',
    'await app.keyboard.press("enter");',
    'expect(app.shows("id:settings-search-empty")).toBe(true);',
    'expect(app.accessibility("id:settings-search-clear").label).toBe("Clear settings search");',
    'await app.press("id:settings-search-clear");',
    'await app.waitFor("id:settings-nav-general");',
    'expect(app.value("id:settings-search")).toBe("");',
    'expect(app.shows("id:settings-search-clear")).toBe(false);',
    'await app.type("id:settings-search", "not-a-setting");',
    'await app.keyboard.press("escape");',
    'expect(app.value("id:settings-search")).toBe("");',
  ]);
}, 45_000);

test('Settings search shows the localized reasoning description and opens its General settings anchor', () => {
  nativeTest([
    'await app.type("id:settings-search", "reasoning traces");',
    'await app.waitFor("id:settings-search-chat.reasoning-traces");',
    'expect(app.accessibility("id:settings-search-chat.reasoning-traces").label).toBe("Show Reasoning Traces");',
    'expect(app.texts().filter(text => text === "General")).toHaveLength(1);',
    'expect(app.texts().some(text => text.startsWith("Turning this off skips reasoning parts entirely,"))).toBe(true);',
    'await app.keyboard.press("enter");',
    'await app.waitFor("id:settings-target-chat.reasoning-traces");',
    'expect(app.shows("text:Show Reasoning Traces")).toBe(true);',
  ]);
}, 45_000);

test('Settings hardware arrows wrap and Enter opens the selected measured target', () => {
  nativeTest([
    'await app.type("id:settings-search", "AGENTS.md");',
    'await app.waitFor("id:settings-search-agents.project-rules");',
    'await app.waitFor("id:settings-search-behavior.system-prompt");',
    'await app.keyboard.press("up");',
    'await app.keyboard.press("down");',
    'await app.keyboard.press("down");',
    'await app.keyboard.press("enter");',
    'await app.waitFor("id:settings-target-behavior.system-prompt");',
    'await app.back();',
    'expect(app.value("id:settings-search")).toBe("AGENTS.md");',
  ]);
}, 45_000);

test('Archived sessions opens the project and preview, then retries restore by verifying its own directory', () => {
  nativeTest([
    'await app.waitFor("id:fixture-archive");',
    'await app.press("id:fixture-archive");',
    'await app.waitFor("text:Back to projects");',
    'await app.press("text:Back to projects");',
    'await app.waitFor("role:button[archived-worktree]");',
    'await app.press("role:button[archived-worktree]");',
    'await app.waitFor("text:Archived fixture session");',
    'await app.press("text:Preview");',
    'await app.waitFor("text:Archived fixture transcript");',
    'await app.press("id:archived-session-restore");',
    'await app.waitFor("text:Failed to restore session");',
    'await app.press("id:archived-session-restore");',
    'await app.waitFor("text:Back to projects");',
    'expect(app.shows("text:Archived fixture transcript")).toBe(false);',
  ]);
}, 45_000);

test.each(['ios', 'android'])('paired %s shows models without credential or mutation controls', platform => {
  nativeTest([
    'await app.waitFor("text:Custom providers");',
    'await app.press("text:Custom providers");',
    'await app.waitFor("text:Fixture provider");',
    'expect(app.shows("id:settings-provider-add")).toBe(false);',
    'await app.press("text:Fixture provider");',
    'await app.waitFor("text:Fixture model");',
    'for (const id of ["delete", "copy", "export", "config-edit", "edit-model", "toggle-model", "remove-all", "add-all"]) expect(app.shows("id:settings-provider-" + id)).toBe(false);',
    ...providerAudit(0, 0),
  ], platform);
}, 45_000);

test('custom provider form uses aligned full-width controls at narrow desktop width', () => {
  nativeTest([
    'await app.setViewport(320, 950);',
    'await app.press("text:Custom providers");',
    'await app.waitFor("id:settings-provider-import-entry");',
    'await app.press("id:settings-provider-import-entry");',
    'await app.waitFor("id:settings-provider-name");',
    'const name = app.layout("id:settings-provider-name");',
    'expect(name.width).toBeGreaterThan(app.layout("id:settings-provider-form").width - 48);',
    'for (const id of ["protocol", "url", "key"]) {',
    '  const field = app.layout("id:settings-provider-" + id);',
    '  expect(Math.abs(field.x - name.x)).toBeLessThan(1);',
    '  expect(Math.abs(field.width - name.width)).toBeLessThan(1);',
    '}',
    'await app.type("id:settings-provider-url", "https://example.com?private=hidden");',
    'const fieldLayout = () => JSON.stringify(["url", "protocol", "key"].map(id => app.layout("id:settings-provider-" + id)));',
    'const beforeHelp = fieldLayout();',
    'await app.press("id:settings-provider-url-info");',
    'await app.waitFor("id:settings-provider-url-details");',
    'expect(fieldLayout()).toBe(beforeHelp);',
    'expect(app.texts().some(text => text.includes("Append #"))).toBe(true);',
    'await app.keyboard.press("escape");',
    'await app.waitFor("id:settings-provider-url-details", { state: "gone" });',
    'expect(fieldLayout()).toBe(beforeHelp);',
    'expect(app.texts().some(text => text.includes("Request URL") && text.includes("private="))).toBe(false);',
    'await app.type("id:settings-provider-key", "fixture");',
    'await app.press("id:settings-provider-toggle-key");',
    'expect(app.value("id:settings-provider-key")).toBe("fixture");',
    'await app.press("id:settings-provider-toggle-key");',
    'expect(app.shows("id:settings-provider-add-model")).toBe(true);',
  ], 'macos');
}, 45_000);

test('desktop provider form reflows without losing its draft', () => {
  nativeTest([
    'await app.setViewport(800, 900);',
    'await app.press("text:Custom providers");',
    'await app.waitFor("id:settings-provider-import-entry");',
    'await app.press("id:settings-provider-import-entry");',
    'await app.waitFor("id:settings-provider-name");',
    'const layout = id => app.layout("id:settings-provider-" + id);',
    'const wide = layout("name");',
    'expect(wide.width).toBeGreaterThan(320);',
    'expect(wide.x - layout("form").x).toBeLessThan(24);',
    'for (const id of ["protocol", "url", "key"]) {',
    '  expect(Math.abs(layout(id).x - wide.x)).toBeLessThan(1);',
    '  expect(Math.abs(layout(id).width - wide.width)).toBeLessThan(1);',
    '}',
    'await app.type("id:settings-provider-name", "Test provider");',
    'await app.setViewport(410, 900);',
    'await app.waitUntil(() => layout("name").x - layout("form").x < 24);',
    'expect(app.value("id:settings-provider-name")).toBe("Test provider");',
    'expect(app.shows("id:settings-provider-sync")).toBe(true);',
  ], 'macos');
}, 45_000);
