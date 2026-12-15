import { parseImportedMcpSnippet } from './shared/components/sections/mcp/mcpImport';
import type { Row } from './model';
import { subagentScope, scopedSettingsPath, settingsObject, settingsRows, type SettingsRequest } from './settings-protocol';
import { collectionMarkdownDefinition, readCollectionDefinitionFile } from './settings-collection-source';
import { collectionJSONCEntry } from './settings-collection-jsonc';

async function readSubagent(send: SettingsRequest, item: Row, directory?: string) {
  const name = String(item.name);
  const detail = settingsObject(await send(scopedSettingsPath(`/api/config/agents/${encodeURIComponent(name)}/config`, directory)));
  const scope = subagentScope(detail.scope);
  const config = settingsObject(detail.config);
  if (detail.source !== (scope === 'builtin' ? 'builtin' : 'json')) throw new Error('Invalid subagent source');
  for (const [key, value] of Object.entries(config)) {
    if (['prompt', 'model', 'description', 'color'].includes(key) && typeof value === 'string') continue;
    if (['disabled', 'hidden', 'loadProjectAgents'].includes(key) && typeof value === 'boolean') continue;
    if (key === 'steps' && typeof value === 'number' && Number.isSafeInteger(value) && value > 0) continue;
    throw new Error('Invalid subagent configuration');
  }
  return { editor: { ...config, name, scope }, config };
}

export async function nativeAgentEditor(send: SettingsRequest, item: Row, directory?: string): Promise<Row> {
  return (await readSubagent(send, item, directory)).editor;
}

/** Reverted edits disappear too; catalog-only fields are never a patch. */
export const nativeCollectionChanges = (draft: Row, initial: Row, touched: Row): Row =>
  Object.fromEntries(Object.keys(touched).filter(key => JSON.stringify(draft[key]) !== JSON.stringify(initial[key])).map(key => [key, draft[key]]));

export const nativeAgentPatch = (changes: Row): Row =>
  Object.fromEntries(Object.entries(changes).map(([key, value]) => [key, ['model', 'prompt', 'description'].includes(key) && typeof value === 'string' ? value.trim() || null : value]));

/** Capture stored definitions before opening a local copy/rename draft. No write occurs here. */
export async function nativeCollectionDraft(send: SettingsRequest, domain: 'agents' | 'commands' | 'skills.installed', item: Row, directory?: string): Promise<{ editor: Row; config: Row }> {
  const name = String(item.name), encoded = encodeURIComponent(name);
  if (domain === 'agents') return readSubagent(send, item, directory);
  if (domain === 'commands') {
    const detail = settingsObject(await send(scopedSettingsPath(`/api/config/commands/${encoded}`, directory)));
    const sources = settingsObject(detail.sources), md = settingsObject(sources.md), json = settingsObject(sources.json);
    let config: Row = {};
    if (json.exists === true && typeof json.path === 'string') {
      const entry = collectionJSONCEntry(await readCollectionDefinitionFile(send, json.path, directory), 'command', name);
      config = entry.value;
    }
    if (md.exists === true && typeof md.path === 'string') config = { ...config, ...collectionMarkdownDefinition(await readCollectionDefinitionFile(send, md.path, directory), 'template') };
    if (!md.exists && !json.exists) { const { name: _n, id: _i, source: _s, scope: _sc, ...catalog } = item; config = catalog; }
    return { editor: { ...item, ...config, scope: detail.scope || item.scope || 'user', isBuiltIn: detail.isBuiltIn === true }, config };
  }
  const detail = settingsObject(await send(scopedSettingsPath(`/api/config/skills/${encoded}`, directory)));
  const source = settingsObject(settingsObject(detail.sources).md);
  const supportingFiles = await Promise.all(settingsRows(source.supportingFiles || []).map(async file => {
    const path = String(file.path), body = settingsObject(await send(scopedSettingsPath(`/api/config/skills/${encoded}/files/${encodeURIComponent(path)}`, directory)));
    if (typeof body.content !== 'string') throw new Error('Invalid skill file');
    return { path, content: body.content };
  }));
  const def = typeof source.path === 'string' && source.path !== '<built-in>'
    ? collectionMarkdownDefinition(await readCollectionDefinitionFile(send, source.path, directory), 'instructions')
    : { description: source.description ?? item.description, instructions: source.instructions };
  const config = { ...def, source: item.source, supportingFiles };
  return { editor: { ...item, ...config, scope: item.scope || 'user' }, config };
}

/** Same parser and transport clearing as Web; this function never performs I/O. */
export function nativeMcpImport(source: string, currentName: string, create: boolean): { ok: true; name: string; fields: Row } | { ok: false; error: string } {
  const parsed = parseImportedMcpSnippet(source, { fallbackName: currentName });
  if (!parsed.ok) return { ok: false, error: parsed.error };
  const remote = parsed.type === 'remote';
  return { ok: true, name: create && parsed.name ? parsed.name : currentName, fields: {
    type: parsed.type, command: remote ? [] : parsed.command, url: remote ? parsed.url : '',
    environment: Object.fromEntries(parsed.environment.map(pair => [pair.key, pair.value])),
    headers: remote ? Object.fromEntries(parsed.headers.map(pair => [pair.key, pair.value])) : {},
    ...(parsed.description !== undefined ? { description: parsed.description } : {}),
    timeout: remote && parsed.timeout ? Number(parsed.timeout) : null, enabled: parsed.enabled,
  } };
}

