import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, it } from 'vitest';
import { stageIsolatedNshRoot } from './tests/isolated-nsh-fixture.mjs';

it.each(['macos', 'android'])('creates a Bots group with an explicit organizer and mention policy on %s', platform => {
  const directory = path.dirname(fileURLToPath(import.meta.url));
  const steps = [
    'await app.waitFor("id:features-memory-ready");',
    'await app.press("id:features-memory-open-group"); await app.waitFor("id:features-bot-name");',
    'expect(app.shows("id:features-model-picker")).toBe(false);',
    'await app.type("id:features-bot-name", "Review group");',
    'await app.press("id:bot-member-review-on"); await app.press("id:bot-member-bot-on");',
    'await app.press("id:bot-mention-only-on");',
    'expect(app.texts()).toContain("Reviewer · Organizer");',
    'await app.press("id:features-bot-save"); await app.waitFor("id:features-memory-ready");',
    'await app.press("id:features-memory-audit"); await app.waitUntil(() => app.texts().some(value => value.startsWith("{\\"auditSequence\\":")));',
    'const audit = JSON.parse(app.texts().find(value => value.startsWith("{\\"auditSequence\\":")));',
    'expect(audit.bots.length).toBe(3); expect(audit.bots[2].memberIDs).toEqual(["review", "bot"]); expect(audit.bots[2].mentionOnly).toBe(true);',
  ].join('\n');
  const fixtureDirectory = path.join(directory, 'tests/features-write');
  const parent = process.env.GCODE_TMP_DIR || path.join(tmpdir(), 'gcode');
  mkdirSync(parent, { recursive: true });
  const temporary = mkdtempSync(path.join(parent, 'features-write-engine-'));
  try {
    const appDir = stageIsolatedNshRoot(directory, temporary);
    const entry = path.join(appDir, 'App.tsx');
    writeFileSync(entry, readFileSync(path.join(directory, 'features-write-ui-app.tsx'), 'utf8'));
    const config = JSON.parse(readFileSync(path.join(fixtureDirectory, 'nsh.json'), 'utf8'));
    config.theme = path.join(appDir, 'theme.json');
    writeFileSync(path.join(appDir, 'nsh.json'), JSON.stringify(config));
    const engineTest = path.join(appDir, 'features-engine.test.tsx');
    writeFileSync(engineTest, [
      'import { expect, open, test } from "nsh/test";',
      'test("group membership", async () => {',
      `const app = await open(${JSON.stringify(entry)}, { platform: ${JSON.stringify(platform)}, storage: {}, network: {} });`,
      'try {', steps, '} finally { app.dispose(); }', '});',
    ].join('\n'));
    const result = spawnSync(process.env.NSH_BIN || 'nsh', ['test', engineTest, '--web-host', path.join(directory, 'features-memory-host.js')], { cwd: appDir, encoding: 'utf8', timeout: 90_000 });
    expect(result.error, result.stdout + result.stderr).toBeUndefined();
    expect(result.status, result.stdout + result.stderr).toBe(0);
  } finally { rmSync(temporary, { recursive: true, force: true }); }
}, 100_000);
