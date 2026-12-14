import { createHost as productionHost } from './new-session-production-host.js';
import { fixtureRequest } from './new-session-request.js';

/** Isolated in-memory bridge for the real GCodeNativeApp navigation fixture. */
export function createHost() {
  const base = productionHost(), directory = '/fixture/other';
  const requests = [], rejected = [], configDirectories = [], catalogDirectories = [];
  let mutations = 0, settingsReads = 0, recentWrites = 0;
  const clone = value => JSON.parse(JSON.stringify(value));
  const ok = body => ({ status: 200, body: clone(body) });
  return { call(name, input) {
    try {
      if (name !== 'runtime.request') {
        if (!['connection.list', 'appearance.reset', 'appearance.apply', 'runtime.stream', 'runtime.stop'].includes(name)) throw new Error('Unexpected Bot context native call: ' + name);
        return base.call(name, input);
      }
      requests.push({ path: input.path, method: input.method ?? 'GET' });
      if (input.path.endsWith('?') || input.path.indexOf('?') !== input.path.lastIndexOf('?')) throw new Error('Invalid Bot context query');
      const route = fixtureRequest(input), { path, method, params } = route;
      if (method === 'PUT' && path === '/api/config/settings' && Object.keys(input.body || {}).join() === 'recentModels') {
        route.expect('PUT');
        const model = input.body.recentModels[0];
        if (model.providerID !== 'fixture' || model.modelID !== 'claude-model' || model.variant !== 'high') throw new Error('Unexpected recent model');
        recentWrites++;
        return ok({ recentModels: clone(input.body.recentModels) });
      }
      if (method !== 'GET' && !(path === '/api/config/commands/metadata' && method === 'POST')) {
        mutations++;
        throw new Error('Bot context fixture must not mutate Host: ' + path + ':' + Object.keys(input.body || {}));
      }
      for (const key of ['directory', 'location[directory]', 'projectDirectory']) {
        if (params.has(key) && params.get(key) !== directory) throw new Error('Wrong Bot context directory: ' + params.get(key));
      }
      if (path === '/__fixture/bot-context-production/audit') {
        route.expect('GET');
        const stats = base.call(name, { path: '/__fixture/new-session-production/audit', method: 'GET' }).body;
        return ok({ mutations, creates: stats.creates, prompts: stats.prompts, settingsReads, recentWrites, configDirectories, catalogDirectories, rejected, requests });
      }
      if (path === '/api/debug/location') { route.expect('GET'); return ok({}); }
      if (path === '/api/gcode/session-unread') { route.expect('GET'); return ok({ unread: [] }); }
      if (path === '/api/voice/settings') { route.expect('GET'); return ok({}); }
      if (path === '/api/git/branches') { route.expect('GET', ['directory'], ['directory']); return ok({ branches: [] }); }
      if (path === '/api/usage/analytics') {
        route.expect('GET', ['range', 'groupBy', 'tzOffsetMinutes']);
        return ok({ groups: [], totals: {} });
      }
      if (path === '/api/config') {
        route.expect('GET', ['location[directory]'], ['location[directory]']);
        configDirectories.push(params.get('location[directory]'));
        return ok({ model: 'fixture/config-decoy#low' });
      }
      if (path === '/api/config/settings') {
        route.expect('GET'); settingsReads++;
        return ok({ ...base.call(name, input).body, projects: [{ id: 'actual-project', name: 'Actual context project', path: directory }] });
      }
      if (path === '/api/config/catalog/providers') {
        route.expect('GET', ['directory']);
        catalogDirectories.push(params.get('directory') ?? null);
        const catalog = clone(base.call(name, { path: '/api/config/catalog/providers?directory=%2Ffixture%2Fother', method: 'GET' }).body);
        catalog.providers[0].models['config-decoy'] = { id: 'config-decoy', name: 'Configuration decoy', variants: { low: {} } };
        return ok(catalog);
      }
      if (path === '/api/gcode/assistants/capability') { route.expect('GET'); return ok({ supported: true, enabled: true }); }
      if (path === '/api/gcode/assistants/snapshot') { route.expect('GET'); return ok({ enabled: true, revision: 1, assistants: [] }); }
      return base.call(name, input);
    } catch (error) {
      rejected.push({ name, path: input?.path, message: String(error instanceof Error ? error.message : error) });
      throw error;
    }
  } };
}
