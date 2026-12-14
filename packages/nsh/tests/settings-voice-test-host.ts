import { speechDefaults, type SpeechSettings } from '../settings-voice-schema';
import type { VoiceTestAsrAdapter, VoiceTestAsrSession } from '../settings-voice-test-core';

export function deferred<T>() {
  let resolve!: (value: T) => void, reject!: (error: Error) => void;
  const promise = new Promise<T>((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
}

/** Strict synthetic provider/audio. No synthesis, recording, sockets, credentials or settings writes. */
export function createVoiceTestHost(overrides: Partial<SpeechSettings> = {}) {
  const settings = { ...speechDefaults, ...overrides };
  const failures = new Map<string, number>();
  const asrCalls: string[] = [];
  let asrStartGate: ReturnType<typeof deferred<void>> | null = null;
  let final = deferred<{ text: string }>();
  let partial: ((text: string) => void) | null = null;
  let observedProvider: SpeechSettings['sttProvider'] | null = null;
  let returnedProvider: SpeechSettings['sttProvider'] | null = null;
  const exact = (input: object, expected: string) => {
    if (Object.keys(input).sort().join(',') !== expected) throw new Error('Unexpected voice-test fixture payload');
  };
  const asr: VoiceTestAsrAdapter = {
    supports: provider => ['local', 'openai-compatible', 'volcengine'].includes(provider),
    cancelStart: async input => { exact(input, 'owner,revision'); asrCalls.push('cancel-start'); },
    async start(input) {
      exact(input, 'owner,partial,provider,revision');
      if (!input.owner || !Number.isInteger(input.revision) || input.revision < 1 || input.provider !== settings.sttProvider) throw new Error('Unexpected synthetic ASR provider');
      asrCalls.push('start'); observedProvider = input.provider; partial = input.partial;
      if (asrStartGate) await asrStartGate.promise;
      const session: VoiceTestAsrSession = { provider: returnedProvider ?? settings.sttProvider,
        finish: () => { asrCalls.push('finish'); return final.promise; },
        cancel: async () => { asrCalls.push('cancel'); if (failures.get('asr.cancel')) { failures.set('asr.cancel', failures.get('asr.cancel')! - 1); throw new Error('Synthetic cleanup failure'); } },
      };
      return session;
    },
  };
  return { settings, asr, asrCalls, provider: () => observedProvider,
    holdAsrStart: () => { asrStartGate = deferred<void>(); return asrStartGate; },
    returnAsrProvider: (provider: SpeechSettings['sttProvider']) => { returnedProvider = provider; },
    failNext: (name: string) => { failures.set(name, (failures.get(name) ?? 0) + 1); },
    emitPartial: (text: string) => partial?.(text),
    final: (text: string) => final.resolve({ text }),
    failFinal: () => final.reject(new Error('synthetic-private-ASR-error')),
    retryFinal: () => { final = deferred<{ text: string }>(); },
  };
}
