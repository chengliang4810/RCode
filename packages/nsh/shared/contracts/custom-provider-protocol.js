export const customProviderProtocols = [
  { label: 'OpenAI Chat Completions', package: 'openai-completions', version: 'v1', path: '/chat/completions' },
  { label: 'OpenAI Responses', package: 'openai-responses', version: 'v1', path: '/responses' },
  { label: 'Anthropic Messages', package: 'anthropic-messages', version: 'v1', path: '/messages' },
];

export function resolveCustomProviderURL(value, pkg) {
  const protocol = customProviderProtocols.find((entry) => entry.package === pkg);
  if (!protocol || typeof value !== 'string') return null;
  const exact = value.endsWith('#');
  const raw = exact ? value.slice(0, -1) : value;
  if (!/^https?:\/\/[^/?#]/i.test(raw) || /[#\\\s]/.test(raw)) return null;
  for (const char of raw) {
    const code = char.charCodeAt(0);
    if (code < 32 || (code >= 127 && code <= 159)) return null;
  }
  try {
    const url = new URL(raw);
    if (!['https:', 'http:'].includes(url.protocol) || !url.hostname || url.username || url.password) return null;
  } catch {
    return null;
  }
  if (exact) return { baseURL: value, requestURL: raw, modelsURL: null, inferredVersion: false };
  const index = raw.indexOf('?');
  let path = (index < 0 ? raw : raw.slice(0, index)).replace(/\/+$/, '');
  const query = index < 0 ? '' : raw.slice(index);
  const hostStart = path.indexOf('://') + 3;
  const resource = path.slice(hostStart);
  const endpoint = resource.endsWith('/models') ? '/models' : customProviderProtocols.find(entry => resource.endsWith(entry.path))?.path;
  if (endpoint) {
    if (endpoint !== '/models' && endpoint !== protocol.path) return null;
    path = path.slice(0, -endpoint.length).replace(/\/+$/, '');
  }
  const inferredVersion = !path.slice(hostStart).endsWith('/v1');
  const base = inferredVersion ? path + '/v1' : path;
  return {
    baseURL: endpoint ? base + query : value,
    requestURL: base + protocol.path + query,
    modelsURL: base + '/models' + query,
    inferredVersion,
  };
}
