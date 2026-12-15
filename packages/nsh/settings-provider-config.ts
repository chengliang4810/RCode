import { record, text, type Row } from './model';
import { customProviderProtocols, resolveCustomProviderURL } from './shared/contracts/custom-provider-protocol';
import type { ModelDraft } from './settings-model-draft';

export const providerJSONLimit = 1024 * 1024;

function check(condition: unknown): asserts condition {
  if (!condition) throw new Error('Invalid provider configuration');
}

function limit(value: unknown) {
  if (value == null || value === 0) return '';
  check(typeof value === 'number' && Number.isSafeInteger(value) && value > 0);
  return String(value);
}

function modelDraft(row: Row): ModelDraft {
  const id = text(row.id).trim(), name = text(row.name).trim();
  check(id && id.length <= 512 && !/[\s#\0]/.test(id) && !['__proto__', 'constructor', 'prototype'].includes(id));
  check(name.length <= 1024 && (row.tools === undefined || typeof row.tools === 'boolean'));
  const context = limit(row.contextWindow), output = limit(row.maxOutput);
  check(!context || !output || Number(output) <= Number(context));
  const inputs = row.inputTypes;
  check(inputs === undefined || (Array.isArray(inputs) && inputs.every(i => typeof i === 'string')));
  const vision = Array.isArray(inputs) && inputs.includes('image'), tools = row.tools !== false;
  return { id, name, context, output, vision, tools, overrides: {
    ...(context || row.contextWindow === null ? { context } : {}),
    ...(output || row.maxOutput === null ? { output } : {}),
    vision, tools,
  } };
}

function connection(row: Row, models: ModelDraft[]) {
  const providerName = text(row.name).trim(), baseURL = text(row.baseUrl).trim();
  const protocol = row.protocol === 'openai-chat' || row.protocol === undefined ? 'openai-completions' : text(row.protocol);
  check(providerName && typeof row.baseUrl === 'string' && (baseURL ? resolveCustomProviderURL(baseURL, protocol) : customProviderProtocols.some(p => p.package === protocol)));
  check(new Set(models.map(m => m.id)).size === models.length);
  const logo = text(row.logo);
  check(!logo || /^[a-zA-Z0-9._-]{1,64}$/.test(logo));
  check(row.apiKey === undefined || typeof row.apiKey === 'string');
  return { providerName, baseURL, protocol, models, logo, apiKey: text(row.apiKey).trim() };
}

export function importProviderJSON(source: string) {
  check(source.length <= providerJSONLimit && new TextEncoder().encode(source).length <= providerJSONLimit);
  const row = record(JSON.parse(source.replace(/^\uFEFF/, '')));
  check(Array.isArray(row.models));
  return connection(row, row.models.map(item => modelDraft(record(item))));
}

function portable(row: Row) {
  const models = Object.entries(record(row.models)).map(([id, value]) => {
    const item = record(value), caps = record(item.capabilities), limits = record(item.limit);
    return { id, name: text(item.name), contextWindow: limits.context ?? 0, maxOutput: limits.output ?? 0,
      inputTypes: caps.input, tools: caps.tools, reasoningLevels: item.variants };
  });
  return { name: row.name, logo: row.logo, protocol: row.package === 'openai-completions' ? 'openai-chat' : row.package,
    baseUrl: row.baseURL, models };
}

export function editProviderConfig(row: Row, id: string) {
  check(row.id === id && typeof row.revision === 'string' && typeof row.hasKey === 'boolean');
  const data = portable(row);
  return { ...connection(data, data.models.map(modelDraft)), revision: row.revision, hasKey: row.hasKey };
}

export function exportProviderJSON(row: Row, id: string) {
  check(row.id === id && typeof row.apiKey === 'string' && (!row.hasKey || !!row.apiKey));
  const result = JSON.stringify({ ...portable(row), apiKey: row.apiKey }, null, 2);
  importProviderJSON(result);
  return result;
}
