import { cleanup, effect, lifecycle, signal, untracked } from 'nsh';
import type { SpeechSettings as HostSpeechSettings } from './settings-voice-schema';
import { record } from './model';
import { createReadSWR } from './read-swr';
import { sameRuntimeScope, type RuntimeScope } from './runtime-scope';
async function retrySpeechSettingsRead<T>(read: () => Promise<T>, current: () => boolean): Promise<T> {
  try { return await read(); } catch (failure) {
    if (!current()) throw failure;
    await new Promise<void>(resolve => setTimeout(resolve, 400));
    if (!current()) throw failure;
    return read();
  }
}
import { captureHostOperation, resolveActiveHostRuntime } from './state';

type VoiceSettings = {
  scope: RuntimeScope;
  dictation?: HostSpeechSettings['sttProvider'] | null;
  dictationConfigured?: boolean;
};
// Windows bound to different Hosts are alive at once, so confirmed settings and reads are kept per Host.
const snapshot = signal<readonly VoiceSettings[] | undefined>(undefined), revision = signal(0);
const reads = new Map<string, ReturnType<typeof createReadSWR>>();
const read = {
  load(work: (current: () => boolean) => Promise<boolean>, force: boolean, scope: RuntimeScope) {
    // Resolved while the caller's window context is still active; an async continuation has none.
    const key = JSON.stringify([scope.hostID, scope.lease]);
    let owner = reads.get(key);
    if (!owner) reads.set(key, owner = createReadSWR(() => key));
    return owner.load(work, force);
  },
  invalidate() { for (const owner of reads.values()) owner.invalidate(); },
};
let recognitionOwner = 0;

export const nextVoiceRecognitionOwner = () => ++recognitionOwner;
export function invalidateNativeVoiceSettings() { read.invalidate(); revision.set(revision() + 1); }

/** Read the public dictation settings without preparing native audio. */
export function observeNativeVoiceSettings(scope: () => RuntimeScope | null | undefined) {
  const runtime = resolveActiveHostRuntime();
  const retry = signal(0);
  let timer: ReturnType<typeof setTimeout> | undefined;
  let generation = 0, lastRetry = 0, failures = 0;
  cleanup(() => { generation++; clearTimeout(timer); });
  const currentSnapshot = () => { const exp = scope(), all = snapshot(); return exp ? all?.find(val => sameRuntimeScope(exp, val.scope)) : undefined; };
  effect(() => {
    const expected = scope(), requestedRevision = revision(), attempt = ++generation;
    const active = typeof lifecycle !== 'function' || lifecycle() === 'active';
    const tick = retry();
    clearTimeout(timer);
    if (!active || tick === lastRetry) failures = 0;
    lastRetry = tick;
    if (!active) return;
    if (!expected) return;
    const operation = runtime ? runtime.captureHostOperation() : captureHostOperation();
    if (!operation.current() || !sameRuntimeScope(operation.scope, expected)) return;
    untracked(() => {
      void read.load(async current => {
        // Multiple changes can share the same queued SWR read.
        const readingRevision = revision();
        const valid = () => current() && operation.current() && revision() === readingRevision;
        if (!valid()) return false;
        const data = record(await retrySpeechSettingsRead(() => operation.request('/api/voice/settings'), valid));
        if (!valid()) return false;
        const cached = snapshot()?.find(val => sameRuntimeScope(val.scope, expected));
        const p = data.sttProvider, dictation = typeof data.dictationEnabled === 'boolean' && (p === 'local' || p === 'volcengine' || p === 'openai-compatible') ? (data.dictationEnabled ? p : null) : undefined;
        if (dictation === undefined) throw new Error('invalid_voice_settings');
        const dictationConfigured =
          !dictation
              ? undefined
              : dictation === 'volcengine'
                ? (typeof data.configured === 'boolean' ? data.configured : undefined)
                : dictation === 'openai-compatible'
                  ? (typeof data.sttServerUrl === 'string' ? data.sttServerUrl.trim().length > 0 : undefined)
                  : true;
        const next: VoiceSettings = {
          scope: expected,
          dictation,
          dictationConfigured,
        };
        if (
          !cached ||
          cached.dictation !== next.dictation ||
          cached.dictationConfigured !== next.dictationConfigured
        ) {
          snapshot.set([next, ...(snapshot() ?? []).filter(val => val.scope.hostID !== expected.hostID)]);
        }
        return true;
      }, false, expected).catch(() => {
        if (attempt !== generation || revision() !== requestedRevision || !operation.current()) return;
        const delay = [1500, 5000][failures++];
        if (delay === undefined) return;
        timer = setTimeout(() => {
          if (attempt === generation && operation.current()) retry.set(attempt);
        }, delay);
      });
    });
  });
  return currentSnapshot;
}
