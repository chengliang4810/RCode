import { copyFileSync, cpSync, existsSync, mkdirSync, readdirSync, symlinkSync } from 'node:fs';
import path from 'node:path';

const SOURCE_EXTENSIONS = new Set(['.ts', '.tsx', '.js', '.jsx', '.json']);
const directoryLink = process.platform === 'win32' ? 'junction' : 'dir';

export function stageIsolatedNshRoot(root, temporary) {
  const appDir = path.join(temporary, 'nsh');
  mkdirSync(appDir, { recursive: true });
  for (const [name, target] of [
    ['node_modules', path.resolve(root, '../../node_modules')],
  ]) {
    const link = path.join(temporary, name);
    if (!existsSync(link) && existsSync(target)) {
      symlinkSync(target, link, directoryLink);
    }
  }
  const pkgNodeModules = path.join(root, 'node_modules');
  const appNodeModules = path.join(appDir, 'node_modules');
  if (!existsSync(appNodeModules) && existsSync(pkgNodeModules)) {
    symlinkSync(pkgNodeModules, appNodeModules, directoryLink);
  }
  for (const dir of ['assets', 'shared']) {
    const source = path.join(root, dir);
    if (existsSync(source)) cpSync(source, path.join(appDir, dir), { recursive: true });
  }
  const kitDir = path.join(root, 'kit');
  if (existsSync(kitDir)) {
    mkdirSync(path.join(appDir, 'kit'), { recursive: true });
    for (const entry of readdirSync(kitDir, { withFileTypes: true })) {
      if (!entry.isFile() || entry.name.includes('.test.')) continue;
      if (!SOURCE_EXTENSIONS.has(path.extname(entry.name))) continue;
      copyFileSync(path.join(kitDir, entry.name), path.join(appDir, 'kit', entry.name));
    }
  }
  for (const entry of readdirSync(root, { withFileTypes: true })) {
    if (!entry.isFile()) continue;
    if (entry.name.includes('.test.')) continue;
    const ext = path.extname(entry.name);
    if (!SOURCE_EXTENSIONS.has(ext)) continue;
    copyFileSync(path.join(root, entry.name), path.join(appDir, entry.name));
  }
  return appDir;
}
