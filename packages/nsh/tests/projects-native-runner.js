import { spawnSync } from 'node:child_process';
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { stageIsolatedNshRoot } from './isolated-nsh-fixture.mjs';

/** Bundle the complete synthetic Host; isolate config and Storage from the production app. */
export function withProjectsNativeFixture(root, kind, run) {
  const sources = { 'worktree-sheet': ['projects-worktree.fixture.tsx', 'tests/projects-worktree-host.js'], home: ['projects-native.fixture.tsx', 'tests/projects-host.js'], outer: ['projects-outer.fixture.tsx', 'tests/projects-outer-host.js'], catalog: ['root-catalog-native.fixture.tsx', 'tests/root-catalog-host.js'], worktree: ['projects-worktree.fixture.tsx', 'tests/projects-worktree-host.js'] };
  if (!Object.prototype.hasOwnProperty.call(sources, kind)) throw new Error('Unknown Projects native fixture');
  const parent = process.env.GCODE_TMP_DIR || path.join(tmpdir(), 'gcode');
  mkdirSync(parent, { recursive: true });
  const temporary = mkdtempSync(path.join(parent, 'nsh-projects-native-'));
  try {
    const staged = kind === 'outer' || kind === 'worktree-sheet';
    const directory = staged ? stageIsolatedNshRoot(root, temporary) : temporary;
    if (staged) {
      mkdirSync(path.join(directory, 'tests'), { recursive: true });
      const admission = 'tests/projects-fixture-admission.ts';
      copyFileSync(path.join(root, admission), path.join(directory, admission));
    }
    const [source, hostSource] = sources[kind], host = path.join(directory, 'host.js'), entry = 'App.tsx';
    const build = spawnSync('bun', ['build', hostSource, '--target=browser', '--format=esm', '--outfile', host], { cwd: root, encoding: 'utf8', timeout: 30_000 });
    if (build.error) throw build.error;
    if (build.status !== 0) throw new Error('Projects native Host bundle failed: ' + build.stdout + build.stderr);
    writeFileSync(path.join(directory, 'nsh.json'), JSON.stringify({ name: 'Projects native fixture', id: `example.gcode.${path.basename(directory)}`, version: '0.1.0', build: 1, theme: path.join(root, 'theme.json'), capabilities: { host: ['connection.list', 'runtime.request', 'runtime.stream', 'runtime.stop', 'resources.read', 'resources.cancel'] } }));
    writeFileSync(path.join(directory, entry), `import ${JSON.stringify(path.join(staged ? directory : root, source))};\n`);
    return run({ directory, entry, host });
  } finally { rmSync(temporary, { recursive: true, force: true }); }
}
