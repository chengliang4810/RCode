import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { expect, it } from 'vitest';

const root = path.dirname(fileURLToPath(import.meta.url));
it('focused NSH public SDK TypeScript typecheck only; does not invoke nsh or build main', () => {
  const temporary = mkdtempSync(path.join(process.env.GCODE_TMP_DIR || tmpdir(), 'terminal-ts-'));
  try {
    const config = path.join(temporary, 'tsconfig.json');
    writeFileSync(config, JSON.stringify({ extends: path.join(root, 'tsconfig.json'), include: [], exclude: [], files: [path.join(root, '.nsh/types/nsh/globals.d.ts'), path.join(root, '.nsh/types/nsh/assets.d.ts'), path.join(root, '.nsh/types/nsh/tokens.d.ts'), path.join(root, 'terminal.tsx')] }));
    const result = spawnSync(process.execPath, [path.join(root, '../../node_modules/typescript/bin/tsc'), '--project', config, '--pretty', 'false'], { encoding: 'utf8', timeout: 60_000 });
    expect(result.status, result.stdout + result.stderr).toBe(0);
  } finally { rmSync(temporary, { recursive: true, force: true }); }
}, 70_000);
