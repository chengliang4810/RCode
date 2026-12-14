import { describe, expect, test, vi } from 'vitest';
import type { SpeechSettings } from './settings-voice-schema';
import { createSettingsVoiceTestController } from './settings-voice-test-core';
import { createVoiceTestHost, deferred } from './tests/settings-voice-test-host';

const flush = async () => { for (let index = 0; index < 100; index++) await Promise.resolve(); };
function setup(overrides: Partial<SpeechSettings> = {}) {
  const host = createVoiceTestHost(overrides);
  let current = true, dirty = false, revision = 1;
  const confirm = vi.fn(async () => ({ settings: { ...host.settings }, draftRevision: revision }));
  const changed = vi.fn();
  const controller = createSettingsVoiceTestController({ owner: 'settings-test', current: () => current, dirty: () => dirty,
    draftRevision: () => revision, disabled: () => false, allowed: () => true, asr: host.asr,
    confirm, changed });
  controller.activate(true);
  return { host, controller, confirm, changed,
    change: () => { dirty = true; revision++; controller.activate(true); },
    switchHost: () => { current = false; controller.activate(true); },
  };
}
describe('configured-provider ASR test, not system Speech success', () => {
  test.each(['local', 'openai-compatible', 'volcengine'] as const)('%s records partials, waits for an authoritative final and releases capture', async sttProvider => {
    const h = setup({ sttProvider, configured: true });
    await h.controller.openAsr(); expect(h.controller.snapshot()).toMatchObject({ asrOpen: true, asr: 'idle', asrProvider: sttProvider });
    await h.controller.startAsr(); expect(h.host.provider()).toBe(sttProvider);
    h.host.emitPartial('Synthetic partial'); expect(h.controller.snapshot().partial).toBe('Synthetic partial');
    const finishing = h.controller.finishAsr(); await flush(); expect(h.controller.snapshot().asr).toBe('processing');
    h.host.final('Synthetic final'); await finishing;
    expect(h.controller.snapshot()).toMatchObject({ asr: 'finished', partial: '', transcript: 'Synthetic final' });
    expect(h.host.asrCalls).toEqual(['start', 'finish', 'cancel']);
    expect(h.confirm.mock.calls).toEqual([['asr'], ['asr']]);
  });
  test('without a configured-provider capture bridge, the dialog reports unsupported and does not substitute NSH Speech', async () => {
    const confirm = vi.fn(async () => ({ settings: createVoiceTestHost({ sttProvider: 'volcengine', configured: true }).settings, draftRevision: 1 }));
    const c = createSettingsVoiceTestController({ owner: 'settings-asr', current: () => true, dirty: () => false, draftRevision: () => 1, disabled: () => false, allowed: () => true,
      confirm, asr: null, changed: () => {} });
    c.activate(true); await c.openAsr(); await c.startAsr();
    expect(c.snapshot()).toMatchObject({ asrOpen: true, asr: 'unsupported', transcript: '' });
  });
  test('an unconfigured Volcengine snapshot cannot start recognition', async () => {
    const h = setup({ sttProvider: 'volcengine', configured: false });
    await h.controller.openAsr(); await h.controller.startAsr();
    expect(h.controller.snapshot()).toMatchObject({ asrError: 'not-configured', asrOpen: false });
    expect(h.host.asrCalls).toEqual([]);
  });
  test('a terminal failure retains the same session for explicit retry, never partial-as-final success', async () => {
    const h = setup(); await h.controller.openAsr(); await h.controller.startAsr(); h.host.emitPartial('Only partial');
    const finishing = h.controller.finishAsr(); h.host.failFinal(); await finishing;
    expect(h.controller.snapshot()).toMatchObject({ asr: 'failed', asrError: 'asr-failed', transcript: '' });
    h.host.retryFinal(); const retry = h.controller.retryAsr(); h.host.final('Retried final'); await retry;
    expect(h.controller.snapshot()).toMatchObject({ asr: 'finished', transcript: 'Retried final', asrError: null });
    expect(h.host.asrCalls).toEqual(['start', 'finish', 'finish', 'cancel']);
  });
  test('silence is an authoritative empty final, not an upload failure', async () => {
    const h = setup(); await h.controller.openAsr(); await h.controller.startAsr();
    const finishing = h.controller.finishAsr(); h.host.final(''); await finishing;
    expect(h.controller.snapshot()).toMatchObject({ asr: 'finished', asrError: null, transcript: '' });
  });
  test.each(['cancel', 'background', 'host', 'dirty', 'dispose'] as const)('%s clears recording/final results and retires the captured provider', async reason => {
    const h = setup(); await h.controller.openAsr(); await h.controller.startAsr();
    const finishing = h.controller.finishAsr();
    if (reason === 'cancel') await h.controller.closeAsr();
    if (reason === 'background') h.controller.activate(false);
    if (reason === 'host') h.switchHost();
    if (reason === 'dirty') h.change();
    if (reason === 'dispose') await h.controller.dispose();
    await flush(); h.host.emitPartial('Late private partial'); h.host.final('Late private final'); await finishing;
    expect(h.controller.snapshot().transcript).toBe(''); expect(h.controller.snapshot().partial).toBe('');
    expect(h.host.asrCalls).toContain('cancel');
  });
  test('a late capture acquisition after closing is cancelled, and cannot reopen the test', async () => {
    const h = setup(); const gate = h.host.holdAsrStart(); await h.controller.openAsr();
    const recording = h.controller.startAsr(); await flush(); const closing = h.controller.closeAsr(); await flush();
    expect(h.host.asrCalls).toEqual(['start', 'cancel-start']);
    gate.resolve(); await closing; await recording;
    expect(h.host.asrCalls).toEqual(['start', 'cancel-start', 'cancel']); expect(h.controller.snapshot()).toMatchObject({ asrOpen: false, asr: 'closed', transcript: '' });
  });
  test('a cleanup failure after the final result retries cleanup only, never another transcription', async () => {
    const h = setup(); await h.controller.openAsr(); await h.controller.startAsr();
    h.host.failNext('asr.cancel'); const finishing = h.controller.finishAsr(); h.host.final('Confirmed final'); await finishing;
    expect(h.controller.snapshot()).toMatchObject({ asr: 'failed', asrError: 'cleanup-failed', transcript: '' });
    await h.controller.retryAsr();
    expect(h.controller.snapshot()).toMatchObject({ asr: 'finished', asrError: null, transcript: 'Confirmed final' });
    expect(h.host.asrCalls).toEqual(['start', 'finish', 'cancel', 'cancel']);
  });
  test('a mismatched adapter provider fails closed and cancels instead of accepting a transcript', async () => {
    const h = setup({ sttProvider: 'volcengine', configured: true }); h.host.returnAsrProvider('local');
    await h.controller.openAsr(); await h.controller.startAsr();
    expect(h.controller.snapshot()).toMatchObject({ asr: 'failed', asrError: 'asr-failed', transcript: '' });
    expect(h.host.asrCalls).toEqual(['start', 'cancel']);
  });
  test('a quick close/reopen waits for the previous pending capture to be cancelled before showing a fresh test', async () => {
    const h = setup(); const gate = h.host.holdAsrStart(); await h.controller.openAsr();
    const recording = h.controller.startAsr(); await flush();
    const closing = h.controller.closeAsr(), reopening = h.controller.openAsr(); await flush();
    expect(h.host.asrCalls).toEqual(['start', 'cancel-start']);
    gate.resolve(); await Promise.all([recording, closing, reopening]);
    expect(h.controller.snapshot()).toMatchObject({ asrOpen: true, asr: 'idle', partial: '', transcript: '' });
    expect(h.host.asrCalls).toEqual(['start', 'cancel-start', 'cancel']);
  });
  test('a delayed close from the old native presentation cannot dismiss a reopened dialog', async () => {
    const h = setup(); await h.controller.openAsr(); const old = h.controller.snapshot().asrRevision;
    await h.controller.closeAsr(old); await h.controller.openAsr();
    const next = h.controller.snapshot().asrRevision;
    expect(next).not.toBe(old); await h.controller.closeAsr(old);
    expect(h.controller.snapshot()).toMatchObject({ asrOpen: true, asrRevision: next });
  });
});
