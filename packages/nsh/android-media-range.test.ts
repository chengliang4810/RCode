import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, it } from 'vitest';

it('reads Windows media over bounded HTTP ranges and rejects version changes', () => {
  const root = path.dirname(fileURLToPath(import.meta.url));
  const out = mkdtempSync(path.join(tmpdir(), 'nsh-media-range-'));
  try {
    const source = path.join(out, 'MediaDataSource.java');
    writeFileSync(source, [
      'package android.media;',
      'public abstract class MediaDataSource implements java.io.Closeable {',
      '  public abstract long getSize();',
      '  public abstract int readAt(long position, byte[] buffer, int offset, int count) throws java.io.IOException;',
      '}',
    ].join('\n'));
    execFileSync('javac', [
      '-encoding', 'UTF-8', '-sourcepath', path.join(root, 'android/src'), '-d', out,
      source, path.join(root, 'tests/MediaRangeCheck.java'),
    ], { stdio: 'inherit' });
    const result = execFileSync('java', ['-ea', '-cp', out, 'com.jimuqu.gcode.nsh.MediaRangeCheck'], { encoding: 'utf8' });
    expect(result.trim()).toBe('MEDIA_RANGE_OK');
  } finally {
    rmSync(out, { recursive: true, force: true });
  }
}, 60_000);
