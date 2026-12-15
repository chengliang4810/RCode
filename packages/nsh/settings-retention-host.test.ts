import { createServer } from 'node:http';
import { once } from 'node:events';
import type { AddressInfo } from 'node:net';
import { expect, onTestFinished, test } from 'vitest';
import { createHost } from './tests/settings-retention-host.js';
import { createRetentionController } from './settings-retention-controller';
import { createRetentionProtection } from './settings-retention-protection';

async function fixture() {
  const host = createHost();
  const server = createServer(async (req, res) => {
    try {
      let data = '';
      for await (const chunk of req) data += chunk;
      const result = host.call('runtime.request', { path: req.url, method: req.method, body: data ? JSON.parse(data) : undefined });
      res.writeHead(result.status).end(JSON.stringify(result.body));
    } catch { res.writeHead(400).end(); }
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  onTestFinished(() => { server.close(); server.closeAllConnections(); });
  const url = 'http://127.0.0.1:' + (server.address() as AddressInfo).port;
  const send = async (path: string, method = 'GET', body?: unknown) => {
    const response = await fetch(url + path, { method, body: JSON.stringify(body) });
    if (!response.ok) throw Object.assign(new Error('request failed'), { status: response.status });
    return response.json();
  };
  const protectedIDs = new Set<string>();
  const current = () => true;
  const client = () => createRetentionController({ current, send, protectedIDs: () => protectedIDs });
  const controller = client();
  await controller.load();
  return { controller, client, protectedIDs, lane: { request: send, current },
    mode: (mode: string) => host.call('retention.fixture.scenario', { mode }),
    audit: () => host.call('retention.fixture.audit') };
}

test('confirm requires a single original preview, bound to a live connection', async () => {
  const { controller: c, audit, lane } = await fixture();
  expect(c.snapshot()).toMatchObject({ ready: true, count: null, preferences: { autoDeleteEnabled: false } });
  expect(audit().catalogReads).toBe(0);
  const changed = (await c.prepare())!;
  await c.confirm({ ...changed });
  await c.confirm(changed);
  const cancelled = (await c.prepare())!;
  c.cancel(); await c.confirm(cancelled);
  const disconnected = (await c.prepare())!;
  c.replaceLane(lane);
  await c.load(); await c.confirm(disconnected);
  expect(audit().runs).toBe(0);
  const plan = (await c.prepare())!;
  await Promise.all([c.confirm(plan), c.confirm(plan)]);
  expect(audit().runs).toBe(1);
});

test('fresh protection reduces the approved set without changing settings or issuing individual writes', async () => {
  const { controller: c, protectedIDs, audit } = await fixture();
  const plan = (await c.prepare())!;
  expect(plan.count).toBe(2);
  protectedIDs.add('expired-b');
  await c.confirm(plan);
  expect(c.snapshot().results.map(r => r.status)).toEqual(['completed', 'skipped']);
  expect(audit().requests.filter((r: { method: string }) => r.method !== 'GET').map((r: { path: string }) => r.path))
    .toEqual(['/api/session/retention/preview', '/api/session/retention/run']);
  await c.scan();
  expect(c.snapshot().count).toBe(0);
});

test('concurrent settings edits cannot combine an enablement with an unrelated switch to permanent deletion', async () => {
  const { controller: c, client, audit } = await fixture();
  const peer = client(); await peer.load();
  const old = c.snapshot().preferences;
  const plan = (await c.prepare())!;
  await peer.save({ ...old, autoDeleteEnabled: true });
  await c.save({ ...old, sessionRetentionAction: 'delete' });
  expect(c.snapshot()).toMatchObject({ ready: false, error: 'save' });
  await c.confirm(plan);
  await c.load();
  expect(c.snapshot().preferences).toEqual({ ...old, autoDeleteEnabled: true });
  expect(audit().settingsWrites).toBe(1);
  expect(audit().runs).toBe(0);
});

test('only a failed item can be retried, with a fresh narrowed preview', async () => {
  const { controller: c, mode } = await fixture();
  mode('fail-one');
  await c.confirm((await c.prepare())!);
  const failed = c.snapshot().results[0]!;
  expect(failed.status).toBe('failed');
  mode('normal');
  const plan = (await c.prepare(failed))!;
  expect(plan.count).toBe(1);
  await c.confirm(plan);
  expect(c.snapshot().results).toMatchObject([{ id: failed.id, status: 'completed' }]);
});

test('unavailable or partial authority invalidates counts and expires previous confirmations', async () => {
  const { controller: c, mode, audit } = await fixture();
  const plan = (await c.prepare())!;
  mode('partial');
  await c.scan();
  expect(c.snapshot()).toMatchObject({ count: null, error: 'catalog' });
  await c.confirm(plan);
  expect(audit().runs).toBe(0);
  mode('expired');
  await c.confirm((await c.prepare())!);
  expect(c.snapshot()).toMatchObject({ ready: false, count: null, error: 'admission' });
});

test('a lost reply is reconciled by reading status after reopening, without replay', async () => {
  const { controller: c, client, mode, audit } = await fixture();
  mode('lost');
  const plan = (await c.prepare())!;
  await c.confirm(plan); await c.confirm(plan);
  expect(c.snapshot().error).toBe('admission');
  const reopened = client(); await reopened.load();
  expect(reopened.snapshot().results.map(r => r.status)).toEqual(['completed','completed']);
  expect(audit().runs).toBe(1);
});

test('foreground lease renewal protects the same visible session again without a navigation change', async () => {
  const { audit, lane } = await fixture();
  const protection = createRetentionProtection(), visible = new Set(['viewed']);
  try {
    protection.update(lane, visible);
    await expect.poll(() => audit().requests.length).toBe(3);
    protection.update(null, new Set());
    const renewed = { ...lane };
    protection.update(renewed, visible);
    await expect.poll(() => audit().requests.length).toBe(4);
    protection.update(renewed, new Set());
    await expect.poll(() => audit().requests.length).toBe(5);
    const leases = audit().requests.slice(2).map((r: { body: { ownerID: string; protectedIDs: string[] } }) => r.body);
    expect(leases[0]).toEqual(leases[1]);
    expect(leases[1].protectedIDs).toEqual(['viewed']);
    expect(leases[2]).toEqual({ ...leases[1], protectedIDs: [] });
  } finally { protection.dispose(); }
});

test('each window registers a separate lease and sends an empty list on release', async () => {
  const { audit, lane } = await fixture();
  const a = createRetentionProtection(), b = createRetentionProtection();
  const ids = new Set(['viewed']);
  try {
    a.update(lane, ids); a.update(lane, ids); b.update(lane, ids);
    await expect.poll(() => audit().requests.length).toBe(4);
    a.update(lane, new Set()); b.dispose();
    await expect.poll(() => audit().requests.length).toBe(6);
    const leases = audit().requests.slice(2).map((r: { body: { ownerID: string; protectedIDs: string[] } }) => r.body);
    expect(leases[0].ownerID).not.toBe(leases[1].ownerID);
    expect(leases.map((body: { protectedIDs: string[] }) => body.protectedIDs)).toEqual([['viewed'],['viewed'],[],[]]);
  } finally { a.dispose(); b.dispose(); }
});
