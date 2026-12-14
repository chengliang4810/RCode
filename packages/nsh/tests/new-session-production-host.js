import { createHost as draftHost } from './new-session-host.js';
import { createHost as chatHost } from './host.js';
import { assertNewSessionFixtureScope, fixtureRequest } from './new-session-request.js';

/** Own production-navigation fixture; all requests stay in this fake bridge. */
export function createHost({ existing = false } = {}) {
  const initialSession = existing ? { id: 'existing-remote', title: 'Existing remote', location: { directory: '/fixture/project' }, time: { updated: 1 } } : undefined;
  const startup = chatHost();
  const base = draftHost({ initialSession, hostID: 'new-session-production', lease: 'new-session-production-lease' });
  const runtimeScope = base.call('connection.list', {}).runtimeScope;
  let writes = 0;
  return { call(name, input) {
    if (name.startsWith('authorization.cache.')) return startup.call(name, input);
    if (name !== 'runtime.request') return base.call(name, input);
    assertNewSessionFixtureScope(input, runtimeScope);
    const route = fixtureRequest(input), { path: pathname, method, params } = route;
    const ok = body => ({ status: 200, body });
    if (input.method && input.method !== 'GET') writes++;
    if (pathname === '/__fixture/new-session-production/audit') {
      route.expect('GET');
      const stats = base.call('runtime.request', { path: '/__fixture/new-session/stats', method: 'GET' }).body;
      return ok({ writes, creates: stats.creates, prompts: stats.prompts.length });
    }
    if (pathname === '/api/config/settings') {
      route.expect('GET');
      const settings = base.call(name, input).body;
      return ok({ ...settings, projects: [{ id: 'fixture-project', name: 'Native draft project', path: '/fixture/project' }] });
    }
    if (pathname === '/api/config/themes') { route.expect('GET'); return ok({ themes: [] }); }
    if (pathname === '/api/gcode/assistants/snapshot') { route.expect('GET'); return ok({ assistants: [] }); }
    if (pathname === '/api/gcode/scheduled-tasks') { route.expect('GET'); return ok({ tasks: [], failedProjectIds: [] }); }
    if (pathname === '/api/session-folders/order') { route.expect('GET'); return ok({ revision: 0, sessionOrderByScope: {}, sessionOrderActivityByScope: {} }); }
    if (pathname === '/api/gcode/message-queue/worktrees/order') { route.expect('GET', ['projectDirectory'], ['projectDirectory']); return ok({ projectDirectory: params.get('projectDirectory'), revision: 0, orderedPaths: [] }); }
    if (pathname === '/api/git/worktrees') { route.expect('GET', ['directory'], ['directory']); return ok([]); }
    if (pathname === '/api/git/check') { route.expect('GET', ['directory'], ['directory']); return ok({ isGitRepository: false }); }
    if (pathname === '/api/session' && method === 'GET') { route.expect('GET', ['directory', 'search', 'limit', 'order', 'archived', 'parentID', 'cursor']); return ok({ data: initialSession && !params.has('cursor') && (!params.has('directory') || params.get('directory') === initialSession.location.directory) ? [initialSession] : [], cursor: {} }); }
    return base.call(name, input);
  } };
}
