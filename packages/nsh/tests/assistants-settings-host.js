import { settingsEngineFixtureScope } from './settings-engine-fixture-scope.js';
import { fixtureRequest } from './new-session-request.js';
/** Local fixture only. This module never contacts a real Host or model provider. */
export function createHost() {
  const scope = settingsEngineFixtureScope('fixture-settings');
  const bot = { id: 'bot/a', name: 'Configuration Bot', revision: 2, defaultPrompt: 'Fixture prompt', providerID: 'fixture', modelID: 'native-model', workspacePath: null, effectiveWorkspacePath: '/workspace/project', managedWorkspacePath: '/workspace/project', pinnedAt: null };
  const other = { ...bot, id: 'bot/b', name: 'Another bot with a long display name that exceeds the width of the settings row' };
  const task = { id: 'daily', name: 'Linked native schedule', enabled: true, schedule: { kind: 'interval', seconds: 90, timezone: 'UTC' }, execution: { prompt: 'Fixture linked schedule prompt', providerID: 'fixture', modelID: 'native-model' }, state: {} };
  let snapshotAttempts = 0, clearAttempts = 0, requests = 0, auditReads = 0, contactReads = 0, taskReads = 0;
  let resetScenario = 'ack', contactGeneration = 1, contactRevision = 3;
  return { call(name, input) {
    if (name === 'connection.list') return scope.connection(input);
    if (name === 'settings.fixture.scope') return scope.control(input);
    if (name === 'settings.fixture.scopeAudit') return scope.audit(input);
    if (name !== 'runtime.request') throw new Error('Unexpected native call');
    scope.admit(input);
    const { path, method, body } = input;
    const route = fixtureRequest(input);
    if (method === 'GET' && body !== undefined) throw new Error('Unexpected assistant fixture read body');
    const ok = body => ({ status: 200, body });
    if (path === '/fixture/assistants-settings/audit') { route.expect('GET'); return ok({ requests, snapshotAttempts, clearAttempts, contactReads, taskReads, auditReads: ++auditReads }); }
    if (path === '/fixture/assistants-settings/reset-scenario') {
      route.expect('PUT');
      if (!body || Object.keys(body).join(',') !== 'mode' || !['unknown', 'unknown-read-failed'].includes(body.mode) || resetScenario !== 'ack' || clearAttempts) throw new Error('Invalid fixture reset scenario');
      resetScenario = body.mode; return ok({ mode: resetScenario });
    }
    requests++;
    if (path === '/api/gcode/assistants/capability') { route.expect('GET'); return ok({ supported: true, enabled: true }); }
    if (path === '/api/gcode/assistants/snapshot') { route.expect('GET'); return ++snapshotAttempts === 1 ? { status: 503, body: { message: 'fixture_catalog_offline' } } : ok({ enabled: true, revision: 3, assistants: [bot, other] }); }
    if (path === '/api/gcode/assistants/bot%2Fa/scheduled-tasks') { route.expect('GET'); taskReads++; return ok({ tasks: [{ projectID: 'project', taskID: task.id, task }, { projectID: 'project', taskID: 'invalid', task: { ...task, id: 'invalid', name: 'Invalid interval', schedule: { kind: 'interval', seconds: 59 } } }], complete: false }); }
    if (path === '/api/gcode/scheduled-tasks') { route.expect('GET'); return ok({ tasks: [{ projectId: 'project', task }], failedProjectIds: [] }); }
    if (path === '/api/gcode/scheduled-task-runs?limit=20&projectId=project&taskId=daily') { route.expect('GET', ['limit', 'projectId', 'taskId']); return ok({ runs: [], complete: true, nextCursor: null }); }
    if (path === '/api/config/catalog/providers' || path === '/api/config/catalog/providers?directory=%2Fworkspace%2Fproject') { route.expect('GET', ['directory']); return ok({ schemaVersion: 1, providers: [{ id: 'fixture', name: 'Fixture', models: { 'native-model': { id: 'native-model', name: 'Native model' } } }] }); }
    if (path === '/api/config/settings') { route.expect('GET'); return ok({ defaultModel: 'fixture/native-model', defaultVariant: '' }); }
    if (path === '/api/config') { route.expect('GET'); return ok({ model: 'fixture/native-model' }); }
    if (path === '/api/gcode/assistants/bot%2Fa/contact/reset' && method === 'POST') {
      if (body !== undefined) throw new Error('Unexpected wipe payload');
      if (clearAttempts) throw new Error('Repeated fixture history reset');
      clearAttempts++; contactGeneration++; contactRevision++;
      return resetScenario === 'ack' ? ok({ assistantID: bot.id, reset: true, historyCleared: true, generation: contactGeneration }) : { status: 500, body: { message: 'fixture_clear_failed' } };
    }
    if (path === '/api/gcode/assistants/bot%2Fa/contact/messages?limit=1') {
      route.expect('GET', ['limit'], ['limit']); contactReads++;
      return resetScenario === 'unknown-read-failed' ? { status: 503, body: { message: 'fixture_contact_read_failed' } }
        : ok({ messages: [], nextCursor: null, complete: true, generation: contactGeneration, revision: contactRevision });
    }
    throw new Error(`Unexpected assistant fixture request: ${method} ${path}`);
  } };
}
