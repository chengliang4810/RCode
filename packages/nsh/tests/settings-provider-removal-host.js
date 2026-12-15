import { fixtureRequest } from './new-session-request.js';
import { settingsEngineFixtureScope } from './settings-engine-fixture-scope.js';

/** Isolated in-memory destructive fixture; never connects to a real Host/configuration. */
export function createHost() {
  const scope = settingsEngineFixtureScope('provider-removal-fixture');
  const ids = ['target', 'environment', 'runtime', 'partial-config', 'lost-response', 'refresh'];
  const rows = ids.map(id => ({ id, files: id === 'runtime' ? [] : ['/fixture/user.jsonc', '/fixture/project/settings.json'],
    configAttempts: 0, configFailed: false, refreshFailed: false }));
  let providerOrder = [];
  let discoveryAttempts = 0;
  let directory, lastDeleted = '';
  const present = row => row.files.length > 0 || ['environment', 'runtime'].includes(row.id);
  return { call(name, input) {
    if (name === 'connection.list') return scope.connection(input);
    if (name === 'settings.fixture.scope') return scope.control(input);
    if (name === 'settings.fixture.scopeAudit') return scope.audit(input);
    if (name !== 'runtime.request') throw new Error('Unexpected provider-removal native call');
    scope.admit(input);
    const route = fixtureRequest(input), { path, method, params } = route;
    if (path === '/api/config/providers/custom/models') {
      route.expect('POST');
      if (input.body?.baseURL !== 'https://example.com/v1' && input.body?.baseURL !== 'https://example.com') throw new Error('Unexpected model discovery URL');
      if (++discoveryAttempts === 1) return { status: 502, body: { code: 'MODEL_AUTH_FAILED' } };
      return { status: 200, body: { models: [{ id: 'model' }, { id: 'new-model', context: 32768 }] } };
    }
    if (path === '/api/config/providers/custom/read') {
      route.expect('POST');
      const id = input.body?.providerId;
      if (!rows.some(row => row.id === id && present(row))) throw new Error('Unexpected provider read');
      return { status: 200, body: { id, name: 'Fixture ' + id, baseURL: 'https://example.com', hasKey: false,
        revision: 'one', package: 'openai-completions', models: { model: { name: 'Fixture model' } } } };
    }
    if (path === '/api/config/settings' && method === 'PUT' && Array.isArray(input.body?.providerOrder)) {
      providerOrder = input.body.providerOrder;
      return { status: 200, body: { providerOrder } };
    }
    if (input.path.endsWith('?') || input.body !== undefined) throw new Error('Unexpected provider-removal fixture query/body');
    const ok = body => ({ status: 200, body });
    function scoped(expectedMethod, key, allowed = [], required = []) {
      route.expect(expectedMethod, [key, ...allowed], required);
      if (directory === undefined || (params.has(key) ? params.get(key) : null) !== directory) throw new Error('Provider-removal fixture lost directory scope');
    }
    if (path === '/api/config/catalog/providers') {
      route.expect('GET', ['directory']);
      const selected = params.has('directory') ? params.get('directory') : null;
      if ((selected !== null && selected !== '/fixture/project') || (directory !== undefined && directory !== selected)) throw new Error('Unexpected provider-removal fixture directory');
      directory = selected;
      return ok({ schemaVersion: 1, providers: rows.filter(present).map(row => ({ id: row.id, name: `Fixture ${row.id}`, models: { model: { name: 'Fixture model' } } })).concat(lastDeleted ? [{ id: 'read-back', name: `Verified removal: ${lastDeleted}`, models: {} }] : []) });
    }
    if (path === '/api/config/settings') { route.expect('GET'); return ok({ hiddenModels: [], ...(providerOrder.length ? { providerOrder } : {}) }); }
    if (path === '/api/provider') {
      scoped('GET', 'location[directory]');
      const refresh = rows.find(row => row.id === 'refresh');
      if (path === '/api/provider' && refresh.configAttempts && !present(refresh) && !refresh.refreshFailed) { refresh.refreshFailed = true; return { status: 502, body: { error: 'Fixture verification failure' } }; }
      return ok({ data: rows.filter(present).map(row => ({ id: row.id })) });
    }
    if (path === '/api/config/providers/sources') {
      scoped('GET', 'directory');
      return ok(Object.fromEntries(rows.filter(present).map(row => [row.id, { auth: { type: row.id === 'environment' ? 'env' : 'api' }, files: row.files.map(path => ({ path, scope: 'user' })), origin: row.files.length ? 'config' : 'runtime' }])));
    }
    const provider = /^\/api\/config\/providers\/custom\/([^/]+)$/.exec(path);
    if (provider) {
      scoped('DELETE', 'directory', ['scope'], ['scope']);
      if (params.get('scope') !== 'config') throw new Error('Unsafe provider config scope');
      const row = rows.find(item => encodeURIComponent(item.id) === provider[1]), id = row?.id;
      if (!row || ['environment', 'runtime'].includes(id)) throw new Error('Attempted forbidden source deletion');
      row.configAttempts++;
      if (row.configAttempts > (id === 'partial-config' ? 2 : 1)) throw new Error('Repeated ACKed config deletion');
      if (id === 'partial-config' && !row.configFailed) { row.files.shift(); row.configFailed = true; return { status: 409, body: { error: 'Fixture partial config failure' } }; }
      row.files = []; lastDeleted = id;
      if (id === 'lost-response') throw new Error('Fixture lost reply');
      return ok({ success: true, removed: true, requiresReload: false });
    }
    throw new Error(`Unexpected provider-removal fixture request: ${method} ${path}`);
  } };
}
