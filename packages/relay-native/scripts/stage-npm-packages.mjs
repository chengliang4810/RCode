#!/usr/bin/env node
/**
 * Stages publishable per-platform npm packages for `@jimuqu/relay-native`:
 *   - @jimuqu/relay-native-linux-x64     (static musl, glibc & musl compatible)
 *   - @jimuqu/relay-native-linux-arm64   (static musl, glibc & musl compatible)
 *   - @jimuqu/relay-native-darwin-arm64
 *   - @jimuqu/relay-native-darwin-x64
 *   - @jimuqu/relay-native-win32-x64
 *
 * Usage:
 *   node packages/relay-native/scripts/stage-npm-packages.mjs [--artifact-dir <path>] [--target <platform-key>]
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const pkgRoot = path.resolve(__dirname, '..');
const mainPkg = JSON.parse(fs.readFileSync(path.join(pkgRoot, 'package.json'), 'utf8'));
const version = mainPkg.version;

const PLATFORMS = [
  {
    key: 'linux-x64',
    pkgName: '@jimuqu/relay-native-linux-x64',
    os: ['linux'],
    cpu: ['x64'],
    bins: ['gcode-relay', 'gcode-push-relay'],
  },
  {
    key: 'linux-arm64',
    pkgName: '@jimuqu/relay-native-linux-arm64',
    os: ['linux'],
    cpu: ['arm64'],
    bins: ['gcode-relay', 'gcode-push-relay'],
  },
  {
    key: 'darwin-arm64',
    pkgName: '@jimuqu/relay-native-darwin-arm64',
    os: ['darwin'],
    cpu: ['arm64'],
    bins: ['gcode-relay', 'gcode-push-relay'],
  },
  {
    key: 'darwin-x64',
    pkgName: '@jimuqu/relay-native-darwin-x64',
    os: ['darwin'],
    cpu: ['x64'],
    bins: ['gcode-relay', 'gcode-push-relay'],
  },
  {
    key: 'win32-x64',
    pkgName: '@jimuqu/relay-native-win32-x64',
    os: ['win32'],
    cpu: ['x64'],
    bins: ['gcode-relay.exe', 'gcode-push-relay.exe'],
  },
];

const args = process.argv.slice(2);
let artifactDir = path.join(pkgRoot, 'target', 'release');
let onlyTarget = null;
for (let i = 0; i < args.length; i += 1) {
  if (args[i] === '--artifact-dir' && args[i + 1]) artifactDir = path.resolve(args[++i]);
  if (args[i] === '--target' && args[i + 1]) onlyTarget = args[++i];
}

const currentPlatformKey = `${process.platform}-${process.arch}`;
const outRoot = path.join(pkgRoot, 'npm');
fs.mkdirSync(outRoot, { recursive: true });

for (const plat of PLATFORMS) {
  if (onlyTarget && plat.key !== onlyTarget) continue;
  const dir = path.join(outRoot, plat.key);
  fs.mkdirSync(dir, { recursive: true });

  const pkgJson = {
    name: plat.pkgName,
    version,
    description: `Prebuilt Rust native binaries (gcode-relay, gcode-push-relay) for @jimuqu/relay-native (${plat.key})`,
    license: mainPkg.license || 'Elastic-2.0',
    repository: mainPkg.repository,
    publishConfig: { access: 'public' },
    os: plat.os,
    cpu: plat.cpu,
    files: [...plat.bins, 'README.md'],
  };
  fs.writeFileSync(path.join(dir, 'package.json'), `${JSON.stringify(pkgJson, null, 2)}\n`, 'utf8');
  fs.writeFileSync(
    path.join(dir, 'README.md'),
    `# ${plat.pkgName}\n\nPrebuilt Rust native binaries for \`@jimuqu/relay-native\` on \`${plat.key}\`.\n`,
    'utf8',
  );

  const shouldCopy = onlyTarget === plat.key || (!onlyTarget && plat.key === currentPlatformKey);
  if (shouldCopy) {
    let copied = 0;
    for (const binFile of plat.bins) {
      const src = path.join(artifactDir, binFile);
      const dst = path.join(dir, binFile);
      if (fs.existsSync(src)) {
        fs.copyFileSync(src, dst);
        if (!binFile.endsWith('.exe')) fs.chmodSync(dst, 0o755);
        copied += 1;
      }
    }
    console.log(
      `[stage-npm-packages] staged ${plat.pkgName}@${version} (${copied}/${plat.bins.length} binaries copied from ${path.relative(pkgRoot, artifactDir)})`,
    );
  } else {
    console.log(`[stage-npm-packages] wrote manifest for ${plat.pkgName}@${version}`);
  }
}
