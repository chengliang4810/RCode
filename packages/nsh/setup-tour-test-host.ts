import { speechDefaults } from './settings-voice-schema';

export const setupTourTestScope = { hostID: 'setup-tour-fixture', lease: 'synthetic-in-memory-tour-lease' } as const;
type ObjectValue = Record<string, unknown>;
const object = (value: unknown): ObjectValue => { if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error('strict-host-object'); return value as ObjectValue; };
const exact = (value: ObjectValue, keys: string[]) => { if (Object.keys(value).sort().join('|') !== keys.sort().join('|')) throw new Error('strict-host-keys'); };
const clone = <T>(value: T): T => JSON.parse(JSON.stringify(value)) as T;

/** Test-only in-memory Host. No FS, network, installation, microphone, timers,
 * native engine, wildcard success or mutable production configuration. */
export function createSetupTourTestHost(options: {
  directory?: string; entries?: Array<{ spec: string; parsedKind: string; file?: boolean }>;
  allowedVoice?: boolean; config?: ObjectValue;
  failListAfterWrite?: number; failWrites?: readonly string[]; uncertainWrites?: readonly string[];
  missingAfterAck?: boolean; voiceReadFailureAfterWrite?: number; partialProviders?: boolean; voiceConfigured?: boolean;
} = {}) {
  const directory = options.directory ?? '/fixture/tour', suffix = `?directory=${encodeURIComponent(directory)}`, entries = clone(options.entries ?? []);
  let config: ObjectValue = clone(options.config ?? {}), voice = { ...speechDefaults, configured: options.voiceConfigured ?? false }, listFailures = 0, voiceFailures = 0;
  const requests: Array<{ path: string; method: string; body?: unknown }> = [], rejected: string[] = [], writes: string[] = [];
  const fail = (code: string): never => { rejected.push(code); throw new Error(code); };
  function call(name: string, input: unknown): unknown {
    try {
      if (name !== 'runtime.request') return fail('strict-host-native');
      const request = object(input), method = request.method;
      exact(request, method === 'GET' ? ['path', 'method', 'expectedHost'] : ['path', 'method', 'body', 'expectedHost']);
      const expectedHost = object(request.expectedHost); exact(expectedHost, ['hostID', 'lease']);
      if (expectedHost.hostID !== setupTourTestScope.hostID || expectedHost.lease !== setupTourTestScope.lease) return fail('strict-host-scope');
      if (typeof request.path !== 'string' || !['GET', 'POST', 'PUT'].includes(String(method))) return fail('strict-host-wire');
      const path = request.path;
      if (method === 'GET' && path === '/api/config/catalog/providers' + suffix) { requests.push({ path, method }); return { status: 200, body: { schemaVersion: 1, partial: !!options.partialProviders, providers: [{ id: 'openai', models: { model: {} } }] } }; }
      if (method === 'GET' && path === '/api/voice/settings') { requests.push({ path, method }); return voiceFailures > 0 ? (voiceFailures--, { status: 503, body: {} }) : { status: 200, body: clone(voice) }; }
      if (method === 'PUT' && path === '/api/voice/settings' && options.allowedVoice) {
        const body = object(request.body), allowed = new Set(['sttProvider', 'dictationEnabled', 'apiKey', 'asrResourceId', 'asrContext']);
        if (!Object.keys(body).length || Object.keys(body).some(k => !allowed.has(k))) return fail('strict-host-voice-keys');
        for (const [k, v] of Object.entries(body)) if (typeof v !== typeof speechDefaults[k as keyof typeof speechDefaults]) return fail('strict-host-voice-type');
        if ('apiKey' in body && body.apiKey !== 'synthetic-tour-key') return fail('strict-host-voice-secret');
        requests.push({ path, method, body: { ...clone(body), ...('apiKey' in body ? { apiKey: '[synthetic]' } : {}) } });
        const { apiKey: _secret, ...publicPatch } = body;
        voice = { ...voice, ...publicPatch, ...('apiKey' in body ? { configured: true } : {}), apiKey: '' };
        writes.push('voice'); voiceFailures += options.voiceReadFailureAfterWrite ?? 0;
        return { status: 200, body: clone(voice) };
      }
      return fail('strict-host-route');
    } catch (error) { if (error instanceof Error && error.message.startsWith('strict-host-') && !rejected.includes(error.message)) rejected.push(error.message); throw error; }
  }
  return { call, audit: () => clone({ requests, rejected, writes, config, voice, entries }) };
}
