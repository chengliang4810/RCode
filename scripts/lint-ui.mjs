import { execFileSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { ESLint } from 'eslint';
import { uiConfig, uiFiles } from './eslint-plugin-gcode/index.mjs';
import { baselineFile, prune, readBaseline, validateBaseline } from './eslint-plugin-gcode/baseline.mjs';
import { lintStaged, stagedPaths } from './eslint-plugin-gcode/staged.mjs';

const mode = process.argv[2] ?? '--check';
if (!['--check', '--fix', '--audit', '--prune', '--staged'].includes(mode) || process.argv.length > 3) {
  throw Error('用法 node scripts/lint-ui.mjs [--check|--fix|--audit|--prune|--staged]');
}

const git = (...args) => execFileSync('git', args, { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
const baselinePath = 'scripts/eslint-plugin-gcode/baseline.json';
const staged = mode === '--staged';
const paths = staged ? stagedPaths(git) : [];
if (staged && !paths.length) process.exit(0);
// The first commit introducing the tooling may not have staged the baseline yet.
const baseline = staged && git('ls-files', '--', baselinePath).trim()
  ? JSON.parse(git('show', ':' + baselinePath)) : readBaseline();
const base = process.env.UI_LINT_BASE;
if (base && !/^[a-f0-9]{40}$/.test(base)) throw Error('无效的基线版本');
let previous;
if (base && !/^0+$/.test(base) && git('ls-tree', '--name-only', base, '--', baselinePath).trim()) {
  previous = JSON.parse(git('show', base + ':' + baselinePath));
}
validateBaseline(baseline, previous);
const inventory = {};
const eslint = new ESLint({
  overrideConfigFile: true,
  overrideConfig: uiConfig({ baseline: mode === '--audit' ? {} : baseline, inventory }),
  fix: mode === '--fix',
});
const results = [];
if (staged) {
  results.push(...await lintStaged(eslint, paths, git));
} else {
  results.push(...await eslint.lintFiles(uiFiles));
}
if (mode === '--fix') await ESLint.outputFixes(results);
const formatter = await eslint.loadFormatter('stylish');
const output = await formatter.format(results);
if (output) console.log(output);
const errors = results.reduce((sum, file) => sum + file.errorCount + file.warningCount, 0);
console.log('UI Lint · ' + results.length + ' 个文件 · ' + errors + ' 项' + (mode === '--audit' ? '（含历史记录）' : '新增问题'));
if (errors) process.exitCode = 1;
else if (mode === '--prune') {
  writeFileSync(baselineFile, JSON.stringify(prune(baseline, inventory), null, 2) + '\n');
} else if (mode === '--check' && base) {
  // Once fixed, an old occurrence must never be available for reuse.
  const remaining = prune(baseline, inventory);
  if (Object.keys(baseline).some(key => Object.keys(baseline[key]).some(hash => baseline[key][hash] !== remaining[key]?.[hash]))) {
    throw Error('有已修复的历史记录，请运行 bun run lint:ui:prune 并提交缩减后的基线。');
  }
}
