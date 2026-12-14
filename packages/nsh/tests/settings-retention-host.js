export function createHost() {
  let preferences = { autoDeleteEnabled: false, autoDeleteAfterDays: 30, sessionRetentionAction: 'archive' };
  let status = { lastRunAt: null, results: [] };
  let mode = 'normal', serial = 0, settingsWrites = 0, catalogReads = 0;
  const requests = [], plans = new Map(), remaining = new Set(['expired-a', 'expired-b']);
  const ok = body => ({ status: 200, body });
  const conflict = () => ({ status: 409, body: { error: 'conflict' } });
  return { call(name, input = {}) {
    if (name === 'retention.fixture.audit') return { requests, settingsWrites, catalogReads, runs: requests.filter(r => r.path.endsWith('/run')).length };
    if (name === 'retention.fixture.scenario') { mode = input.mode; return true; }
    if (name !== 'runtime.request') throw new Error('Unexpected fixture operation');
    const { path, method, body } = input;
    requests.push(input);
    if (method === 'GET' && path === '/api/config/settings') return ok(preferences);
    if (method === 'PUT' && path === '/api/config/settings') {
      const { expectedRetention, ...patch } = body;
      if (JSON.stringify(expectedRetention) !== JSON.stringify(preferences)) return conflict();
      if (Object.keys(patch).some(key => !Object.hasOwn(preferences, key))) throw new Error('Unexpected settings key');
      settingsWrites++;
      preferences = { ...preferences, ...patch };
      plans.clear();
      return ok(preferences);
    }
    const base = '/api/session/retention/';
    if (method === 'GET' && path === base + 'status') return ok(status);
    if (method !== 'POST' || !Array.isArray(body?.protectedIDs)) throw new Error('Unexpected retention request');
    if (path === base + 'protect') return ok({ ok: true });
    if (path === base + 'preview') {
      catalogReads++;
      if (JSON.stringify(body.expectedRetention) !== JSON.stringify(preferences)) return conflict();
      const planID = 'plan-' + (++serial);
      const ids = [...remaining].filter(id => !body.protectedIDs.includes(id) && (!body.ids || body.ids.includes(id)));
      plans.set(planID, ids);
      return ok({ ...status, planID, action: preferences.sessionRetentionAction, count: ids.length, partial: mode === 'partial' });
    }
    if (path !== base + 'run') throw new Error('Unexpected path');
    const ids = plans.get(body.planID);
    if (!ids || mode === 'expired') return conflict();
    plans.delete(body.planID);
    const results = ids.map(id => {
      const status = body.protectedIDs.includes(id) || !remaining.has(id) ? 'skipped' : mode === 'fail-one' && id === 'expired-a' ? 'failed' : 'completed';
      if (status === 'completed') remaining.delete(id);
      return { id, directory: '/fixture/project', action: preferences.sessionRetentionAction, status };
    });
    status = { results, lastRunAt: Date.now() };
    return mode === 'lost' ? { status: 503, body: {} } : ok(status);
  } };
}
