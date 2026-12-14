import { expect, test } from 'vitest';
import { createHost } from './tests/settings-about-host.js';
import { aboutReadResponse, createSettingsAbout } from './settings-about-core';

test('isolated fixture drives production core without a network, credential, update or engine', async () => {
  const host = createHost();
  const expectedHost = host.call('connection.list', {}).runtimeScope;
  const controller = createSettingsAbout({ current: () => true, hostID: 'synthetic-about-host', call: async (name, input) => host.call(name, input), read: async path => aboutReadResponse(host.call('runtime.request', { path, method: 'GET', expectedHost })) });
  await controller.refresh();
  expect(controller.state().client.value?.version).toBe('0.8.1');
  expect(controller.state().host.value?.version).toBe('2.3.0');
  await controller.setDiagnostics(true);
  for (const mode of ['cancelled', 'failed', 'shared']) {
    host.call('about.fixture.scenario', { mode }); await controller.exportDiagnostics();
    expect(controller.state().exportOutcome).toBe(mode);
  }
  host.call('about.fixture.scenario', { mode: 'fail-info' }); await controller.refresh();
  expect(controller.state().host).toMatchObject({ value: { version: '2.3.0' }, status: 'failed' });
  host.call('about.fixture.scenario', { mode: 'missing' }); await controller.refresh();
  expect(controller.state().client.value?.version).toBeNull(); expect(controller.state().host.value?.version).toBeNull();
  const audit = host.call('about.fixture.audit'); expect(audit).toMatchObject({ exports: 3, enabled: true });
  expect(JSON.stringify(audit.safeSnapshot)).not.toMatch(/private|token|message|serverId|guidance|pid|startedAt/);
  expect(() => host.call('runtime.request', { path: '/api/system/info', method: 'POST', expectedHost })).toThrow();
  expect(() => host.call('runtime.request', { path: '/api/config/settings', method: 'GET' })).toThrow();
});

