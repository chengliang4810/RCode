import { runSettingsEngineFixture } from './tests/settings-engine-fixture-runner.mjs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { expect, test } from 'vitest';
import { nativeMagicDefaults } from './settings-magic-defaults';
import { magicCommands } from './prompt-commands';

const directory = path.dirname(fileURLToPath(import.meta.url));
test('General combines appearance and chat preferences', () => {
  const steps = [
    'await app.waitFor("id:fixture-general");',
    'await app.press("id:fixture-general");',
    'await app.waitFor("id:settings-general-theme-mode-dark");',
    'await app.waitFor("id:settings-general-subagent-prompt");',
    'await app.waitFor("id:settings-general-reasoning-traces");',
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
    'await app.waitFor("id:settings-feedback", { state: "gone" });',
    'await app.type("id:settings-fixture-focus", "");',
    'await app.waitFor("text:HTTP 409: Settings revision conflict");',
    'expect(app.value("id:settings-template")).toBe(draft);',
    'await app.waitFor("id:settings-feedback", { state: "gone" });',
    'await app.press("label:Retry");',
    'await app.waitFor("text:Command updated successfully");',
    'expect(app.value("id:settings-template")).toBe(draft);',
    'await app.waitFor("id:settings-feedback", { state: "gone" });',
    'await app.back();',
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
    'await app.waitFor("id:settings-feedback", { state: "gone" });',
    'await app.type("id:settings-fixture-focus", "");',
    'await app.waitFor("text:HTTP 409: System command conflict");',
    'expect(app.value("id:system-command-text")).toBe(edited);',
    'await app.waitFor("id:settings-feedback", { state: "gone" });',
    'await app.press("label:Retry");',
    'await app.waitUntil(() => app.enabled("id:system-command-reset"));',
    'await app.back();',
    'await app.press("text:/goal");',
    'await app.waitFor("id:system-command-text");',
    'expect(app.value("id:system-command-text")).toBe("Default goal");',
    'await app.type("id:system-command-text", "Custom goal");',
    'await app.waitFor("id:settings-feedback", { state: "gone" });',
    'await app.type("id:settings-fixture-focus", "");',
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
