import { connectionStoreSources } from './tests/connection-store-sources';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { expect, it } from 'vitest';

it('production connection metadata transitions pass a Foundation-only synthetic harness without Keychain or network', () => {
  const root = path.dirname(fileURLToPath(import.meta.url));
  const temporary = mkdtempSync(path.join(tmpdir(), 'nsh-connection-editor-'));
  try {
    const source = readFileSync(path.join(root, 'ios/ConnectionStore.swift'), 'utf8');
    const marker = source.indexOf('/// One atomic Keychain');
    expect(marker).toBeGreaterThan(0);
    const types = source.slice(0, marker).replace(/import Security\r?\n/, '');
    expect(types).not.toContain('SecItem');
    writeFileSync(path.join(temporary, 'Types.swift'), types);
    const binary = path.join(temporary, process.platform === 'win32' ? 'check.exe' : 'check');
    const compile = spawnSync('swiftc', ['-swift-version', '5', path.join(temporary, 'Types.swift'), path.join(root, 'ios/connection-editor.swift'), path.join(root, 'connection-editor-harness.swift'), '-o', binary], { encoding: 'utf8', timeout: 60_000 });
    expect(compile.status, compile.stderr || compile.error?.message).toBe(0);
    const run = spawnSync(binary, [], { encoding: 'utf8', timeout: 15_000 });
    expect(run.status, run.stderr || run.error?.message).toBe(0);
    expect(run.stdout.trim()).toBe('connection-editor Foundation synthetic harness passed');
  } finally { rmSync(temporary, { recursive: true, force: true }); }
}, 90_000);

it('production transport partition restoration and mutations are atomic with synthetic persistence and no Keychain/network', () => {
  const root = path.dirname(fileURLToPath(import.meta.url));
  const temporary = mkdtempSync(path.join(process.env.GCODE_TMP_DIR || tmpdir(), 'nsh-connection-transport-'));
  try {
    const binary = path.join(temporary, process.platform === 'win32' ? 'check.exe' : 'check');
    const compile = spawnSync('swiftc', ['-swift-version', '5', '-warnings-as-errors', ...connectionStoreSources(root, temporary), path.join(root, 'tests/connection-transport.swift'), '-o', binary], { encoding: 'utf8', timeout: 60_000 });
    expect(compile.status, compile.stderr || compile.error?.message).toBe(0);
    const run = spawnSync(binary, [], { encoding: 'utf8', timeout: 15_000 });
    expect(run.status, run.stderr || run.error?.message).toBe(0);
    expect(run.stdout.trim()).toBe('connection-transport atomic harness passed');
  } finally { rmSync(temporary, { recursive: true, force: true }); }
}, 90_000);
