import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { expect, test } from 'vitest';
test('project uploads use the open folder, refresh on a receipt and cancel with the old lease', () => {
  const result = spawnSync(process.env.NSH_BIN || 'nsh', ['test', 'resources-test-app.tsx', '--web-host', 'tests/resources-host.js'], {
    cwd: path.dirname(fileURLToPath(import.meta.url)), encoding: 'utf8', timeout: 45_000,
    input: [
      'await app.waitFor("text:sub");',
      'const upload = "id:resource-upload";',
      'await app.waitFor(upload);',
      'await app.type("id:resource-search", "source");',
      'await app.waitUntil(() => !app.shows(upload));',
      'await app.clear("id:resource-search");',
      'await app.press("text:sub"); await app.waitFor("text:note.md");',
      'await app.press(upload); await app.waitUntil(() => app.enabled(upload));',
      'expect(app.shows("id:resource-browser-toast")).toBe(false);',
      'await app.press(upload); await app.waitFor("text:Upload failed. Try again.");',
      'await app.press(upload); await app.waitUntil(() => app.enabled(upload));',
      'await app.waitFor("text:Upload result unknown. Check this folder before trying again.");',
      'expect(app.shows("text:File uploaded")).toBe(false);',
      'await app.press(upload); await app.waitFor("text:File uploaded");',
      'await app.waitFor("text:mobile + #.bin");',
      'await app.press(upload); await app.waitFor("text:A file with this name already exists in this folder. The original file was kept.");',
      'await app.waitFor("id:resource-browser-toast", { state: "gone", timeout: 12000 });',
      'await app.waitUntil(() => app.enabled(upload));',
      'await app.press(upload); await app.waitUntil(() => !app.enabled(upload));',
      'await app.press("id:expire-contact"); await app.waitFor("text:switched.txt");',
      'expect(app.shows("text:File uploaded")).toBe(false);',
      'expect(app.shows("text:mobile + #.bin")).toBe(false);',
    ].join('\n'),
  });
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
}, 60_000);
test('native resources navigate directories and render source and Markdown', () => {
  const result = spawnSync(process.env.NSH_BIN || 'nsh', ['test', 'resources-test-app.tsx', '--web-host', 'tests/resources-host.js'], {
    cwd: path.dirname(fileURLToPath(import.meta.url)), encoding: 'utf8', timeout: 60_000,
    input: [
      'await app.waitFor("text:sub");',
      'expect(app.shows("text:Project files")).toBe(true);',
      'expect(app.texts()).not.toContain("/fixture/sub");',
      'expect(app.shows("text:1.5 KB")).toBe(true);',
      'await app.press("text:sub");',
      'await app.waitFor("text:note.md");',
      'await app.press("text:note.md");',
      'await app.waitFor("text:Neutral resource fixture");',
      'await app.press("id:resource-preview-refresh");',
      'await app.waitFor("text:Error: Neutral fixture offline; retry available");',
      'expect(app.shows("text:Neutral resource fixture")).toBe(true);',
      'await app.press("id:resource-preview-refresh");',
      'await app.waitFor("text:Neutral resource fixture");',
      'expect(app.texts()).not.toContain("Refresh files");',
      'await app.press("id:session-resource-back");',
      'await app.waitFor("id:resource-parent");',
      'await app.press("id:resource-parent");',
      'await app.waitFor("text:source.ts");',
      'await app.press("text:source.ts");',
       'await app.waitFor("id:resource-source-editor");',
       'await app.waitFor("text:const neutralFixture = 1;");',
       'await app.press("id:session-resource-back");',
       'await app.type("id:resource-search", "source");',
       'await app.waitFor("text:source.ts");',
       'expect(app.shows("text:sub")).toBe(false);',
       'await app.press("text:source.ts");',
       'await app.waitFor("text:const neutralFixture = 1;");',
      'expect(app.texts().join("\\n")).not.toMatch(/Invalid native response|Unexpected resource/);',
       'await app.press("id:open-line-target");',
       'await app.waitFor("id:resource-source-editor");',
       'await app.waitFor("text:641");',
       'expect(app.texts().join("\\n")).toContain("target line");',
     ].join('\n'),
  });
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
}, 75_000);
test('contact attachment preview keeps content on refresh failure and exposes a close action after lease expiry', () => {
  const result = spawnSync(process.env.NSH_BIN || 'nsh', ['test', 'resources-test-app.tsx', '--web-host', 'tests/resources-host.js'], {
    cwd: path.dirname(fileURLToPath(import.meta.url)), encoding: 'utf8', timeout: 60_000,
    input: [
      'await app.press("id:open-contact");',
      'await app.waitFor("text:Contact resource fixture");',
      'await app.press("id:resource-preview-refresh");',
      'await app.waitFor("text:Error: Neutral fixture offline; retry available");',
      'expect(app.shows("text:Contact resource fixture")).toBe(true);',
      'await app.press("id:resource-preview-refresh");',
      'await app.waitFor("text:Contact resource fixture");',
      'await app.press("id:expire-contact");',
      'await app.waitFor("text:This preview has expired. Go back and open the attachment again.");',
      'expect(app.shows("text:Contact resource fixture")).toBe(false);',
      'await app.press("label:Close");',
      'expect(app.shows("text:This preview has expired. Go back and open the attachment again.")).toBe(false);',
      'expect(app.texts().join("\\n")).not.toMatch(/Unexpected contact|Invalid native response/);',
    ].join('\n'),
  });
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
}, 75_000);
