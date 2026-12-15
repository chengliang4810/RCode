import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { expect, test } from 'vitest';
import { runSettingsEngineFixture } from './tests/settings-engine-fixture-runner.mjs';

const directory = path.dirname(fileURLToPath(import.meta.url));
function run(steps: string[], platform: 'macos' | 'android' = 'macos') {
    const result = runSettingsEngineFixture(directory, 'settings-collections-fixture.tsx', 'tests/settings-collections-host.js', steps, 60_000, ['collections.fixture.audit'], platform);
    expect(result.error, result.stdout + result.stderr).toBeUndefined();
    expect(result.status, result.stdout + result.stderr).toBe(0);
}
// Prepared only: this file launches NSH. Do not include it in pure Vitest commands.
test('built-in subagent only allows changing project instruction loading', () => run([
  'await app.waitFor("text:Search code and gather context");',
  'await app.press("text:scout");',
  'await app.waitFor("id:settings-description");',
  'expect(app.value("id:settings-description")).toBe("Search code and gather context");',
  'expect(app.enabled("id:settings-description")).toBe(false);',
  'expect(app.shows("id:settings-entity-delete")).toBe(false);',
  'expect(app.enabled("label:Save")).toBe(false);',
  'await app.press("id:settings-load-project-agents-on");',
  'await app.waitUntil(() => app.enabled("label:Save")); await app.press("label:Save");',
  'await app.waitFor("label:Done");',
]), 75_000);

test('production subagent editor displays model and variant and stored prompt; patches one field', () => run([
  'await app.waitFor("text:review");', 'await app.press("text:review");',
  'await app.waitFor("id:features-model-picker >> text:Example model");',
  'await app.waitFor("id:features-model-picker >> text:Deep");',
  'expect(app.shows("id:features-model-picker >> text:Example model")).toBe(true);',
  'expect(app.shows("id:features-model-picker >> text:Deep")).toBe(true);',
  'await app.waitFor("id:settings-prompt");',
  'expect(app.value("id:settings-prompt")).toBe("Stored fixture prompt");',
  'await app.waitUntil(() => app.enabled("id:settings-description"));', 'await app.type("id:settings-description", "Edited fixture");', 'await app.waitUntil(() => app.enabled("label:Save"));', 'await app.press("label:Save");',
  'await app.waitFor("label:Done");', 'await app.press("id:collections-fixture-audit");',
  'await app.waitUntil(() => app.texts().some(text => text.includes("\\"agentWrites\\":1")));',
]), 75_000);



test('copying a role without a step limit preserves the stored prompt', () => run([
  'await app.waitFor("text:review"); await app.press("label:review >> nth=1");',
  'await app.waitFor("text:Duplicate"); await app.press("text:Duplicate");',
  'await app.waitFor("id:settings-prompt");',
  'expect(app.value("id:settings-prompt")).toBe("Stored fixture prompt");',
  'expect(app.value("id:settings-steps")).toBe("");',
  'await app.waitUntil(() => app.enabled("label:Save")); await app.press("label:Save");',
  'await app.waitFor("label:Done"); await app.press("id:collections-fixture-audit");',
  'await app.waitUntil(() => app.texts().some(text => text.includes("\\"agentWrites\\":1")));',
]), 75_000);

test('clearing the project subagent step limit submits null', () => run([
  'await app.waitFor("text:build"); await app.press("text:build");',
  'await app.waitFor("id:settings-steps");',
  'expect(app.value("id:settings-steps")).toBe("3");',
  'expect(app.shows("text:Mode")).toBe(false);',
  'expect(app.shows("text:Permissions")).toBe(false);',
  'await app.clear("id:settings-steps");',
  'await app.waitUntil(() => app.enabled("label:Save")); await app.press("label:Save");',
  'await app.waitFor("label:Done"); await app.press("id:collections-fixture-audit");',
  'await app.waitUntil(() => app.texts().some(text => text.includes("\\"agentWrites\\":1")));',
]), 75_000);

test('production MCP JSON parse/cancel never writes or connects; reviewed import retains the description', () => {
  const source = JSON.stringify({ mcp: { imported: { type: 'remote', url: 'https://mcp.example.test', description: 'Team docs' } } });
  run([
    'await app.press("id:collections-fixture-mcp");', 'await app.waitFor("id:mcp-import-open");', 'await app.waitUntil(() => app.enabled("id:mcp-import-open"));', 'await app.press("id:mcp-import-open");',
    'await app.waitFor("id:mcp-import-sheet");', 'await app.waitFor("id:mcp-import-source");',
    'await app.type("id:mcp-import-source", "{invalid");', 'await app.press("id:mcp-import-apply");',
    'await app.waitUntil(() => app.texts().some(text => text.includes("Cannot import this MCP configuration")));', 'await app.press("id:mcp-import-cancel");',
    'await app.waitUntil(() => !app.shows("id:mcp-import-source"));',
    'await app.press("id:collections-fixture-audit");', 'await app.waitUntil(() => app.texts().some(text => text.includes("\\"mcpWrites\\":0")));',
    'await app.waitUntil(() => app.enabled("id:mcp-import-open"));', 'await app.press("id:mcp-import-open");', 'await app.waitFor("id:mcp-import-source");', `await app.type("id:mcp-import-source", ${JSON.stringify(source)});`,
    'await app.press("id:mcp-import-apply");', 'await app.waitFor("id:settings-url");',
    'expect(app.shows("id:mcp-oauth-scope")).toBe(false);',
    'expect(app.value("id:settings-description")).toBe("Team docs");',
    'await app.waitUntil(() => !app.shows("id:mcp-import-source"));',
    'await app.press("id:collections-fixture-audit");', 'await app.waitUntil(() => app.texts().some(text => text.includes("\\"mcpWrites\\":0")));',
    'await app.waitUntil(() => app.enabled("label:Save"));', 'await app.press("label:Save");', 'await app.waitFor("label:Done");',
    'await app.waitFor("role:alert >> text:MCP server created, but GCode reload failed.");',
    'expect(app.shows("label:Save")).toBe(false);',
    'await app.press("id:collections-fixture-audit");', 'await app.waitUntil(() => app.texts().some(text => text.includes("\\"mcpWrites\\":1")));',
  ]);
}, 75_000);

test('production Commands and Skills keep list navigation and distinct save scopes', () => run([
  'await app.press("id:collections-fixture-commands");', 'await app.waitFor("text:collect-evidence");',
  'await app.press("text:collect-evidence");', 'await app.waitFor("id:settings-template");',
  'expect(app.value("id:settings-template")).toBe("Original command template");',
  'expect(app.shows("text:Override Agent")).toBe(false);',
  'expect(app.shows("text:Override Model")).toBe(true);',
  'await app.type("id:settings-template", "Revised command");', 'await app.waitUntil(() => app.enabled("label:Save"));',
  'await app.press("label:Save");', 'await app.waitFor("label:Done");', 'await app.press("label:Done");',
  'await app.waitFor("text:collect-evidence");', 'await app.press("text:collect-evidence");', 'await app.waitFor("id:settings-template");',
  'expect(app.value("id:settings-template")).toContain("Revised command");',
  'await app.press("id:collections-fixture-skills");', 'await app.waitFor("text:fixture-skill");',
  'await app.press("role:button[Switch project]");',
  'await app.waitFor("id:settings-sheet-loading");',
  'await app.waitFor("text:Fixture workspace");', 'await app.press("text:Fixture workspace");',
  'await app.waitFor("text:Fixture workspace", { state: "gone" });',
  'await app.press("text:fixture-skill");', 'await app.waitFor("id:settings-instructions");',
  'expect(app.value("id:settings-instructions")).toBe("Original instructions");',
  'await app.press("text:reference.md");', 'await app.waitFor("id:settings-skill-file-editor");',
  'await app.waitFor("id:settings-sheet-loading");', 'expect(app.enabled("id:settings-skill-file-save")).toBe(false);',
  'await app.waitFor("id:settings-skill-file-retry");', 'await app.press("id:settings-skill-file-retry");',
  'await app.waitFor("id:settings-skill-file-content");',
  'expect(app.value("id:settings-skill-file-content")).toBe("Original reference");',
  'await app.type("id:settings-skill-file-content", "Revised reference");',
  'await app.press("id:settings-skill-file-save");', 'await app.waitUntil(() => !app.shows("id:settings-skill-file-editor"));',
  'expect(app.value("id:settings-instructions")).toBe("Original instructions");',
  'await app.press("text:reference.md");', 'await app.waitFor("id:settings-skill-file-editor");',
  'await app.waitFor("id:settings-skill-file-content");',
  'expect(app.value("id:settings-skill-file-content")).toContain("Revised reference");',
], 'android'), 75_000);
