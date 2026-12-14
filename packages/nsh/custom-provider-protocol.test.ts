import { expect, test } from 'vitest';
import { customProviderProtocols, resolveCustomProviderURL } from './shared/contracts/custom-provider-protocol';

const routes = [
  ['openai-completions', 'chat/completions'],
  ['openai-responses', 'responses'],
  ['anthropic-messages', 'messages'],
] as const;

test.each(routes)('%s distinguishes a v1 hostname from a version path', (id, route) => {
  const base = 'http://v1';
  for (const path of ['', '/', '/v1', '/models', '/' + route]) {
    const input = base + path + '?team=local';
    expect(resolveCustomProviderURL(input, id)).toMatchObject({
      requestURL: base + '/v1/' + route + '?team=local',
      modelsURL: base + '/v1/models?team=local',
    });
    expect(resolveCustomProviderURL(input + '#', id)).toMatchObject({ requestURL: input, modelsURL: null });
  }
});

test('provider settings expose only the native protocols', () => {
  expect(customProviderProtocols.map(item => item.package)).toEqual(routes.map(([id]) => id));
  expect(resolveCustomProviderURL('https://api.example.com', 'google')).toBeNull();
});

test.each(routes)('%s preserves the provider prefix, query and exact marker', (id, route) => {
  for (const suffix of ['', '/', '/v1', '/v1/']) {
    const base = 'https://api.example.com/custom';
    const input = base + suffix + '?version=2';
    expect(resolveCustomProviderURL(input, id)).toMatchObject({
      baseURL: input, requestURL: base + '/v1/' + route + '?version=2', modelsURL: base + '/v1/models?version=2',
    });
  }
  const exact = 'https://api.example.com/custom/%2F/?version=2#';
  expect(resolveCustomProviderURL(exact, id)).toEqual({
    baseURL: exact, requestURL: exact.slice(0, -1), modelsURL: null, inferredVersion: false,
  });
});

test.each(routes)('%s recognizes inference and model-list addresses before submission', (id, route) => {
  const gateway = 'https://api.example.com/team/messages';
  const query = '?version=2&prefix=%2Fv1%2Fmodels';
  for (const suffix of [route, 'models', 'v1/' + route, 'v1/models']) {
    const result = resolveCustomProviderURL(gateway + '/' + suffix + '/' + query, id);
    expect(result).toMatchObject({
      baseURL: gateway + '/v1' + query,
      requestURL: gateway + '/v1/' + route + query,
      modelsURL: gateway + '/v1/models' + query,
    });
    expect(resolveCustomProviderURL(result!.baseURL, id)?.requestURL).toBe(result!.requestURL);
  }
  for (const [other, endpoint] of routes) {
    if (other === id) continue;
    const address = gateway + '/v1/' + endpoint + query;
    expect(resolveCustomProviderURL(address, id)).toBeNull();
    expect(resolveCustomProviderURL(address + '#', id)).toMatchObject({ requestURL: address, modelsURL: null });
  }
});

test.each(['https:example.com', 'http:///example.com', 'https://api.example.com/\u0000#'])('rejects ambiguous model URL %s', input => {
  expect(resolveCustomProviderURL(input, 'openai-responses')).toBeNull();
});

test.each(['file:///tmp/test', 'https://user@example.com', 'https://example.com/#x', 'https://example.com/##', 'https://example.com/ #'])('rejects malformed provider input %s', input => {
  expect(resolveCustomProviderURL(input, 'openai-completions')).toBeNull();
});
