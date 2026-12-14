import { runSettingsEngineFixture } from './tests/settings-engine-fixture-runner.mjs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { expect, test } from 'vitest';
import { nativeMagicDefaults } from './settings-magic-defaults';
import { magicCommands } from './prompt-commands';
import { magicPromptGroups } from './settings-magic-state';

const directory = path.dirname(fileURLToPath(import.meta.url));
test('native Appearance groups theme controls on the right and omits the retired browser-only search target', () => {
  const result = runSettingsEngineFixture(directory, 'settings-test-app.tsx', 'tests/settings-host.js', [
    'await app.setViewport(350, 750);',
    'await app.waitFor("id:fixture-appearance");',
    'await app.press("id:fixture-appearance");',
    'await app.waitFor("id:settings-theme-dark");',
    'const theme = app.layout("id:settings-preferences-group-theme");',
    'const mode = app.layout("id:settings-target-appearance.theme-mode");',
    'const system = app.layout("id:settings-theme-mode-system");',
    'const light = app.layout("id:settings-theme-mode-light");',
    'const dark = app.layout("id:settings-theme-mode-dark");',
    'expect(theme.x).toBe(16);',
    'expect(theme.width).toBe(318);',
    'expect(app.shows("id:settings-reload-themes")).toBe(false);',
    'expect(app.shows("id:settings-preferences-save")).toBe(false);',
    'expect(system.x).toBeGreaterThan(theme.x + theme.width / 2 - 40);',
    'expect(light.y).toBe(system.y);',
    'expect(dark.y).toBe(system.y);',
    'expect(dark.x + dark.width).toBeLessThan(theme.x + theme.width);',
    'expect(app.shows("id:settings-target-appearance.pwa-install-name")).toBe(false);',
    'expect(app.shows("id:settings-target-appearance.ios-native-ui")).toBe(false);',
    'await app.back();',
    'await app.waitFor("id:settings-search");',
    'await app.type("id:settings-search", "pwaAppName");',
    'expect(app.shows("id:settings-search-appearance.pwa-install-name")).toBe(false);',
  ], 45_000, [], 'ios');
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
}, 60_000);

test('native Appearance editor font size persists locally without overwriting code size or writing Host settings', () => {
  const steps = [
    'await app.waitFor("id:fixture-appearance");',
    'await app.press("id:fixture-appearance");',
    'await app.waitFor("id:settings-basics-editorFontSize");',
    'expect(app.value("id:settings-basics-editorFontSize")).toBe("13");',
    'await app.clear("id:settings-basics-editorFontSize");',
    'await app.type("id:settings-basics-editorFontSize", "24");',
    'await app.type("id:settings-basics-codeFontSize", "");',
    'await app.waitUntil(() => app.accessibility("id:settings-preferences-save").label === "Saved");',
    'expect(app.value("id:settings-basics-codeFontSize")).toBe("100");',
    'await app.back();',
    'await app.waitFor("id:fixture-appearance");',
    'await app.press("id:fixture-appearance");',
    'await app.waitFor("id:settings-basics-editorFontSize");',
    'expect(app.value("id:settings-basics-editorFontSize")).toBe("24");',
    'expect(app.value("id:settings-basics-codeFontSize")).toBe("100");',
    'await app.press("id:settings-preferences-audit");',
    'await app.waitFor(\'text:{"writes":0,"preferences":{"chatRenderMode":"sorted","messageStreamTransport":"sse","diffLayoutPreference":"inline"}}\');',
    'expect(app.texts().join("\\n")).not.toMatch(/Unexpected preferences patch|Unexpected settings request: PUT/);',
  ].join('\n');
  const result = runSettingsEngineFixture(directory, 'settings-test-app.tsx', 'tests/settings-host.js', [steps], 45_000, [], 'ios');
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
}, 60_000);
test('native Appearance code font size saves only to device storage and survives page reopening', () => {
  const steps = [
    'await app.waitFor("id:fixture-appearance");',
    'await app.press("id:fixture-appearance");',
    'await app.waitFor("text:Device code size: 100");',
    'await app.clear("id:settings-basics-codeFontSize");',
    'await app.type("id:settings-basics-codeFontSize", "150");',
    'await app.type("id:settings-basics-editorFontSize", "");',
    'await app.waitFor("text:Device code size: 150");',
    'await app.waitUntil(() => app.accessibility("id:settings-preferences-save").label === "Saved");',
    'await app.press("id:settings-preferences-audit");',
    'await app.waitFor(\'text:{"writes":0,"preferences":{"chatRenderMode":"sorted","messageStreamTransport":"sse","diffLayoutPreference":"inline"}}\');',
    'await app.back();',
    'await app.waitFor("id:fixture-appearance");',
    'await app.press("id:fixture-appearance");',
    'await app.waitFor("id:settings-basics-codeFontSize");',
    'expect(app.value("id:settings-basics-codeFontSize")).toBe("150");',
    'expect(app.texts().join("\\n")).not.toMatch(/Unexpected preferences patch|Unexpected settings request: PUT/);',
  ].join('\n');
  const result = runSettingsEngineFixture(directory, 'settings-test-app.tsx', 'tests/settings-host.js', [steps], 45_000, [], 'ios');
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
}, 60_000);
test('native Chat render cards and transport chips commit immediately, as does Diff', () => {
  const steps = [
    'await app.waitFor("id:fixture-chat");',
    'await app.press("id:fixture-chat");',
    'await app.waitFor("id:settings-preference-chatRenderMode-live");',
    'expect(app.shows("id:settings-target-chat.collapsible-thinking")).toBe(false);',
    'await app.press("id:settings-preference-showReasoningTraces-on");',
    'await app.waitUntil(() => app.shows("id:settings-preferences-save") && app.accessibility("id:settings-preferences-save").label === "Saved");',
    'expect(app.shows("id:settings-target-chat.collapsible-thinking")).toBe(true);',
    'await app.press("id:settings-preference-showReasoningTraces-off");',
    'await app.waitUntil(() => app.shows("id:settings-preferences-save") && app.accessibility("id:settings-preferences-save").label === "Saved");',
    'expect(app.shows("id:settings-target-chat.collapsible-thinking")).toBe(false);',

    'await app.press("id:settings-preference-chatRenderMode-live");',
    'await app.press("id:settings-preference-messageStreamTransport-ws");',
    'await app.waitUntil(() => app.accessibility("id:settings-preferences-save").label === "Saved");',
    'await app.press("id:settings-preferences-audit");',
    'await app.waitFor(\'text:{"writes":4,"preferences":{"chatRenderMode":"live","messageStreamTransport":"ws","diffLayoutPreference":"inline","showReasoningTraces":false}}\');',
    'await app.press("id:settings-preference-diffLayoutPreference-side-by-side");',
    'await app.waitUntil(() => app.accessibility("id:settings-preferences-save").label === "Saved");',
    'await app.press("id:settings-preferences-audit");',
    'await app.waitFor(\'text:{"writes":5,"preferences":{"chatRenderMode":"live","messageStreamTransport":"ws","diffLayoutPreference":"side-by-side","showReasoningTraces":false}}\');',
    'await app.back();',
    'await app.waitFor("id:fixture-chat");',
    'await app.press("id:fixture-chat");',
    'await app.waitFor("id:settings-preference-chatRenderMode-live");',
    'await app.press("id:settings-preferences-audit");',
    'await app.waitFor(\'text:{"writes":5,"preferences":{"chatRenderMode":"live","messageStreamTransport":"ws","diffLayoutPreference":"side-by-side","showReasoningTraces":false}}\');',
    'expect(app.texts().join("\\n")).not.toMatch(/Unexpected settings|Unexpected preferences/);',
  ].join('\n');
  const result = runSettingsEngineFixture(directory, 'settings-test-app.tsx', 'tests/settings-host.js', [steps], 45_000, [], 'ios');
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
}, 60_000);
test('native Settings navigation edits a real command and keeps the draft after a rejected save', () => {
  const steps = [
    'await app.waitFor("id:fixture-commands");',
    'await app.press("id:fixture-commands");',
    'await app.waitFor("text:review");',
    'await app.press("text:review");',
    'await app.waitFor("id:settings-template");',
    'await app.type("id:settings-template", "Native edited review");',
    'const draft = app.value("id:settings-template");',
    'await app.press("label:Save");',
    'await app.waitFor("text:HTTP 409: Settings revision conflict");',
    'expect(app.value("id:settings-template")).toBe(draft);',
    'await app.press("label:Save");',
    'await app.waitFor("text:Command updated successfully");',
    'expect(app.value("id:settings-template")).toBe(draft);',
    'await app.press("label:Done");',
    'await app.press("id:settings-command-audit");',
    'await app.waitFor("text:Read-back save attempts: 2");',
    'await app.press("text:review");',
    'await app.waitFor("id:settings-template");',
    'expect(app.value("id:settings-template")).toBe(draft);',
    'expect(app.texts().join("\\n")).not.toMatch(/Unexpected settings|Retry changed|did not send/);',
  ].join('\n');
  const result = runSettingsEngineFixture(directory, 'settings-test-app.tsx', 'tests/settings-host.js', [steps], 45_000, [], 'ios');
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
}, 60_000);

test('native Magic Prompts saves, reloads, resets one block and resets all using the authoritative Host state', () => {
  const steps = [
    'await app.waitFor("id:fixture-magic");',
    'await app.press("id:fixture-magic");',
    'await app.waitFor("id:magic-group-git.commit.generate");',
    'await app.press("id:magic-group-git.commit.generate");',
    'await app.waitFor("id:magic-draft-visible");',
    'expect(app.value("id:magic-draft-visible")).toBe("Fixture visible override");',
    'await app.type("id:magic-draft-visible", "Native edited magic");',
    'const draft = app.value("id:magic-draft-visible");',
    'await app.type("id:magic-draft-instructions", "");',
    'await app.waitFor("text:Failed to save prompt");',
    'expect(app.value("id:magic-draft-visible")).toBe(draft);',
    'await app.type("id:magic-draft-visible", "");',
    'await app.type("id:magic-draft-instructions", "");',
    'await app.waitFor("text:Prompt saved");',
    'await app.back();',
    'await app.waitFor("id:magic-group-git.commit.generate");',
    'await app.press("id:magic-group-git.commit.generate");',
    'await app.waitFor("id:magic-draft-visible");',
    'expect(app.value("id:magic-draft-visible")).toBe(draft);',
    'expect(app.value("id:magic-draft-instructions")).toBe("Magic writes: 2");',
    'await app.press("id:magic-reset-visible");',
    'await app.waitFor("text:Prompt reset to default");',
    'expect(app.value("id:magic-draft-visible")).toBe("You are generating a Conventional Commits subject line from the diffs of the selected files.");',
    'expect(app.value("id:magic-draft-instructions")).toBe("Magic resets: 1");',
    'await app.press("id:magic-reset-all");',
    'await app.waitFor("text:All prompt overrides reset");',
    'await app.back();',
    'await app.waitFor("id:magic-group-git.commit.generate");',
    'await app.press("id:magic-group-git.commit.generate");',
    'await app.waitFor("id:magic-draft-visible");',
    'expect(app.value("id:magic-draft-visible")).toBe("You are generating a Conventional Commits subject line from the diffs of the selected files.");',
    'expect(app.value("id:magic-draft-instructions")).toMatch(/Return exactly one JSON object/);',
    'expect(app.texts().join("\\n")).not.toMatch(/Unexpected settings|did not send/);',
  ].join('\n');
  const result = runSettingsEngineFixture(directory, 'settings-test-app.tsx', 'tests/settings-host.js', [steps], 45_000, [], 'ios');
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
}, 60_000);

test.each(['ios', 'macos'] as const)('system commands isolate strategies, preserve failed edits and reset each command (%s)', platform => {
  const steps = [
    'await app.press("id:fixture-commands");',
    'await app.waitFor("text:System Commands");',
    'await app.press("text:/plan");',
    'await app.waitFor("id:system-command-text");',
    'expect(app.value("id:system-command-text")).toBe("Default plan");',
    'expect(app.shows("id:settings-entity-delete")).toBe(false);',
    'expect(app.enabled("id:system-command-reset")).toBe(false);',
    'await app.type("id:system-command-text", "Custom plan");',
    'const edited = app.value("id:system-command-text");',
    'await app.press("label:Save");',
    'await app.waitFor("text:HTTP 409: System command conflict");',
    'expect(app.value("id:system-command-text")).toBe(edited);',
    'await app.press("label:Save");',
    'await app.waitUntil(() => app.enabled("id:system-command-reset"));',
    'await app.back();',
    'await app.press("text:/goal");',
    'await app.waitFor("id:system-command-text");',
    'expect(app.value("id:system-command-text")).toBe("Default goal");',
    'await app.type("id:system-command-text", "Custom goal");',
    'await app.press("label:Save");',
    'await app.waitUntil(() => app.enabled("id:system-command-reset"));',
    'await app.press("id:system-command-reset");',
    'await app.waitUntil(() => app.value("id:system-command-text") === "Default goal");',
    'await app.back();',
    'await app.press("text:/plan");',
    'await app.waitFor("id:system-command-text");',
    'expect(app.value("id:system-command-text")).toBe(edited);',
    'await app.press("id:system-command-reset");',
    'await app.waitUntil(() => app.value("id:system-command-text") === "Default plan");',
  ];
  const result = runSettingsEngineFixture(directory, 'settings-test-app.tsx', 'tests/settings-host.js', steps, 60_000, [], platform);
  expect(result.status, result.stdout + result.stderr).toBe(0);
}, 70_000);

test('built-in commands open their own prompt editors without global reset', () => {
  const steps = ['await app.press("id:fixture-commands");'];
  for (const { name, prompt } of magicCommands) {
    steps.push(
      `await app.press("text:/${name}");`,
      'await app.waitFor("id:magic-draft-visible");',
      'expect(app.shows("id:magic-reset-all")).toBe(false);',
      `expect(app.value("id:magic-draft-visible")).toBe(${JSON.stringify(nativeMagicDefaults[prompt + '.visible'])});`,
      `expect(app.value("id:magic-draft-instructions")).toBe(${JSON.stringify(nativeMagicDefaults[prompt + '.instructions'])});`,
      'await app.back();',
    );
  }
  steps.push(
    'await app.press("text:/debug");',
    'await app.waitFor("id:magic-draft-visible");',
    'await app.type("id:magic-draft-visible", "Native edited magic debug");',
    'const edited = app.value("id:magic-draft-visible");',
    'await app.type("id:magic-draft-instructions", "");',
    'await app.waitFor("text:Failed to save prompt");',
    'await app.type("id:magic-draft-visible", "");',
    'await app.type("id:magic-draft-instructions", "");',
    'await app.waitFor("text:Prompt saved");',
    'await app.back();',
    'await app.press("text:/debug");',
    'await app.waitFor("id:magic-draft-visible");',
    'expect(app.value("id:magic-draft-visible")).toBe(edited);',
    'await app.press("id:magic-reset-visible");',
    'await app.waitFor("text:Prompt reset to default");',
    `expect(app.value("id:magic-draft-visible")).toBe(${JSON.stringify(nativeMagicDefaults['session.debug.visible'])});`,
  );
  const result = runSettingsEngineFixture(directory, 'settings-test-app.tsx', 'tests/settings-host.js', steps, 90_000, [], 'ios');
  expect(result.status, result.stdout + result.stderr).toBe(0);
}, 100_000);

test('every Web Magic Prompts group opens both native editors with the exact effective default', () => {
  const steps = ['await app.waitFor("id:fixture-magic");', 'await app.press("id:fixture-magic");'];
  for (const entry of magicPromptGroups.flatMap(group => [...group.entries])) {
    steps.push(
      `await app.waitFor(${JSON.stringify('id:magic-group-' + entry.id)});`,
      `await app.press(${JSON.stringify('id:magic-group-' + entry.id)});`,
      'await app.waitFor("id:magic-draft-visible");',
      `expect(app.value("id:magic-draft-visible")).toBe(${JSON.stringify(entry.id === 'git.commit.generate' ? 'Fixture visible override' : nativeMagicDefaults[entry.id + '.visible'])});`,
      `expect(app.value("id:magic-draft-instructions")).toBe(${JSON.stringify(entry.id === 'git.commit.generate' ? 'Fixture instructions' : nativeMagicDefaults[entry.id + '.instructions'])});`,
      'await app.back();',
    );
  }
  const result = runSettingsEngineFixture(directory, 'settings-test-app.tsx', 'tests/settings-host.js', steps, 90_000, [], 'ios');
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
}, 100_000);
