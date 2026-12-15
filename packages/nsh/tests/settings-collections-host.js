import { settingsEngineFixtureScope } from './settings-engine-fixture-scope.js';
/** Explicit --web-host only. Rejects every unknown request; no real Host/credentials. */
function parseFixturePath(value) {
  if (typeof value !== 'string' || !value.startsWith('/api/') || /[\s#]/.test(value)) throw new Error('Invalid collections fixture path');
  const parts = value.split('?');
  if (parts.length > 2) throw new Error('Invalid collections fixture query');
  const query = Object.create(null);
  if (parts.length === 2) {
    if (!parts[1]) throw new Error('Empty collections fixture query');
    for (const field of parts[1].split('&')) {
      const separator = field.indexOf('=');
      if (separator < 1) throw new Error('Invalid collections fixture query field');
      const key = decodeURIComponent(field.slice(0, separator)), entry = decodeURIComponent(field.slice(separator + 1));
      if (!['directory', 'location[directory]', 'projectID', 'specs', 'summary'].includes(key) || Object.prototype.hasOwnProperty.call(query, key) || !entry) throw new Error('Unexpected collections fixture query key');
      query[key] = entry;
    }
  }
  return { pathname: parts[0], query };
}

export function createHost() {
  const scope = settingsEngineFixtureScope('collections-settings-fixture');
  let agentWrites = 0, mcpWrites = 0, reloads = 0, checks = 0, updates = 0;
  let agentDescription = 'Review fixtures';
  let commandTemplate = 'Original command template';
  let skillContent = 'Original reference';
  let skillFileReads = 0;
  let pluginUpdated = false;
  const directoryQuery = '?directory=%2Ffixture%2Fproject';
  const locationQuery = '?location%5Bdirectory%5D=%2Ffixture%2Fproject';
  const ok = body => ({ status: 200, body });
  const inventory = () => ({ data: [{ source: { type: 'package', target: 'example-plugin@latest', version: pluginUpdated ? '2.0.0' : '1.0.0', outdated: !pluginUpdated, updating: false }, state: pluginUpdated ? { status: 'active' } : { status: 'failed', error: 'Fixture load failure\nSecond detail\nThird detail', ref: 'fixture-reference' } }] });
  return { call(name, input) {
    if (name === 'connection.list') return scope.connection(input);
    if (name === 'settings.fixture.scope') return scope.control(input);
    if (name === 'settings.fixture.scopeAudit') return scope.audit(input);
    if (name === 'collections.fixture.audit') {
      if (!input || typeof input !== 'object' || Array.isArray(input) || Object.keys(input).length) throw new Error('Invalid collections fixture audit payload');
      return { agentWrites, mcpWrites, reloads, checks, updates };
    }
    if (name !== 'runtime.request') throw new Error('Unexpected collections fixture call');
    scope.admit(input);
    const { path, method, body } = input;
    if ((method === 'GET' || method === 'DELETE') && body !== undefined) throw new Error('Unexpected collections read/delete body');
    parseFixturePath(path);
    if (path === '/api/config/settings' && method === 'GET')
      return new Promise(resolve => setTimeout(() => resolve(ok({ projects: [{ path: '/fixture/project', label: 'Fixture workspace' }] })), 1500));
    if (path === '/api/config/catalog/providers' + directoryQuery && method === 'GET') return ok({ schemaVersion: 1, providers: [{ id: 'example', name: 'Example provider', models: { model: { name: 'Example model', variants: { deep: {} }, capabilities: { tools: true, input: ['text'] } } } }] });
    if (path === '/api/agent' + locationQuery && method === 'GET') return ok([
      { id: 'review', name: 'review', scope: 'project', native: true, description: agentDescription, model: 'example/model#deep' },
      { id: 'build', name: 'build', scope: 'project', native: true, steps: 3 },
      { id: 'scout', name: 'scout', scope: 'builtin', builtin: true, native: true },
    ]);
    if (path === '/api/config/agents/scout/config' + directoryQuery && method === 'GET') return ok({ source: 'builtin', scope: 'builtin', config: { description: 'Explore', prompt: 'Read the project' } });
    if (path === '/api/config/agents/scout' + directoryQuery && method === 'PATCH') {
      if (body.scope !== 'builtin' || body.native.loadProjectAgents !== true || Object.keys(body.native).length !== 1) throw new Error('Unexpected built-in agent patch');
      agentWrites++;
      return ok({ ok: true });
    }
    if (path === '/api/config/agents/build/config' + directoryQuery && method === 'GET') return ok({ source: 'json', scope: 'project', config: { steps: 3 } });
    if (path === '/api/config/agents/build' + directoryQuery && method === 'PATCH') {
      if (body.scope !== 'project' || body.native.steps !== null || Object.keys(body.native).length !== 1) throw new Error('Clearing a step limit must preserve other fields');
      agentWrites++;
      return ok({ ok: true });
    }
    if (path === '/api/config/agents/metadata' + directoryQuery && method === 'POST') return ok({ disabled: [], agents: { review: { scope: 'project' }, build: { scope: 'project' }, scout: { scope: 'builtin', builtin: true, sources: {} } } });
    if (path === '/api/config/agents/review/config' + directoryQuery && method === 'GET') return ok({ scope: 'project', source: 'json', config: { description: agentDescription, model: 'example/model#deep', prompt: 'Stored fixture prompt' } });
    if (path === '/api/config/agents/review-copy' + directoryQuery && method === 'POST') {
      if (body.scope !== 'project' || body.native.prompt !== 'Stored fixture prompt' || body.native.model !== 'example/model#deep' || Object.keys(body).sort().join(',') !== 'native,scope' || 'steps' in body.native) throw new Error('Unexpected copy of an unlimited role');
      agentWrites++;
      return ok({ ok: true });
    }
    if (path === '/api/config/agents/review' + directoryQuery && method === 'PATCH') {
      const keys = Object.keys(body.native);
      if (keys.length !== 1 || keys[0] !== 'description' || body.scope !== 'project' || !body.native.description.includes('Edited fixture')) throw new Error('Agent patch rewrote untouched fields');
      agentWrites++; agentDescription = body.native.description;
      return ok({ ok: true });
    }
    if (path === '/api/command' + locationQuery && method === 'GET') return ok({ data: [{ name: 'collect-evidence', description: 'Fixture command', template: commandTemplate }] });
    if (path === '/api/config/commands/collect-evidence' + directoryQuery && method === 'PATCH') {
      if (JSON.stringify(Object.keys(body)) !== '["template"]' || !body.template.includes('Revised command')) throw new Error('Command patch must retain untouched fields');
      commandTemplate = body.template;
      return ok({ ok: true });
    }
    if (path === '/api/config/skills?summary=true&directory=%2Ffixture%2Fproject' && method === 'GET')
      return ok({ skills: [{ name: 'fixture-skill', description: 'Fixture skill', scope: 'project' }] });
    if (path === '/api/config/skills/fixture-skill' + directoryQuery && method === 'GET')
      return ok({ sources: { md: { description: 'Fixture skill', instructions: 'Original instructions', path: '/fixture/project/skills/fixture-skill/SKILL.md', supportingFiles: [{ path: 'reference.md' }] } } });
    if (path === '/api/config/skills/fixture-skill/files/reference.md' + directoryQuery && method === 'GET') {
      if (++skillFileReads === 1) return new Promise(resolve => setTimeout(() => resolve({ status: 503, body: { error: 'Fixture file read failed' } }), 1500));
      return ok({ content: skillContent });
    }
    if (path === '/api/config/skills/fixture-skill/files/reference.md' + directoryQuery && method === 'PUT') {
      if (JSON.stringify(Object.keys(body)) !== '["content"]' || !body.content.includes('Revised reference')) throw new Error('Supporting file write must retain the parent draft');
      skillContent = body.content;
      return ok({ ok: true });
    }
    if (path === '/api/location' + locationQuery && method === 'GET') return ok({ project: { id: 'fixture-project' } });

    if (path === '/api/config/mcp/imported' + directoryQuery && method === 'POST') {
      if ('oauth' in body || body.description !== 'Team docs' || body.scope !== 'user' || body.type !== 'remote') throw new Error('MCP import lost reviewed options');
      mcpWrites++; return ok({ success: true, reloadFailed: true });
    }
    if (path === '/api/config/plugins' && method === 'GET') return ok({ entries: [{ id: 'plugin-entry', spec: 'example-plugin@latest', scope: 'user', parsedKind: 'npm', options: { enabled: true } }], files: [] });
    if (path === '/api/plugin' && method === 'GET') return ok(inventory());
    if (path === '/api/plugin/check' && method === 'POST') { checks++; return ok(inventory()); }
    if (path === '/api/location/reload' && method === 'POST' && body === undefined) { reloads++; return { status: 204, body: null }; }
    if (path === '/api/config/plugins/registry?specs=example-plugin%40latest' && method === 'GET') return ok({ results: [{ kind: 'npm-ok', name: 'example-plugin', spec: 'example-plugin@latest', latestVersion: '2.0.0', hasUpdate: false }] });
    if (path === '/api/plugin/update' && method === 'POST') {
      if (JSON.stringify(body) !== JSON.stringify({ targets: ['example-plugin@latest'] })) throw new Error('Wrong package update target');
      updates++; pluginUpdated = true; return { status: 204, body: null };
    }
    throw new Error(`Unexpected collections fixture request: ${method} ${path}`);
  } };
}
