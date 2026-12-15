import { describe, expect, test, vi } from 'vitest';
import { nativeAgentEditor, nativeAgentPatch, nativeCollectionChanges, nativeCollectionDraft, nativeMcpImport } from './settings-collections-core';
import { settingsMutation } from './settings-protocol';

describe('subagent config uses a single stored prompt and model identifier', () => {
  test.each([
    { model: { providerID: 'provider', modelID: 'model' } },
    { system: 'alternate' },
    { variant: 'high' },
    { permission: 'ask' },
    { mode: 'primary' },
    { steps: 0 },
  ])('rejects a malformed definition without restoring a catalog model', async config => {
    await expect(nativeAgentEditor(async () => ({ scope: 'project', source: 'json', config }), { name: 'agent', model: 'p/saved#low' })).rejects.toThrow();
  });
  test('edits only stored fields and preserves the project scope', async () => {
    const config = { prompt: 'Stored prompt', model: 'p/model/id#high' };
    const editor = await nativeAgentEditor(async () => ({ scope: 'project', source: 'json', config }), { name: 'review', model: 'p/other' });
    expect(editor).toEqual({ name: 'review', scope: 'project', ...config });
    const edits = nativeAgentPatch(nativeCollectionChanges({ ...editor, description: 'New description' }, editor, { description: 'New description' }));
    expect(settingsMutation('agents', 'review', { ...edits, scope: editor.scope }, false, '/work tree').body).toEqual({ native: { description: 'New description' }, scope: 'project' });
  });
  test('read failure rejects rather than allowing an empty prompt overwrite', async () => {
    await expect(nativeAgentEditor(async () => { throw new Error('Offline'); }, { name: 'agent' })).rejects.toThrow('Offline');
  });
  test('disabled metadata without catalog model can display its stored string without resubmitting it', async () => {
    const initial = await nativeAgentEditor(async () => ({ scope: 'project', source: 'json', config: { disabled: true, model: 'p/m#stored', prompt: 'Stored disabled prompt', steps: 8, loadProjectAgents: true, hidden: true } }), { name: 'disabled', disabled: true, scope: 'project' }, '/workspace');
    expect(initial.model).toBe('p/m#stored'); expect(initial.steps).toBe(8); expect(initial.loadProjectAgents).toBe(true); expect(initial.hidden).toBe(true);
    expect(nativeAgentPatch(nativeCollectionChanges({ ...initial, disabled: false }, initial, { disabled: false }))).toEqual({ disabled: false });
  });
  test('reverting a field omits it; explicit clear is null, not a guessed catalog replacement', () => {
    const initial = { model: 'p/m#v', prompt: 'Original', description: 'Old', hidden: true };
    const edited = { ...initial, prompt: '', description: 'Changed' };
    expect(nativeAgentPatch(nativeCollectionChanges(edited, initial, { prompt: '', description: 'Changed', model: '', hidden: false }))).toEqual({ prompt: null, description: 'Changed' });
    expect(nativeAgentPatch({ model: '  ', description: '', prompt: ' New ' })).toEqual({ model: null, description: null, prompt: 'New' });
  });
});

describe('native MCP import and user settings', () => {
  test('remote draft preserves the description and headers without enabling project configuration', () => {
    const result = nativeMcpImport(JSON.stringify({ mcp: { remote: { type: 'remote', url: 'https://mcp.example.test', description: 'Team docs', headers: { 'X-Example': '{env:MCP_HEADER}' }, timeout: 12000, enabled: false } } }), '', true);
    expect(result.ok).toBe(true); if (!result.ok) return;
    expect(result.name).toBe('remote');
    expect(result.fields).toMatchObject({ description: 'Team docs', headers: { 'X-Example': '{env:MCP_HEADER}' }, timeout: 12000, enabled: false });
    expect(settingsMutation('mcp', result.name, { ...result.fields, scope: 'project' }, true, '/workspace').body).toEqual({ ...result.fields, scope: 'user' });
    expect(settingsMutation('mcp', result.name, { description: '' }, false).body).toEqual({ description: '', scope: 'user' });
  });
  test.each([{ oauth: { clientId: 'example-client' } }, { scope: 'project' }])('rejects unsupported imports %j', config => {
    const result = nativeMcpImport(JSON.stringify({ mcp: { remote: { type: 'remote', url: 'https://mcp.example.test', ...config } } }), '', true);
    expect(result.ok).toBe(false);
  });
  test('local import clears remote-only options without mutating the input', () => {
    const source = JSON.stringify({ mcpServers: { local: { command: 'npx', args: ['example-mcp'], env: { EXAMPLE: 'value' } } } });
    const result = nativeMcpImport(source, 'existing', false);
    expect(result).toEqual({ ok: true, name: 'existing', fields: { type: 'local', command: ['npx', 'example-mcp'], url: '', environment: { EXAMPLE: 'value' }, headers: {}, timeout: null, enabled: true } });
  });
  test.each(['', '{invalid', '[]', '{}', '{"mcpServers":{"a":{},"b":{}}}'])('invalid input remains an explicit parse failure (%s)', source => {
    const result = nativeMcpImport(source, 'draft', true);
    expect(result.ok).toBe(false); if (!result.ok) expect(result.error.length).toBeGreaterThan(0);
  });
});

test('copying a subagent retains the stored native definition without including catalog metadata', async () => {
  const config = { prompt: 'stored', model: 'p/m#v', hidden: true, steps: 8 };
  const result = await nativeCollectionDraft(async () => ({ scope: 'project', source: 'json', config }), 'agents', { name: 'agent', scope: 'project' }, '/captured');
  expect(result.config).toEqual(config);
  expect(settingsMutation('agents', 'copy', result.editor, true).body).toEqual({ scope: 'project', native: config });
});

test('skill copy hydrates every supporting file and preserves frontmatter extensions before any save', async () => {
  const send = vi.fn(async (path: string): Promise<unknown> => {
    if (path.includes('/api/fs/read')) return '---\nname: original\ndescription: keep\nlicense: MIT\nmetadata:\n  custom: keep\n---\n\nComplete instructions';
    if (path.includes('/files/')) return { content: 'full helper source' };
    return { sources: { md: { path: '/captured/SKILL.md', supportingFiles: [{ path: 'scripts/helper.ts' }] } } };
  });
  const result = await nativeCollectionDraft(send, 'skills.installed', { name: 'original', scope: 'project' }, '/captured');
  expect(result.config).toMatchObject({ name: 'original', license: 'MIT', metadata: { custom: 'keep' }, instructions: 'Complete instructions', supportingFiles: [{ path: 'scripts/helper.ts', content: 'full helper source' }] });
  expect(send.mock.calls.every(call => !call[1])).toBe(true);
});

