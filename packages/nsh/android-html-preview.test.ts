import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, it } from 'vitest';

it('keeps Android HTML documents and relative resources within their host directory', () => {
  const root = path.dirname(fileURLToPath(import.meta.url));
  const out = mkdtempSync(path.join(tmpdir(), 'nsh-html-preview-'));
  try {
    execFileSync('javac', [
      '-encoding', 'UTF-8', '-sourcepath', path.join(root, 'android/src'), '-d', out,
      path.join(root, 'tests/HtmlPreviewCheck.java'),
    ], { stdio: 'inherit' });
    const result = execFileSync('java', ['-ea', '-cp', out, 'com.jimuqu.gcode.nsh.HtmlPreviewCheck'], { encoding: 'utf8' });
    expect(result.trim()).toBe('HTML_PREVIEW_OK');
  } finally {
    rmSync(out, { recursive: true, force: true });
  }
}, 60_000);
