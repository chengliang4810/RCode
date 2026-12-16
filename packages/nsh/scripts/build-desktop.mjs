import { execFileSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { nshRevision, resolveNshExecutable } from './nsh-toolchain.mjs';
import { readDesktopOtaConfig, writeDesktopOtaConfig } from './desktop-ota-config.mjs';

const packageRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const desktopDir = path.join(packageRoot, 'desktop');
const args = new Set(process.argv.slice(2));
const debug = args.has('--debug');
const hostOnly = args.has('--host-only');
const withDev = args.has('--dev') || debug;
const release = args.has('--release') || (!debug && !hostOnly);
const skipBundle = args.has('--no-bundle');
const repoRoot = path.resolve(packageRoot, '../..');
const rootPkg = JSON.parse(readFileSync(path.join(repoRoot, 'package.json'), 'utf8'));
const releaseVersion = (process.env.GCODE_NSH_RELEASE_VERSION || '').trim() || rootPkg.version || '0.1.0';
const releaseBuild = (process.env.GCODE_NSH_RELEASE_BUILD || '').trim() || '1';
const bundleName = (process.env.GCODE_DESKTOP_BUNDLE_NAME || '').trim() || 'GCodeNative';
const displayName = (process.env.GCODE_DESKTOP_DISPLAY_NAME || '').trim() || (bundleName === 'GCode' ? 'GCode' : 'GCode Native');
const { schemes } = JSON.parse(readFileSync(path.join(packageRoot, 'nsh.json'), 'utf8'));

const cargoArgs = ['build', '--manifest-path', path.join(desktopDir, 'Cargo.toml')];
if (release) cargoArgs.push('--release');
if (withDev) cargoArgs.push('--features', 'dev');

const sdkArgs = [];
const nshSourceDir = process.env.NSH_SOURCE_DIR;
if (nshSourceDir) {
  const resolved = path.resolve(nshSourceDir);
  const crates = [
    'nsh-engine',
    'nsh-base',
    'nsh-core',
    'nsh-platform-macos',
    'nsh-platform-windows',
    'nsh-platform-apple',
    'nsh-dev',
    'nsh-testing',
    'nsh-js',
    'nsh-package',
    'nsh-i18n',
    'nsh-updater',
    'nsh-macros',
    'nsh-gpu',
  ];
  for (const name of crates) {
    const cratePath = path.join(resolved, 'crates', name);
    if (existsSync(cratePath)) {
      sdkArgs.push(
        '--config',
        `patch."https://github.com/longbridge/nsh".${name}.path="${cratePath.replace(/\\/g, '/')}"`,
      );
    }
  }
}

const cargoBin = path.join(homedir(), '.cargo', 'bin');
const env = {
  ...process.env,
  PATH: [process.env.PATH ?? '', cargoBin].filter(Boolean).join(path.delimiter),
};

async function resolveDesktopNshBin() {
  if (process.platform !== 'win32') {
    return resolveNshExecutable();
  }
  const explicit = process.env.NSH_BIN?.trim();
  if (explicit && existsSync(explicit)) return path.resolve(explicit);
  const bundled = path.join(packageRoot, `.nsh/toolchain/nightly-${nshRevision.slice(0, 7)}/bin/nsh.exe`);
  if (existsSync(bundled)) return bundled;
  for (const dir of (process.env.PATH ?? '').split(path.delimiter)) {
    if (!dir) continue;
    for (const name of ['nsh.exe', 'nsh']) {
      const candidate = path.join(dir, name);
      if (existsSync(candidate)) return candidate;
    }
  }
  throw new Error('Cannot find nsh.exe on PATH; set NSH_BIN');
}

const prebuilt = process.env.GCODE_DESKTOP_PREBUILT_HOST;
if (prebuilt && (withDev || hostOnly || !release || args.has('--test-input') || args.has('--test-popover'))) {
  throw new Error('Only release packaging accepts a prebuilt desktop host');
}
if (!prebuilt && process.platform === 'win32') {
  const { stageWindowsInput } = await import('../desktop/windows-input/stage.mjs');
  sdkArgs.push(...stageWindowsInput(env, sdkArgs));
  if (args.has('--test-input') || args.has('--test-popover')) {
    const filter = args.has('--test-popover') ? 'gcode_popover_' : 'gcode_inline_';
    const target = path.join(desktopDir, 'target');
    const staged = path.join(target, 'windows-input');
    const packages = JSON.parse(execFileSync('cargo', ['metadata', '--no-deps', '--format-version=1'], { cwd: desktopDir, env })).packages;
    const platform = packages.find(pkg => pkg.name === 'gcode-nsh-desktop')?.dependencies.find(dep => dep.name === 'nsh-platform-windows');
    if (!platform) throw new Error('Missing desktop Windows platform dependency');
    // Cargo only resolves test-only dependencies for workspace members.
    cpSync(path.join(desktopDir, 'Cargo.lock'), path.join(staged, 'Cargo.lock'));
    execFileSync('cargo', [
      'test', '--manifest-path', path.join(staged, 'Cargo.toml'), '--target-dir', target, ...sdkArgs,
      '-p', platform.name, '--lib', ...(platform.uses_default_features ? [] : ['--no-default-features']),
      '--features', platform.features.join(','), filter,
    ], { cwd: desktopDir, env, stdio: 'inherit' });
    process.exit(0);
  }
}
if (!prebuilt) {
  const { stageWindowAppearance } = await import('../desktop/window-appearance/stage.mjs');
  sdkArgs.push(...stageWindowAppearance(env, sdkArgs));
  execFileSync('cargo', [...cargoArgs, ...sdkArgs], { cwd: desktopDir, env, stdio: 'inherit' });
}

const profile = release ? 'release' : 'debug';
const exeName = process.platform === 'win32' ? 'gcode-nsh-desktop.exe' : 'gcode-nsh-desktop';
const builtBin = prebuilt ? path.resolve(repoRoot, prebuilt) : path.join(desktopDir, 'target', profile, exeName);
if (!existsSync(builtBin)) {
  throw new Error(`Expected built desktop host binary at ${builtBin}`);
}

const outRoot = path.join(packageRoot, '.nsh', 'out', 'desktop');
mkdirSync(outRoot, { recursive: true });

if (hostOnly) {
  console.log(builtBin);
  process.exit(0);
}

const bundleDir = path.join(outRoot, 'bundle');
if (!skipBundle) {
  const { stageNativeApplication, validateNativeApplicationBundle } = await import('./stage-native-application.mjs');
  const nshBin = await resolveDesktopNshBin();
  const stageParent = mkdtempSync(path.join(tmpdir(), 'gcode-nsh-desktop-stage-'));
  const stageRoot = path.join(stageParent, 'stage');
  try {
    const staged = await stageNativeApplication({ root: stageRoot, entry: 'packages/nsh/DesktopApp.tsx' });
    rmSync(bundleDir, { recursive: true, force: true });
    execFileSync(
      nshBin,
      ['build', staged.entry, '--release', '--split', '--out', bundleDir],
      { cwd: staged.cwd, stdio: 'inherit' },
    );
    await validateNativeApplicationBundle(bundleDir, staged.manifest);
  } finally {
    rmSync(stageParent, { recursive: true, force: true });
  }
  const nshTsconfig = path.join(packageRoot, '.nsh', 'tsconfig.json');
  if (!existsSync(nshTsconfig)) {
    const scaffoldParent = mkdtempSync(path.join(tmpdir(), 'gcode-nsh-scaffold-'));
    const scaffoldDir = path.join(scaffoldParent, 'scaffold');
    try {
      execFileSync(nshBin, ['init', scaffoldDir, '--template', 'ts'], { stdio: 'inherit' });
      mkdirSync(path.join(packageRoot, '.nsh'), { recursive: true });
      cpSync(path.join(scaffoldDir, '.nsh'), path.join(packageRoot, '.nsh'), { recursive: true });
    } finally {
      rmSync(scaffoldParent, { recursive: true, force: true });
    }
  }
}

for (const file of ['bundle.js', 'bundle.nshc', 'app.json']) {
  if (!existsSync(path.join(bundleDir, file))) throw new Error(`Missing desktop bundle file: ${file}`);
}

const writeStartupChunksManifest = dir => {
  const visited = [];
  const seen = new Set();
  const queue = ['bundle.js'];
  while (queue.length > 0) {
    const file = queue.shift();
    const full = path.join(dir, file);
    if (!existsSync(full) || !existsSync(full.replace(/\.js$/, '.nshc'))) throw new Error(`Missing startup module: ${file}`);
    const src = readFileSync(full, 'utf8');
    for (const m of src.matchAll(/\b(?:from|import)\s*["']\.\/([^"'/]+\.js)["']/g)) {
      const spec = m[1];
      if (!seen.has(spec)) {
        seen.add(spec);
        visited.push(spec);
        queue.push(spec);
      }
    }
  }
  writeFileSync(path.join(dir, 'startup-chunks.json'), JSON.stringify(visited));
  return new Set(visited);
};

const copyDesktopBundle = (src, dst) => {
  const startupJs = writeStartupChunksManifest(src);
  const startupNshc = new Set([...startupJs].map(f => f.replace(/\.js$/, '.nshc')));
  cpSync(src, dst, {
    recursive: true,
    // Ship precompiled `bundle.nshc` + static startup `*.nshc` + on-demand lazy `*.js` chunks + assets.
    // Exclude `.js.map`, unused root `bundle.js`, startup chunk `.js` (already compiled to `.nshc`),
    // and lazy chunk `.nshc` (loaded on demand from `.js`).
    filter: entryPath => {
      const rel = path.relative(src, entryPath);
      if (!rel || rel === 'assets' || rel.startsWith(`assets${path.sep}`)) return true;
      if (rel.endsWith('.map')) return false;
      if (rel === 'bundle.js') return false;
      if (rel === 'bundle.nshc' || rel === 'app.json' || rel === 'capabilities.json' || rel === 'startup-chunks.json') {
        return true;
      }
      if (rel.endsWith('.nshc')) return startupNshc.has(rel);
      if (rel.endsWith('.js')) return !startupJs.has(rel);
      return true;
    },
  });
};

if (process.platform === 'darwin') {
  const appBundle = path.join(outRoot, `${bundleName}.app`);
  const contents = path.join(appBundle, 'Contents');
  const macosDir = path.join(contents, 'MacOS');
  const resourcesNsh = path.join(contents, 'Resources', 'nsh');
  rmSync(appBundle, { recursive: true, force: true });
  mkdirSync(macosDir, { recursive: true });
  mkdirSync(resourcesNsh, { recursive: true });

  cpSync(builtBin, path.join(macosDir, bundleName));
  cpSync(fileURLToPath(new URL('./macos-app.icns', import.meta.url)), path.join(contents, 'Resources', 'icon.icns'));
  copyDesktopBundle(bundleDir, resourcesNsh);
  if (!withDev) {
    const otaConfig = await readDesktopOtaConfig(process.env);
    await writeDesktopOtaConfig(otaConfig, resourcesNsh, { displayName });
  }

  writeFileSync(
    path.join(contents, 'Info.plist'),
    `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleAllowMixedLocalizations</key>
  <true/>
  <key>CFBundleLocalizations</key>
  <array>
    <string>en</string>
    <string>zh-Hans</string>
    <string>zh-Hant</string>
    <string>ja</string>
    <string>ko</string>
    <string>fr</string>
    <string>es</string>
    <string>pl</string>
    <string>pt-BR</string>
    <string>uk</string>
  </array>
  <key>CFBundleExecutable</key>
  <string>${bundleName}</string>
  <key>CFBundleIconFile</key>
  <string>icon.icns</string>
  <key>CFBundleIdentifier</key>
  <string>com.jimuqu.gcode.nsh</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleDisplayName</key>
  <string>${displayName}</string>
  <key>CFBundleName</key>
  <string>${displayName}</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
${withDev ? '' : `  <key>CFBundleURLTypes</key>
  <array><dict>
    <key>CFBundleURLName</key><string>com.jimuqu.gcode.nsh</string>
    <key>CFBundleURLSchemes</key>
    <array>${schemes.map(scheme => `<string>${scheme}</string>`).join('')}</array>
  </dict></array>
`}  <key>CFBundleShortVersionString</key>
  <string>${releaseVersion}</string>
  <key>CFBundleVersion</key>
  <string>${releaseBuild}</string>
  <key>LSMinimumSystemVersion</key>
  <string>14.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSMicrophoneUsageDescription</key>
  <string>GCode uses the microphone for voice dictation.</string>
  <key>NSScreenCaptureUsageDescription</key>
  <string>GCode uses Screen Recording for Remote Desktop streaming.</string>
  <key>NSAppTransportSecurity</key>
  <dict>
    <key>NSAllowsArbitraryLoadsInWebContent</key>
    <true/>
    <key>NSAllowsLocalNetworking</key>
    <true/>
  </dict>
</dict>
</plist>
`,
  );
  console.log(appBundle);
} else if (process.platform === 'win32') {
  const winOut = path.join(outRoot, `${bundleName}-win`);
  const resources = path.join(winOut, 'resources');
  rmSync(winOut, { recursive: true, force: true });
  mkdirSync(resources, { recursive: true });
  cpSync(builtBin, path.join(winOut, `${bundleName}.exe`));
  copyDesktopBundle(bundleDir, resources);
  cpSync(fileURLToPath(new URL('./windows-installer.ico', import.meta.url)), path.join(resources, 'icon.ico'));
  if (!withDev) {
    const otaConfig = await readDesktopOtaConfig(process.env);
    await writeDesktopOtaConfig(otaConfig, resources, { displayName });
  }
  console.log(winOut);
} else {
  console.log(builtBin);
}
