import { describe, expect, it } from 'vitest';
import { speechDefaults } from './settings-voice-schema';
import { createSetupTour, setupTourSteps } from './setup-tour-core';
import { createSetupTourDoubao } from './setup-tour-voice';
import { createSetupTourTestHost, setupTourTestScope } from './setup-tour-test-host';
import type { SettingsRequest } from './settings-protocol';

function fixture(options: Parameters<typeof createSetupTourTestHost>[0] = {}) {
  const host = createSetupTourTestHost(options);
  const send: SettingsRequest = async (path, method = 'GET', body) => {
    const result = host.call('runtime.request', { path, method, expectedHost: setupTourTestScope, ...(body === undefined ? {} : { body }) }) as { status: number; body: unknown };
    if (result.status >= 300) throw Object.assign(new Error('scripted-http-failure'), { status: result.status });
    return result.body;
  };
  let current = true;
  const moves: string[] = [], closes: string[] = [];
  const tour = createSetupTour({ send, directory: options.directory ?? '/fixture/tour', current: () => current, onMove: step => moves.push(step), onClose: () => closes.push('closed') });
  tour.activate(true);
  return { host, send, tour, moves, closes, retire: () => { current = false; } };
}

describe('native Tour production controller (in-memory dependencies only)', () => {
  it('keeps the current two-step native order and every later action read-only', async () => {
    const { tour, host, moves, closes } = fixture();
    expect(setupTourSteps).toEqual(['models', 'voice']);
    await tour.refresh();
    expect(host.audit().requests).toEqual([]);
    for (let index = 0; index < 2; index++) tour.later();
    expect(moves).toEqual(['voice']); expect(closes).toEqual(['closed']);
    expect(host.audit().writes).toEqual([]);
  });

  it('other-provider verification refuses partial catalog despite models being present', async () => {
    const { tour, host } = fixture({ partialProviders: true }); await tour.proceed();
    expect(tour.snapshot()).toMatchObject({ step: 'models', error: 'tour.noModels' }); expect(host.audit().writes).toEqual([]);
    const good = fixture(); await good.tour.proceed(); expect(good.tour.snapshot().step).toBe('voice'); expect(good.host.audit().writes).toEqual([]);
  });

  it('only explicit covered detail callbacks close voice, fenced to their original Host', () => {
    const { tour, host, closes } = fixture(); tour.move('voice'); tour.activate(false);
    tour.completeVoice(); tour.completeVoice(); expect(closes).toEqual(['closed']); expect(host.audit().requests).toEqual([]);
    const retired = fixture(); retired.tour.move('voice'); retired.tour.activate(false); retired.retire(); retired.tour.completeVoice(); expect(retired.tour.snapshot().closed).toBe(false);
  });

  it('inactive and retired controllers cannot write or navigate', async () => {
    const { tour, host, retire, moves } = fixture(); tour.activate(false);
    await tour.proceed(); tour.later(); expect(moves).toEqual([]);
    tour.activate(true); retire(); await tour.refresh(); await tour.proceed(); tour.move('voice'); expect(host.audit().requests).toEqual([]);
  });

  it('later/close remain available during a pending initial GET; old reads cannot change the next step', async () => {
    let release!: (value: unknown) => void;
    const response = new Promise<unknown>(resolve => { release = resolve; });
    const tour = createSetupTour({ current: () => true, send: () => response }); tour.activate(true); tour.move('voice');
    const read = tour.refresh(); expect(tour.snapshot()).toMatchObject({ loading: true, busy: false });
    tour.move('models'); expect(tour.snapshot().step).toBe('models');
    release({}); await read;
    expect(tour.snapshot().loading).toBe(false);
    tour.close(); expect(tour.snapshot().closed).toBe(true);
  });

  it('coalesces the same visible read without preventing a fresh read on a new step', async () => {
    const f = fixture(); let release!: () => void, calls = 0;
    const wait = new Promise<void>(resolve => { release = resolve; });
    const tour = createSetupTour({ current: () => true, directory: '/fixture/tour', send: async (...args) => { calls++; await wait; return f.send(...args); } }); tour.activate(true); tour.move('voice');
    const first = tour.refresh(), duplicate = tour.refresh(); expect(first).toBe(duplicate); expect(calls).toBe(1);
    tour.move('models'); tour.move('voice'); const voice = tour.refresh(); expect(calls).toBe(2); release(); await Promise.all([first, voice]);
    expect(tour.snapshot().speech?.sttProvider).toBe('local');
  });

  it('pressing the current step does not invalidate its only in-flight initial read', async () => {
    let release!: (value: unknown) => void;
    const tour = createSetupTour({ current: () => true, send: () => new Promise(resolve => { release = resolve; }) }); tour.activate(true); tour.move('voice');
    const read = tour.refresh(); tour.move('voice');
    release({ ...speechDefaults, configured: false }); await read;
    expect(tour.snapshot()).toMatchObject({ step: 'voice', loading: false, error: null });
  });

  it('double submit is single-flight, does not skip the next step', async () => {
    const { tour, host } = fixture(); await Promise.all([tour.proceed(), tour.proceed()]);
    expect(tour.snapshot().step).toBe('voice'); expect(host.audit().writes).toEqual([]);
  });
});

describe('Doubao drafts reuse the production Voice confirmation owner', () => {
  it('a configured Host can save recommendation defaults without replacing or resubmitting its secret', async () => {
    const { send, host } = fixture({ allowedVoice: true, voiceConfigured: true });
    const voice = createSetupTourDoubao({ send, current: () => true, active: () => true, changed: () => {} }); voice.activate(true); await voice.load();
    expect(voice.configured()).toBe(true); expect((await voice.save())?.settings.configured).toBe(true);
    const writes = host.audit().requests.filter(request => request.method === 'PUT'); expect(writes).toHaveLength(1); expect(writes[0].body).not.toHaveProperty('apiKey');
  });
  it('prepares only local defaults on first open and refuses saving an unconfigured empty key', async () => {
    const { send, host } = fixture({ allowedVoice: true });
    const voice = createSetupTourDoubao({ send, current: () => true, active: () => true, changed: () => {} }); voice.activate(true); await voice.load();
    expect(voice.snapshot().changes).toEqual({ sttProvider: 'volcengine', dictationEnabled: true });
    await expect(voice.save()).rejects.toThrow('setup-tour-api-key-required'); expect(host.audit().writes).toEqual([]);
  });

  it('ACK then GET failure retains secret draft and never replays the credential PUT', async () => {
    const { send, host } = fixture({ allowedVoice: true, voiceReadFailureAfterWrite: 1 });
    const voice = createSetupTourDoubao({ send, current: () => true, active: () => true, changed: () => {} }); voice.activate(true); await voice.load();
    voice.update('apiKey', 'synthetic-tour-key'); voice.update('asrContext', 'User context'); await expect(voice.save()).rejects.toThrow();
    expect(voice.snapshot().changes.apiKey).toBe('synthetic-tour-key'); const receipt = await voice.save();
    expect(receipt?.settings.configured).toBe(true); expect(host.audit().writes).toEqual(['voice']); expect(voice.snapshot().changes).toEqual({}); expect(voice.snapshot().data.apiKey).toBe('');
    voice.dispose(); expect(voice.snapshot().data).toEqual({});
  });
});
