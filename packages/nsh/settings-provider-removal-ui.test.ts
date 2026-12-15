import { runSettingsEngineFixture } from './tests/settings-engine-fixture-runner.mjs';
import { settingsDict } from './shared/lib/i18n/messages/en.settings';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { expect, test } from 'vitest';

const directory = path.dirname(fileURLToPath(import.meta.url));
function nativeTest(steps: string[]) {
    const result = runSettingsEngineFixture(directory, 'settings-provider-removal-test-app.tsx', 'tests/settings-provider-removal-host.js', steps, 35_000);
    expect(result.error, result.stdout + result.stderr).toBeUndefined();
    expect(result.status, result.stdout + result.stderr).toBe(0);
}
const open = (scope: string, id: string) => [
  `await app.waitFor("id:provider-fixture-${scope}");`, `await app.press("id:provider-fixture-${scope}");`,
  `await app.waitFor("text:Fixture ${id}");`, `await app.press("text:Fixture ${id}");`,
  'await app.waitFor("text:Fixture model");',
];
const openMenu = [
  'await app.press("id:settings-provider-more");',
  'await app.waitFor("id:settings-provider-more-item-delete");',
  'expect(app.shows("id:settings-provider-more-item-export")).toBe(true);',
];
const remove = [...openMenu, 'await app.press("id:settings-provider-more-item-delete");'];
const confirm = 'app.onDialog(dialog => dialog.buttons.includes("Delete") ? "Delete" : null);';

test.each(['global', 'scoped'])('provider deletion confirms shared impact, cancel writes nothing and authority refreshes the parent (%s)', scope => {
  nativeTest([
    ...open(scope, 'target'),
    'await app.waitUntil(() => app.enabled("id:settings-provider-more"));',
    'app.onDialog(() => "Cancel");', ...remove,
    'expect(app.dialogs().at(-1).message).toContain("also affects other projects");',
    'expect(app.texts().includes("Fixture model")).toBe(true);',
    confirm, ...remove,
    'await app.waitFor("text:Verified removal: target");',
    'expect(app.texts().includes("Fixture target")).toBe(false);',
  ]);
}, 75_000);

test.each(['partial-config', 'lost-response'])('provider %s failure stays in detail and safely resumes without repeated ACKs', id => {
  nativeTest([
    ...open('scoped', id), 'await app.waitUntil(() => app.enabled("id:settings-provider-more"));', confirm, ...remove,
    'await app.waitFor("text:Could not finish deleting this provider. Some changes may already be applied; retry to finish.");',
    'expect(app.texts().includes("Fixture model")).toBe(true);',
    'await app.waitFor("id:settings-feedback", {state:"gone", timeout:10000});',
    ...remove, `await app.waitFor("text:Verified removal: ${id}");`,
    'expect(app.dialogs().length).toBe(1);',
  ]);
}, 75_000);

test('failed authoritative provider refresh keeps detail and retries reads, not deletion', () => {
  nativeTest([
    ...open('scoped', 'refresh'), 'await app.waitUntil(() => app.enabled("id:settings-provider-more"));', confirm, ...remove,
    'await app.waitFor("id:settings-provider-delete-metadata-retry");',
    'expect(app.texts().includes("Fixture model")).toBe(true);',
    'await app.press("id:settings-provider-delete-metadata-retry");', 'await app.waitUntil(() => app.enabled("id:settings-provider-more"));',
    ...remove, 'await app.waitFor("text:Verified removal: refresh");',
  ]);
}, 75_000);

test.each(['environment', 'runtime'])('provider %s source is read-only for destructive removal', id => {
  const hint = settingsDict[id === 'environment' ? 'settings.providers.delete.environmentHint' : 'settings.providers.delete.runtimeHint'];
  nativeTest([
    ...open('global', id), `await app.waitFor(${JSON.stringify('text:' + hint)});`,
    ...openMenu, 'expect(app.enabled("id:settings-provider-more-item-delete")).toBe(false);', 'expect(app.dialogs().length).toBe(0);',
    'expect(app.texts().includes("Fixture model")).toBe(true);',
  ]);
}, 75_000);

test('whole row drag moves a provider without opening it', () => {
  nativeTest([
    'await app.press("id:provider-fixture-global");',
    'await app.waitFor("id:settings-provider-item-target");',
    'const a = app.layout("id:settings-provider-item-target");',
    'const b = app.layout("id:settings-provider-item-environment");',
    'const dy = b.y + b.height * (b.y > a.y ? .8 : .2) - a.y - a.height / 2;',
    'await app.drag("id:settings-provider-item-target", { x: 0, y: dy }, { hold: 350 });',
    'await app.wait(350);',
    'expect(app.shows("id:settings-provider-name")).toBe(false);',
    'expect(Math.abs(app.layout("id:settings-provider-item-target").y - a.y)).toBeGreaterThan(20);',
  ]);
}, 75_000);

test('desktop provider selection opens editable fields and the picker switch directly', () => {
  nativeTest([
    ...open('global', 'target'),
    'await app.waitFor("id:settings-provider-name");',
    'expect(app.value("id:settings-provider-name")).toBe("Fixture target");',
    'await app.waitFor("id:settings-provider-enabled");',
    'expect(app.shows("id:settings-provider-delete")).toBe(false);',
    'expect(app.shows("id:settings-provider-url-details")).toBe(false);',
    'expect(app.texts().includes("OpenAI Chat Completions (/v1/chat/completions)")).toBe(true);',
    'await app.press("id:settings-provider-protocol");',
    'await app.waitFor("text:Anthropic Messages (/v1/messages)");',
    'expect(app.texts().includes("OpenAI Responses (/v1/responses)")).toBe(true);',
    'await app.keyboard.press("escape");',
    'const fields = ["settings-provider-url", "settings-provider-protocol", "settings-provider-key"];',
    'const fieldPositions = () => fields.map(id => { const {x,y,width,height} = app.layout("id:" + id); return [x,y,width,height]; });',
    'const beforeHelp = fieldPositions();',
    'await app.press("id:settings-provider-url-info");',
    'await app.waitFor("id:settings-provider-url-details");',
    'expect(JSON.stringify(fieldPositions())).toBe(JSON.stringify(beforeHelp));',
    'await app.keyboard.press("escape");',
    'await app.waitFor("id:settings-provider-url-details", { state: "gone" });',
    'expect(JSON.stringify(fieldPositions())).toBe(JSON.stringify(beforeHelp));',
    'expect(app.shows("id:settings-provider-url-details")).toBe(false);',
    'await app.waitFor("id:settings-provider-drag-model");',
    'expect(app.value("id:settings-provider-url")).toBe("https://example.com");',
    'await app.press("id:settings-provider-sync");',
    'await app.waitFor("id:provider-discovery-retry");',
    `expect(app.texts().includes(${JSON.stringify(settingsDict['settings.providers.custom.discoveryAuthFailed'])})).toBe(true);`,
    'const message = app.layout("id:provider-discovery-message");',
    'const retry = app.layout("id:provider-discovery-retry");',
    'expect(Math.abs(message.x + message.width / 2 - retry.x - retry.width / 2)).toBeLessThan(2);',
    'await app.press("id:provider-discovery-retry");',
    'await app.waitFor("id:provider-discovery-select-new-model");',
    'expect(app.value("id:provider-discovery-context-new-model")).toBe("32768");',
    'await app.press("id:provider-discovery-select-new-model");',
    'await app.press("id:provider-discovery-cancel");',
    'await app.waitFor("id:settings-provider-name");',
  ]);
}, 75_000);

test('provider header stays on one line and export offers file or clipboard after a warning', () => {
  nativeTest([
    ...open('global', 'target'),
    'await app.waitFor("id:settings-provider-name");',
    'await app.setViewport(340, 900);',
    'const name = app.layout("id:settings-provider-name");',
    'const menu = app.layout("id:settings-provider-more");',
    'expect(name.width).toBeGreaterThan(60);',
    'expect(menu.x + menu.width).toBeLessThan(341);',
    'expect(Math.abs(name.y + name.height / 2 - menu.y - menu.height / 2)).toBeLessThan(3);',
    'app.onDialog(() => "Cancel");',
    ...openMenu,
    'await app.press("id:settings-provider-more-item-export");',
    'expect(app.dialogs().at(-1).message).toContain("plain text");',
    'expect(app.dialogs().at(-1).buttons).toContain("Export file");',
    'expect(app.dialogs().at(-1).buttons).toContain("Copy JSON");',
  ]);
}, 75_000);

test('icon gallery shows actual artwork and fits a narrow settings window', () => {
  nativeTest([
    ...open('global', 'target'),
    'await app.setViewport(340, 800);',
    'await app.press("id:settings-provider-icon");',
    'await app.waitFor("id:provider-icon-choice-deepseek");',
    'const tile = app.layout("id:provider-icon-choice-deepseek");',
    'expect(tile.x + tile.width).toBeLessThan(341);',
    'expect(tile.height).toBeGreaterThan(44);',
    'expect(app.shows("id:provider-logo-deepseek")).toBe(true);',
    'await app.press("id:provider-icon-close");',
    'await app.waitFor("id:settings-provider-name");',
  ]);
}, 75_000);
