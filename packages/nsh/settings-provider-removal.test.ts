import { describe, expect, test } from 'vitest';
import { createProviderRemoval, providerRemovalBlock, readProviderRemovalSnapshot } from './settings-provider-removal';
import type { SettingsRequest } from './settings-protocol';

function fixture(directory?: string) {
  const data = { configured: true, environment: false, runtime: false, current: true,
    configFailures: 0, refreshFailures: 0, malformed: '', configReply: undefined as unknown };
  const calls: { path: string; method: string }[] = [];
  let writes = 0;
  const send: SettingsRequest = async (path, method = 'GET') => {
    calls.push({ path, method });
    const url = new URL(path, 'http://fixture.invalid');
    const present = data.configured || data.environment || data.runtime;
    if (method === 'GET') {
      if (writes && data.refreshFailures > 0) { data.refreshFailures--; throw new Error('fixture read failure'); }
      if (data.malformed === url.pathname) return {};
      if (url.pathname === '/api/provider') return { data: present ? [{ id: 'provider/fixture' }] : [] };
      if (url.pathname === '/api/config/providers/sources') return present ? { 'provider/fixture': { auth: { type: data.environment ? 'env' : 'api' }, files: data.configured ? [{ path: '/fixture/config.json', scope: 'user' }] : [], origin: data.configured ? 'config' : 'runtime' } } : {};
    }
    if (method === 'DELETE' && url.pathname === '/api/config/providers/custom/provider%2Ffixture') {
      writes++;
      expect(url.searchParams.get('scope')).toBe('config');
      expect(url.searchParams.get('directory')).toBe(directory ?? null);
      if (data.configFailures > 0) { data.configFailures--; throw new Error('fixture partial file failure'); }
      if (!data.configReply) data.configured = false;
      return data.configReply ?? { success: true, removed: true, requiresReload: false };
    }
    throw new Error(`Unexpected fixture request: ${method} ${path}`);
  };
  const removal = createProviderRemoval(send, { providerID: 'provider/fixture', directory, current: () => data.current });
  const deletes = () => calls.filter(call => call.method === 'DELETE').map(call => call.path);
  return { data, calls, send, removal, deletes };
}

describe('NSH provider destructive protocol', () => {
  test.each([undefined, '/fixture/project'])('removes configuration atomically and verifies absence (%s)', async directory => {
    const f = fixture(directory);
    const consent = await f.removal.inspect();
    expect(providerRemovalBlock(consent)).toBeNull();
    await f.removal.remove(consent);
    expect(f.deletes()).toEqual([
      `/api/config/providers/custom/provider%2Ffixture?scope=config${directory ? '&directory=%2Ffixture%2Fproject' : ''}`,
    ]);
    expect(f.calls.some(call => call.path.startsWith('/api/credential') || call.path.startsWith('/api/integration') || call.path.includes('reload'))).toBe(false);
    expect((await f.removal.inspect()).present).toBe(false);
  });

  test('inspection/cancel performs only safe metadata reads', async () => {
    const f = fixture(); await f.removal.inspect();
    expect(f.deletes()).toEqual([]); expect(f.removal.started()).toBe(false);
  });

  test('environment sources are blocked even when files and credentials coexist', async () => {
    const f = fixture(); f.data.environment = true;
    const consent = await f.removal.inspect();
    expect(providerRemovalBlock(consent)).toBe('environment');
    await expect(f.removal.remove(consent)).rejects.toMatchObject({ reason: 'environment' });
    expect(f.deletes()).toEqual([]);
  });

  test('rechecks environment after confirmation before the first destructive request', async () => {
    const f = fixture(); const consent = await f.removal.inspect(); f.data.environment = true;
    await expect(f.removal.remove(consent)).rejects.toMatchObject({ reason: 'environment' });
    expect(f.deletes()).toEqual([]);
  });

  test('runtime-only providers cannot be removed with an auth shortcut', async () => {
    const f = fixture(); Object.assign(f.data, { configured: false, runtime: true });
    const consent = await f.removal.inspect();
    expect(providerRemovalBlock(consent)).toBe('unavailable');
    await expect(f.removal.remove(consent)).rejects.toMatchObject({ reason: 'unavailable' });
    expect(f.deletes()).toEqual([]);
  });

  test.each(['/api/provider', '/api/config/providers/sources'])('malformed authority at %s fails closed', async malformed => {
    const f = fixture(); f.data.malformed = malformed;
    await expect(f.removal.inspect()).rejects.toMatchObject({ reason: 'metadata' });
    expect(f.deletes()).toEqual([]);
  });

  test('missing sources, invalid files and unknown scopes are not empty success', async () => {
    const rows = [{}, { fixture: {} }, { fixture: { files: [{ scope: "unknown", path: "models.json" }] } }, { fixture: { files: [{ scope: "user" }] } }];
    for (const row of rows) {
      const send: SettingsRequest = async path => path === '/api/provider' ? { data: [{ id: 'fixture' }] } : row;
      await expect(readProviderRemovalSnapshot(send, 'fixture')).rejects.toThrow();
    }
  });

  test('partial config failure keeps the intent and safely retries after a file error', async () => {
    const f = fixture(); f.data.configFailures = 1;
    const consent = await f.removal.inspect();
    await expect(f.removal.remove(consent)).rejects.toMatchObject({ reason: 'failed' });
    expect(f.deletes()).toHaveLength(1);
    expect(f.removal.started()).toBe(true);
    await f.removal.remove();
    expect(f.deletes().filter(path => path.startsWith('/api/config/providers/custom/'))).toHaveLength(2);
  });

  test('failed verification preserves intent and retries GETs only after all writes have ACKed', async () => {
    const f = fixture(); const consent = await f.removal.inspect(); f.data.refreshFailures = 1;
    await expect(f.removal.remove(consent)).rejects.toMatchObject({ reason: 'metadata' });
    const before = f.deletes();
    await f.removal.remove();
    expect(f.deletes()).toEqual(before);
  });

  test('provider still registered is not success; retry only verifies after the runtime catches up', async () => {
    const f = fixture(); f.data.runtime = true;
    await expect(f.removal.remove(await f.removal.inspect())).rejects.toMatchObject({ reason: 'failed' });
    const before = f.deletes(); f.data.runtime = false;
    await f.removal.remove(); expect(f.deletes()).toEqual(before);
  });

  test('new source files require new consent before the config endpoint can remove them', async () => {
    const f = fixture(); f.data.configured = false;
    const consent = await f.removal.inspect(); f.data.configured = true;
    await expect(f.removal.remove(consent)).rejects.toMatchObject({ reason: 'failed' });
    expect(f.deletes()).toEqual([]);
  });

  test('an environment source introduced after partial failure blocks the retry without more mutations', async () => {
    const f = fixture(); f.data.configFailures = 1;
    await expect(f.removal.remove(await f.removal.inspect())).rejects.toThrow();
    const before = f.deletes(); f.data.environment = true;
    await expect(f.removal.remove()).rejects.toMatchObject({ reason: 'environment' });
    expect(f.deletes()).toEqual(before);
    f.data.environment = false; await f.removal.remove();
  });

  test('Host/page fence blocks late work before any follow-up writes', async () => {
    const f = fixture(); const consent = await f.removal.inspect();
    const send: SettingsRequest = async (path, method, body) => {
      const reply = await f.send(path, method, body);
      if (method === 'DELETE') f.data.current = false;
      return reply;
    };
    const removal = createProviderRemoval(send, { providerID: 'provider/fixture', current: () => f.data.current });
    await expect(removal.remove(consent)).rejects.toMatchObject({ reason: 'stale' });
    expect(f.deletes()).toHaveLength(1);
  });

  test('logical config failure is not checkpointed', async () => {
    const f = fixture(); f.data.configReply = { success: false, removed: true };
    await expect(f.removal.remove(await f.removal.inspect())).rejects.toMatchObject({ reason: 'failed' });
    f.data.configReply = undefined; await f.removal.remove();
    expect(f.deletes().filter(path => path.startsWith('/api/config/providers/custom/'))).toHaveLength(2);
  });
});
