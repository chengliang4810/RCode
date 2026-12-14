import { fileURLToPath } from 'node:url';
import { expect, it } from 'vitest';
import { runSettingsEngineFixture } from './tests/settings-engine-fixture-runner.mjs';

it('Git reads only identity summaries and preferences, hides sensitive fields and saves preferences independently', () => {
  const root = fileURLToPath(new URL('.', import.meta.url));
  const result = runSettingsEngineFixture(root, 'settings-git-fixture.tsx', 'tests/settings-git-identity-host.js', [
    'const audit = async () => { await app.press("id:git-identity-audit"); await app.waitUntil(() => app.texts().some(text => text.startsWith("{\\"audit\\":"))); return JSON.parse(app.texts().find(text => text.startsWith("{\\"audit\\":"))); };',
    'await app.setViewport(350, 680);',
    'await app.waitFor("text:First profile"); await app.waitFor("text:Second profile");',
    'await app.waitFor("id:settings-git-preferences-save");',
    'expect(app.shows("id:settings-git-new")).toBe(false);',
    'expect(app.texts().some(text => text.includes("example.invalid"))).toBe(false);',
    'await app.waitFor("id:settings-git-identity-one");',
    'await app.waitFor("text:Default");',
    'expect(app.shows("id:settings-git-editor")).toBe(false);',
    'await app.press("id:settings-git-preferences-save"); await app.waitFor("text:Navigation 0");',
    'const result = await audit();',
    'expect(result.requests.sort()).toEqual(["GET /api/config/settings", "GET /api/git/identities", "PUT /api/config/settings"]);',
    'expect(result.settings).toEqual({ defaultGitIdentityId: "two", gitChangesViewMode: "tree", filesViewShowGitignored: true, gitmojiEnabled: false });',
  ], 30_000, ['git.identity.fixture.audit'], 'ios');
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
}, 45_000);
