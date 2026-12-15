import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { expect, test } from 'vitest';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
type Module = { imports: { path: string; original?: string; external?: boolean }[] };
function graph(entry: string): Record<string, Module> {
  const directory = mkdtempSync(path.join(tmpdir(), 'nsh-picker-dependencies-'));
  try {
    const metafile = path.join(directory, 'graph.json');
    const result = spawnSync('bun', ['build', entry, '--target=browser', '--tree-shaking=false', '--external=nsh', '--external=nsh/*', `--outdir=${directory}`, `--metafile=${metafile}`], { cwd: root, encoding: 'utf8' });
    expect(result.status, result.stdout + result.stderr).toBe(0);
    return JSON.parse(readFileSync(metafile, 'utf8')).inputs;
  } finally { rmSync(directory, { recursive: true, force: true }); }
}

test('picker helpers bundle only the native model adapter and import-free shared modules', () => {
  const modules = graph('packages/nsh/chat-models-helpers.ts');
  expect(Object.keys(modules).sort()).toEqual([
    'packages/nsh/chat-models-helpers.ts',
    'packages/nsh/model.ts',
    'packages/nsh/provider-order.ts',
    'packages/nsh/shared/lib/modelDisplay.ts',
    'packages/nsh/shared/lib/modelVariantOrder.ts',
    'packages/nsh/shared/lib/search/modelSearch.ts',
  ]);
  for (const [file, module] of Object.entries(modules)) {
    if (file === 'packages/nsh/provider-order.ts') expect(module.imports.map(dep => dep.original ?? dep.path)).toEqual(['./model']);
    else if (file !== 'packages/nsh/chat-models-helpers.ts') expect(module.imports).toEqual([]);
    for (const dependency of module.imports) expect(dependency.original ?? dependency.path).toMatch(/^\./);
  }
});

test.each(['chat-models-fixture.tsx', 'chat-composer-selection-fixture.tsx'])('production %s dependency closure contains no React, browser runtime, desktop, relay, or alias imports', entry => {
  const modules = graph(`packages/nsh/${entry}`);
  const allowedShared = /^packages\/ui\/src\/(?:assets\/|components\/(?:icon\/sprite\.ts$|chat\/(?:mobileControlsUtils\.ts$|todo\/todoStatus\.ts$))|contexts\/theme-validation\.ts$|sync\/(?:session-fork-boundary|transcript-order)\.ts$|lib\/(?:followUpBehavior\.ts$|(?:modelBrand|providerBrand)\.ts$|modelDisplay\.ts$|search\/(?:modelSearch|fileMentionSearch|fuzzySearch)\.ts$|composer-autocomplete\/(?:rows|icons|mention-rank)\.ts$|agent(?:Colors|AvatarPalette)\.ts$|(?:typography|fontOptions)\.ts$|touch-gestures\/tap\.ts$|theme\/(?:baseTextColors\.ts$|themes\/)|i18n\/messages\/))/;
  const pureSearchDependency = /^node_modules\/\.bun\/(?:fuzzysort|fuse\.js)@[^/]+\/node_modules\/(?:fuzzysort|fuse\.js)\//;
  const purePathDependency = /^node_modules\/\.bun\/pathe@[^/]+\/node_modules\/pathe\/dist\/(?:index|shared\/pathe\.[\w-]+)\.mjs$/;
  const pureUtilityDependency = /^node_modules\/(?:\.bun\/radashi@[^/]+\/node_modules\/)?radashi\/dist\//;
  const pureModules = new Map<string, string[]>([
    ['packages/nsh/shared/components/chat/attachmentCitations.ts', ['../../composer/inline-attachment-sync', '../../composer/inline-visual']],
    ['packages/nsh/shared/components/chat/fileReferenceParser.ts', ['../../lib/path-utils']],
    ['packages/nsh/shared/components/chat/video.ts', []],
    ['packages/nsh/shared/components/chat/insertionBoundaries.ts', []],
    ['packages/nsh/shared/components/ui/heightSnapPhysics.ts', []],
    ['packages/nsh/shared/composer/inline-attachment-sync.ts', ['./inline-visual']],
    ['packages/nsh/shared/composer/inline-visual.ts', ['../sync/input-draft-types']],
    ['packages/nsh/shared/composer/session-mention-instruction.ts', []],
    ['packages/nsh/shared/composer/session-mention-display.ts', []],
    ['packages/nsh/shared/lib/draftStarters.ts', []],
    ['packages/nsh/shared/lib/dualLimitLru.ts', []],
    ['packages/nsh/shared/lib/instanceScopedStorageKey.ts', []],
    ['packages/nsh/shared/lib/modelIdentifier.ts', []],
    ['packages/nsh/shared/lib/modelVariantOrder.ts', []],
    ['packages/nsh/shared/lib/path-utils.ts', []],
    ['packages/nsh/shared/lib/projectId.ts', []],
    ['packages/nsh/shared/lib/session-retention-policy.ts', []],
    ['packages/nsh/shared/lib/slimActivityPart.ts', []],
    ['packages/nsh/shared/lib/systemReminder.ts', []],
    ['packages/nsh/shared/lib/unicodeMetrics.ts', []],
    ['packages/nsh/shared/lib/workspacePaths.ts', ['./pathNormalization', './systemReminder']],
    ['packages/nsh/shared/lib/worktrees/sessionWorktreeMetadata.ts', ['../pathNormalization', 'radashi']],
    ['packages/nsh/shared/mobile/mobileTabHeaderGeometry.ts', []],
    ['packages/nsh/shared/queries/assistantDTO.ts', []],
    ['packages/nsh/shared/queries/assistantContactMessages.ts', []],
    ['packages/nsh/shared/stores/composerQuotes.ts', []],
    ['packages/nsh/shared/sync/context-usage-projection.ts', ['./session-tool-content', './wire-guards', 'radashi']],
    ['packages/nsh/shared/sync/conversation-order.ts', []],
    ['packages/nsh/shared/sync/input-draft-types.ts', ['../lib/unicodeMetrics']],
    ['packages/nsh/shared/sync/question-form.ts', []],
    ['packages/nsh/shared/sync/session-compaction.ts', []],
    ['packages/nsh/shared/sync/session-tool-content.ts', []],
    ['packages/nsh/shared/sync/streaming-haptic-events.ts', []],
    ['packages/nsh/shared/sync/wire-guards.ts', []],
  ]);
  for (const [file, module] of Object.entries(modules)) {
    expect(file.startsWith('packages/nsh/') || allowedShared.test(file) || pureModules.has(file) || pureSearchDependency.test(file) || file === 'packages/nsh/shared/lib/pathNormalization.ts' || purePathDependency.test(file) || pureUtilityDependency.test(file), `Non-native runtime dependency: ${file}`).toBe(true);
    if (file === 'packages/nsh/shared/lib/pathNormalization.ts') expect(module.imports.map(dependency => dependency.original ?? dependency.path)).toEqual(['pathe']);
    if (purePathDependency.test(file)) for (const dependency of module.imports) {
      expect(dependency.external).not.toBe(true);
      const depPath = path.isAbsolute(dependency.path) ? path.relative(root, dependency.path).replaceAll('\\', '/') : dependency.path;
      expect(purePathDependency.test(depPath), `Non-path runtime entered pathe: ${dependency.path}`).toBe(true);
    }
    const expectedImports = pureModules.get(file);
    if (expectedImports) expect([...new Set(module.imports.map(dependency => dependency.original ?? dependency.path))].sort()).toEqual([...expectedImports].sort());
    if (file === 'packages/nsh/shared/lib/followUpBehavior.ts' || file === 'packages/nsh/shared/components/chat/todo/todoStatus.ts') expect(module.imports).toEqual([]);
    for (const dependency of module.imports) {
      expect(dependency.original?.startsWith('@'), `Unresolved alias in ${file}: ${dependency.original}`).not.toBe(true);
      if (dependency.external) {
        // Bun can mark a relative edge to a module in another bundle chunk as external in its metafile.
        const resolved = dependency.path.startsWith('.') ? path.posix.resolve('/', path.posix.dirname(file), dependency.path).slice(1) : '';
        if ([resolved, `${resolved}.ts`, `${resolved}.tsx`].some(candidate => Object.hasOwn(modules, candidate))) continue;
        expect(dependency.path, `Unsupported external runtime in ${file}`).toMatch(/^nsh(?:\/|$)/);
      }
    }
  }
});
