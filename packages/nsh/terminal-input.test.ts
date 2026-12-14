import { appendFile, mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { expect, it } from 'vitest';
import { createTerminalInputQueue } from './terminal-input';

it('serializes UTF-8 and control bytes and discards stale input on tab changes and overflow', async () => {
  const root = await mkdtemp(path.join(tmpdir(), 'terminal-input-'));
  try {
    let tab = 'first';
    const queue = createTerminalInputQueue(async data => {
      await appendFile(path.join(root, tab), data);
      return 'accepted';
    }, () => !!tab);
    queue.push('a', null);
    queue.push('discard', null);
    queue.reset();
    tab = 'second';
    queue.push('b', null);
    queue.push('中文', null);
    queue.push('c', 'ctrl');
    await expect.poll(async () => readFile(path.join(root, tab), 'utf8').catch(() => '')).toBe('b中文\x03');
    expect(await readFile(path.join(root, 'first'), 'utf8')).toBe('a');
    expect(queue.push('字'.repeat(21846), null)).toBe(false);
    tab = '';
    expect(queue.push('background', null)).toBe(false);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});
