import { once } from 'node:events';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, onTestFinished, test } from 'vitest';
import { createMobileDraftRetention } from './mobile-draft-retention';

async function fixture() {
  const root = await mkdtemp(join(tmpdir(), 'mobile-drafts-'));
  const file = (key: string) => join(root, Buffer.from(key).toString('base64url'));
  const storage = {
    async getItem(key: string) {
      try { return await readFile(file(key), 'utf8'); }
      catch (error) { if ((error as NodeJS.ErrnoException).code === 'ENOENT') return null; throw error; }
    },
    setItem: (key: string, value: string) => writeFile(file(key), value),
  };
  const create = () => createMobileDraftRetention(storage, async (_, entry) =>
    (await readFile(file(entry.id), 'utf8')).length > 0);
  let revision = 0, ids = ['unopened'], conflict = false;
  const methods: string[] = [];
  let hold: Promise<void> | undefined;
  const server = createServer(async (req, res) => {
    if (req.url !== '/api/session/retention/drafts') { res.writeHead(404).end(); return; }
    methods.push(req.method!);
    if (req.method === 'PUT') {
      let data = '';
      for await (const chunk of req) data += chunk;
      const input = JSON.parse(data);
      if (Object.keys(input).sort().join() !== 'protectedIDs,revision') { res.writeHead(400).end(); return; }
      if (conflict) { conflict = false; revision++; ids.push('other'); }
      if (input.revision !== revision) { res.writeHead(409).end(); return; }
      revision++;
      ids = input.protectedIDs;
      await hold;
    }
    res.end(JSON.stringify({ revision, protectedIDs: ids }));
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  onTestFinished(async () => { server.close(); server.closeAllConnections(); await rm(root, { recursive: true, force: true }); });
  const request = async (path: string, method = 'GET', body?: unknown) => {
    const response = await fetch('http://127.0.0.1:' + (server.address() as AddressInfo).port + path,
      { method, body: JSON.stringify(body) });
    if (!response.ok) throw Object.assign(new Error('request failed'), { status: response.status });
    return response.json();
  };
  const connect = (sync: ReturnType<typeof create>, auth = 'device') => {
    const stop = sync.connect('host', auth, { request, current: () => true });
    onTestFinished(stop);
    return stop;
  };
  return { create, connect, methods, ids: () => ids, storage, conflict: () => { conflict = true; },
    hold: () => { let release!: () => void; hold = new Promise<void>(resolve => { release = resolve; }); return release; } };
}

test('replays only committed changes for this authorization after restart and merges a concurrent edit', async () => {
  const f = await fixture(), first = f.create();
  expect(first.capture('host', 'device', 'new-session-draft:workspace', '/one')).toBeUndefined();
  const write = first.capture('host', 'device', 'session', '/one')!;
  await write(1, () => f.storage.setItem('session', 'draft'));
  const next = f.create(), disconnect = f.connect(next, 'other-device');
  await next.wake();
  disconnect();
  expect(f.methods).toEqual([]);
  f.conflict();
  f.connect(next);
  await expect.poll(f.ids).toEqual(['unopened', 'other', 'session']);
  expect(f.methods).toEqual(['GET', 'PUT', 'GET', 'PUT']);
  await write(2, () => f.storage.setItem('session', ''));
  await next.wake();
  await expect.poll(f.ids).toEqual(['unopened', 'other']);
});

test('a late acknowledgment cannot erase another change with the same revision', async () => {
  const f = await fixture(), owner = f.create(), release = f.hold();
  const write = owner.capture('host', 'device', 'session', '/one')!;
  await write(1, () => f.storage.setItem('session', 'draft'));
  f.connect(owner);
  await expect.poll(f.ids).toContain('session');
  await write(1, () => f.storage.setItem('session', ''));
  release();
  await expect.poll(f.ids).toEqual(['unopened']);
  await owner.wake();
});

test('resuming the same host rechecks pending writes after an old lease replies and isolates a replacement authorization', async () => {
  const f = await fixture(), sync = f.create();
  const save = sync.capture('host', 'device', 'session', '/one')!;
  const release = f.hold();
  const disconnect = f.connect(sync);
  try {
    await save(1, () => f.storage.setItem('session', 'draft'));
    await expect.poll(f.ids).toContain('session');
    disconnect();
    await save(2, () => f.storage.setItem('session', ''));
    const replacement = f.connect(sync, 'other-device');
    release();
    await sync.wake();
    await sync.wake();
    expect(f.methods).toEqual(['GET', 'PUT']);
    replacement();
    f.connect(sync);
    disconnect();
    await expect.poll(f.ids).toEqual(['unopened']);
    await sync.wake();
    expect(f.methods).toEqual(['GET', 'PUT', 'GET', 'PUT']);
  } finally { release(); }
});

test('unreadable records keep protection and do not block a different saved draft', async () => {
  const f = await fixture(), owner = f.create();
  await owner.capture('host', 'device', 'unopened', '/one')!(1);
  await owner.capture('host', 'device', 'session', '/two')!(1, () => f.storage.setItem('session', 'draft'));
  f.connect(owner);
  await expect.poll(f.ids).toEqual(['unopened', 'session']);
  await f.storage.setItem('unopened', '');
  await owner.wake();
  await expect.poll(f.ids).toEqual(['session']);
});

test('a damaged journal cannot prevent a draft write or be mistaken for an empty device', async () => {
  const f = await fixture(), owner = f.create();
  const key = 'nsh:chat-draft:v1:retention:' + encodeURIComponent(JSON.stringify(['host', 'device']));
  await f.storage.setItem(key, 'incomplete');
  const write = owner.capture('host', 'device', 'session', '/one')!;
  await write(1, () => f.storage.setItem('session', 'draft'));
  expect(await f.storage.getItem('session')).toBe('draft');
  expect(await f.storage.getItem(key)).toBe('incomplete');
  await f.storage.setItem(key, '[]');
  f.connect(owner);
  await expect.poll(f.ids).toEqual(['unopened', 'session']);
  await owner.wake();
});
