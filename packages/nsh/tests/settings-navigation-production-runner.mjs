import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { stageIsolatedNshRoot } from './isolated-nsh-fixture.mjs';

export const settingsNavigationCapabilities = [
  'authorization.cache.ready', 'authorization.cache.list', 'authorization.cache.retry', 'camera.canScan', 'feedback.layout',
  'connection.list', 'runtime.request', 'runtime.stream', 'runtime.stop', 'appearance.reset', 'appearance.apply',
  'notification.configure', 'native.diagnostics.status', 'speech.prepare', 'speech.stop', 'speech.release',
];

/** App, native bytecode, config and Storage identity are isolated; no synthetic UI or navigation callbacks. */
export function withSettingsNavigationProductionFixture(root, run) {
  const parent = process.env.GCODE_TMP_DIR || path.join(tmpdir(), 'gcode');
  mkdirSync(parent, { recursive: true });
  const temporary = mkdtempSync(path.join(parent, 'nsh-settings-navigation-'));
  try {
    const directory = stageIsolatedNshRoot(root, temporary);
    const entry = 'App.tsx', host = path.join(directory, 'host.js');
    writeFileSync(path.join(directory, 'nsh.json'), JSON.stringify({ name: 'Settings navigation production fixture', id: 'example.gcode.settings-navigation.' + path.basename(directory).replace(/[^a-z0-9]/gi, '').toLowerCase(), version: '0.1.0', build: 1, theme: path.join(root, 'theme.json'), capabilities: { host: settingsNavigationCapabilities } }));
    writeFileSync(path.join(directory, 'tsconfig.json'), JSON.stringify({ extends: path.join(root, 'tsconfig.json'), include: ['*.tsx', '*.ts'] }));
    writeFileSync(path.join(directory, 'RootSettings.tsx'), `import { mount } from 'nsh';
import { GCodeNativeApp } from './application';
import { app } from './state';
app.tab.set(3);
mount(GCodeNativeApp);
`);
    // Skills is a retained route without a mobile Settings home row.
    writeFileSync(path.join(directory, 'GlobalSkills.tsx'), `import { mount, effect, untracked } from 'nsh';
import { GCodeNativeApp } from './application';
import { app } from './state';
import { nav } from './app-navigation';
app.tab.set(3);
function GlobalSkills() {
  let opened = false;
  effect(() => {
    if (opened || !app.online() || !app.runtimeScope()) return;
    opened = true;
    untracked(() => nav.push({ kind: 'settings', route: { page: 'skills.installed' } }));
  });
  return <GCodeNativeApp />;
}
mount(GlobalSkills);
`);
    // Desktop headless exposes the native Switch. Send notification configuration through the strict Host.
    writeFileSync(path.join(directory, 'MobileSettings.tsx'), `import { mount } from 'nsh';
import { GCodeNativeApp } from './application';
import { registerNotificationCallOverride } from './notification-runtime';
import { native } from './runtime';
registerNotificationCallOverride(native);
mount(GCodeNativeApp);
`);
    const build = spawnSync('bun', ['build', 'tests/settings-navigation-production-host.js', '--target=browser', '--format=esm', '--outfile', host], { cwd: root, encoding: 'utf8', timeout: 30_000 });
    if (build.error) throw build.error;
    if (build.status !== 0) throw new Error('Settings navigation strict Host bundle failed: ' + build.stdout + build.stderr);
    return run({ directory, entry, host });
  } finally { rmSync(temporary, { recursive: true, force: true }); }
}
