import { expect, it } from 'vitest';
import { editProviderConfig, exportProviderJSON, importProviderJSON, providerJSONLimit } from './settings-provider-config';

const row = { id: 'fixture', name: 'Example', baseURL: 'https://example.com', logo: 'openai',
  package: 'openai-completions', hasKey: true, revision: 'rev', models: {
    coder: { name: 'Coder', limit: { context: 8000, output: 1000 }, capabilities: { input: ['text', 'image'], tools: false } },
  } };

it('keeps credentials out of edits and includes them in explicit portable exports', () => {
  expect(editProviderConfig(row, row.id).apiKey).toBe('');
  const apiKey = crypto.randomUUID();
  const source = exportProviderJSON({ ...row, apiKey }, row.id);
  expect(JSON.parse(source).protocol).toBe('openai-chat');
  const draft = importProviderJSON(source);
  expect(draft.apiKey === apiKey).toBe(true);
  expect(draft).not.toHaveProperty('id');
  expect(draft.models[0]).toMatchObject({ id: 'coder', vision: true, tools: false, output: '1000' });
  expect(() => exportProviderJSON(row, row.id)).toThrow();
});

it('imports V1 model IDs into a new draft and rejects duplicate models or oversized input', () => {
  const config = { id: 'old', name: 'Example', protocol: 'openai-responses', baseUrl: row.baseURL, models: [{ id: 'coder' }] };
  expect(importProviderJSON(JSON.stringify(config))).not.toHaveProperty('id');
  expect(() => importProviderJSON(JSON.stringify({ ...config, models: [...config.models, ...config.models] }))).toThrow();
  expect(() => importProviderJSON(' '.repeat(providerJSONLimit) + JSON.stringify(config))).toThrow();
});
