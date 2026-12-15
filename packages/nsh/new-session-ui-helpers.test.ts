import { afterEach, describe, expect, it, vi } from 'vitest';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import * as native from './new-session-ui-helpers';
import * as web from './shared/lib/draftStarters';
import { createProjectIdFromPath } from './shared/lib/projectId';

const label = (key: string) => key;
const command = (name: string): native.DraftStarterRef => ({ type: 'command', name });
afterEach(() => vi.useRealTimers());

describe('Web starter contract', () => {
  it('uses the same shared Web catalog/defaults/functions, not a parallel native data source', () => {
    expect(native.BUILTIN_STARTERS).toBe(web.BUILTIN_STARTERS);
    expect(native.DEFAULT_GLOBAL_STARTERS).toBe(web.DEFAULT_GLOBAL_STARTERS);
    expect(native.getBuiltInStarter).toBe(web.getBuiltInStarter);
    expect(native.sanitizeStarterRefs).toBe(web.sanitizeStarterRefs);
    expect(native.normalizeStarterLabel).toBe(web.normalizeStarterLabel);
    expect(native.starterKey).toBe(web.starterKey);
    expect(native.globalStarterRefs({})).toEqual(web.DEFAULT_GLOBAL_STARTERS);
    expect(native.globalStarterRefs({ draftStarters: [] })).toEqual([]);
    expect(native.globalStarterRefs({ draftStarters: [{ type: 'command', name: 'weigh' }] })).toEqual([command('weigh')]);
  });
  it.each([null, [], [{ type: 'skill', name: '  plan  ' }, { type: 'skill', name: 'plan' }, { type: 'command', name: 'plan' }], [{ type: 'bad', name: 'x' }, null, 2, { type: 'skill', name: 3 }, { type: 'command', name: '' }]])('sanitizes saved refs like Web: %j', value => {
    expect(native.sanitizeStarterRefs(value)).toEqual(web.sanitizeStarterRefs(value));
  });
  it.each(['/review-code', 'a_b-c', '   ', '中文工具'])('formats custom labels like Web: %s', value => {
    expect(native.normalizeStarterLabel(value)).toBe(web.normalizeStarterLabel(value));
  });
  it('resolves real catalog members only, preserving order and independent scope identities', () => {
    const refs = [command('review'), command('missing'), { type: 'skill', name: 'plan' } as const, command('custom')];
    const global = native.resolveStarters(refs, 'global', [{ name: 'custom' }], [{ name: 'plan' }], label);
    expect(global.map(row => [row.id, row.icon, row.submitText])).toEqual([
      ['global:command:review', 'search-eye', '/workspace-review'], ['global:skill:plan', 'book-open', '@plan'], ['global:command:custom', 'terminal-box', '/custom'],
    ]);
    expect(native.resolveStarters([command('review')], 'project', [], [], label)[0].id).toBe('project:command:review');
  });
  it('uses the same canonical project path ID as Web, including worktree-independent root and Unicode', () => {
    const location = native.projectStarterLocation('/home/user/', '/workspace/项目/');
    expect(location.path).toBe(`/home/user/.config/gcode/projects/${createProjectIdFromPath('/workspace/项目')}.json`);
    expect(() => native.projectStarterLocation('', '/repo')).toThrow();
    expect(native.projectStarterConfig('')).toEqual({});
    expect(() => native.projectStarterConfig('{broken')).toThrow();
    expect(() => native.projectStarterConfig('[]')).toThrow();
  });
});

it('bundles the new UI helper through only the shared pure modules, with no React, browser API or alias runtime', () => {
  const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..'), output = mkdtempSync(path.join(tmpdir(), 'nsh-new-session-ui-'));
  try {
    const metafile = path.join(output, 'graph.json');
    const result = spawnSync('bun', ['build', 'packages/nsh/new-session-ui-helpers.ts', '--target=browser', `--outdir=${output}`, `--metafile=${metafile}`], { cwd: root, encoding: 'utf8' });
    expect(result.status, result.stdout + result.stderr).toBe(0);
    const modules = JSON.parse(readFileSync(metafile, 'utf8')).inputs as Record<string, { imports: { original?: string; external?: boolean }[] }>;
    expect(Object.keys(modules).sort()).toEqual([
      'packages/nsh/chat-models-helpers.ts', 'packages/nsh/model.ts', 'packages/nsh/new-session-ui-helpers.ts', 'packages/nsh/provider-order.ts',
      'packages/nsh/shared/lib/draftStarters.ts', 'packages/nsh/shared/lib/modelDisplay.ts', 'packages/nsh/shared/lib/modelVariantOrder.ts', 'packages/nsh/shared/lib/projectId.ts', 'packages/nsh/shared/lib/search/modelSearch.ts',
    ]);
    expect(modules['packages/nsh/shared/lib/draftStarters.ts'].imports).toEqual([]);
    expect(modules['packages/nsh/shared/lib/projectId.ts'].imports).toEqual([]);
    for (const module of Object.values(modules)) for (const dependency of module.imports) {
      expect(dependency.external).not.toBe(true); expect(dependency.original?.startsWith('@')).not.toBe(true);
    }
  } finally { rmSync(output, { recursive: true, force: true }); }
});

describe('native wrapping drag contract', () => {
  const rects: native.StarterRect[] = [
    { id: 'global:command:z', x: 0, y: 0, width: 80, height: 28 },
    { id: 'global:command:a', x: 82, y: 0, width: 140, height: 28 },
    { id: 'global:command:m', x: 0, y: 30, width: 100, height: 28 },
    { id: 'project:skill:local', x: 102, y: 30, width: 50, height: 28 },
    { id: native.STARTER_TRASH, x: 250, y: 0, width: 24, height: 24 },
  ];
  it('uses 2D center collisions across rows and requires a drop within the trash target', () => {
    expect(native.closestStarter(rects, rects[0], 10, 30)).toBe('global:command:m');
    expect(native.closestStarter(rects, rects[0], 222, -2)).toBe(native.STARTER_TRASH);
    expect(native.closestStarter(rects, rects[0], 222, 11)).toBe('global:command:a');
  });
  it('previews only translation without stretching, committing a stable-ID reorder only at drop', () => {
    const refs = [command('z'), command('a'), command('m')];
    expect(native.starterTranslation(rects[1].id, rects[0].id, rects[2].id, rects)).toEqual({ x: -82, y: 0 });
    expect(native.starterTranslation(rects[2].id, rects[0].id, rects[2].id, rects)).toEqual({ x: 82, y: -30 });
    expect(native.moveStarter(refs, 'global', rects[0].id, rects[2].id)).toEqual([command('a'), command('m'), command('z')]);
    expect(refs).toEqual([command('z'), command('a'), command('m')]);
    expect(native.moveStarter(refs, 'global', rects[0].id, rects[3].id)).toBe(refs);
    expect(native.starterTranslation(rects[3].id, rects[0].id, rects[2].id, rects)).toEqual({ x: 0, y: 0 });
  });
});

describe('Model selection contracts', () => {
  const providers = [{ id: 'p', models: { first: { id: 'first' }, current: { id: 'current', variants: { high: {} } } } }];
  it('retains the last admitted model only when available', () => {
    const last = { providerID: 'p', id: 'current', variant: 'high' };
    expect(native.defaultDraftSelection(providers, last)).toEqual({ model: last });
    expect(native.defaultDraftSelection(providers, { ...last, variant: 'removed' })).toEqual({ model: { providerID: 'p', id: 'current' } });
    expect(native.defaultDraftSelection([], last)).toEqual({});
  });
  it('selects the first available model when no admitted model matches', () => {
    const first = { model: { providerID: 'p', id: 'first' } };
    expect(native.defaultDraftSelection(providers)).toEqual(first);
    expect(native.defaultDraftSelection([{ id: 'empty' }, ...providers], { providerID: 'gone', id: 'current' })).toEqual(first);
  });
});
