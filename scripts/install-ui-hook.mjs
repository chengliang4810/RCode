import { chmodSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
const dir = join(root, '.git');
if (!process.env.CI && existsSync(join(dir, 'config'))) {
  const hooks = join(dir, 'hooks');
  const target = join(hooks, 'pre-commit');
  const body = '#!/bin/sh\n# gcode-ui-lint\nexec node scripts/lint-ui.mjs --staged\n';
  if (/^\s*hooksPath\s*=/im.test(readFileSync(join(dir, 'config'), 'utf8'))
      || (existsSync(target) && readFileSync(target, 'utf8') !== body)) {
    console.warn('已保留自定义 Git 钩子。请在现有 pre-commit 中调用 node scripts/lint-ui.mjs --staged');
  } else {
    mkdirSync(hooks, { recursive: true });
    if (!existsSync(target)) writeFileSync(target, body, { flag: 'wx' });
    chmodSync(target, 0o755);
    console.log('已启用 UI Lint 提交前检查');
  }
}
