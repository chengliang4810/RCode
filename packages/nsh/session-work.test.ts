import { expect, test, vi } from 'vitest';
import { createSessionWork, emptySessionWork } from './session-work';
import { runtimeEventDataFrom } from './model';

const flush = async () => { for (let count = 0; count < 24; count++) await Promise.resolve(); };

test('child activity preserves sibling membership across worktrees and in-flight active reads', async () => {
  let state = emptySessionWork;
  let complete!: (value: unknown) => void;
  const active = new Promise(resolve => { complete = resolve; });
  const owner = createSessionWork({
    current: () => true,
    request: async path => {
      if (path === '/api/session/active') return active;
      const id = path.split('/').at(-1);
      return { id, title: id, parentID: 'parent', directory: '/trees/' + id };
    },
    publish: snapshot => { state = snapshot; },
  });
  const publish = (childSessionID: string | null, status: string, created: number) => {
    const payload = { type: 'gcode:session-child', created, properties: { sessionID: 'parent', childID: 'task', childSessionID, status } };
    owner.event(runtimeEventDataFrom('global', JSON.stringify({ directory: '/repo', payload }))!);
  };
  try {
    owner.enableLiveEvents();
    owner.setCatalog([{ id: 'parent', directory: '/repo', title: 'Parent' }]);
    const loading = owner.refresh();
    publish(null, 'queued', 10);
    publish(null, 'stopped', 11);
    publish('parent', 'running', 12);
    await flush();
    expect(state.executing.size).toBe(0);
    publish('first', 'running', 20);
    publish('other', 'running', 21);
    publish('first', 'cancelling', 22);
    await flush();
    expect(state.identities.get('first')).toMatchObject({ directory: '/trees/first', parentID: 'parent' });
    expect(state.executionStartedAt.get('first')).toBe(20);
    expect(state.running).toEqual(new Set(['parent', 'first', 'other']));
    publish('first', 'stopped', 23);
    publish('first', 'running', 21);
    complete({ parent: { type: 'running' }, first: { type: 'running' } });
    await loading;
    await flush();
    expect(state.executing).toEqual(new Set(['parent', 'other']));
    expect(state.executionStartedAt.has('first')).toBe(false);
    publish('other', 'completed', 24);
    publish('third', 'running', 25);
    publish('third', 'failed', 26);
    await flush();
    expect(state.running).toEqual(new Set(['parent']));
  } finally { owner.dispose(); }
});

test('stream readiness queues one fresh active snapshot behind an in-flight startup read', async () => {
  let state = emptySessionWork;
  let resolveStartup!: (value: unknown) => void, resolveReady!: (value: unknown) => void;
  const active = vi.fn()
    .mockImplementationOnce(() => new Promise(resolve => { resolveStartup = resolve; }))
    .mockImplementationOnce(() => new Promise(resolve => { resolveReady = resolve; }));
  const owner = createSessionWork({ current: () => true, request: async path => path === '/api/session/active' ? active() : [], publish: next => { state = next; } });
  owner.setCatalog([{ id: 'done', title: 'Done', directory: '/project' }]);
  const startup = owner.refresh();
  owner.enableLiveEvents();
  const ready = owner.refresh();
  const reconnected = owner.refresh();
  expect(active).toHaveBeenCalledTimes(1);
  resolveStartup({ data: { done: { type: 'running' } } }); await flush();
  expect(active).toHaveBeenCalledTimes(2);
  expect(state.authoritative).toBe(false);
  expect(state.running.has('done')).toBe(false);
  owner.event({ key: 'global', type: 'session.execution.started', directory: '/project', body: { sessionID: 'new' } });
  resolveReady({ data: {} }); await Promise.all([startup, ready, reconnected]); await flush();
  expect(state.authoritative).toBe(true);
  expect(state.running).toEqual(new Set(['new']));
});

test('a live child keeps all ancestors visibly running after the parent ends, without changing their execution status', async () => {
  let state = emptySessionWork, live = true;
  const request = vi.fn(async (path: string) => {
    if (path === '/api/session/active') return { data: { child: { type: 'running' }, parent: { type: 'running' } } };
    if (path === '/api/session/child') return { id: 'child', title: 'Child', parentID: 'parent', location: { directory: '/project' } };
    if (path === '/api/session/parent') return { data: { id: 'parent', title: 'Parent', parentID: 'root', directory: '/project' } };
    return [];
  });
  const owner = createSessionWork({ current: () => live, request, publish: next => { state = next; } });
  owner.setCatalog([{ id: 'root', title: 'Root', directory: '/project' }]);
  const event = (type: string, sessionID: string) => owner.event({ key: 'global', type, directory: '/project', body: { sessionID } });
  await owner.refresh(); await flush();
  expect(state.running).toEqual(new Set(['child', 'parent', 'root']));
  event('session.execution.succeeded', 'parent'); await flush();
  expect(state.executing).toEqual(new Set(['child']));
  expect(state.running).toEqual(new Set(['child', 'parent', 'root']));
  const published = state, calls = request.mock.calls.length;
  for (let i = 0; i < 100; i++) event('session.text.delta', 'child');
  await flush(); expect(state).toBe(published); expect(request).toHaveBeenCalledTimes(calls);
  event('session.execution.succeeded', 'child'); await flush();
  expect(state.running.size).toBe(0);
  live = false; event('session.execution.started', 'parent'); await flush();
  expect(state.running.size).toBe(0);
});

test('session activity comes exclusively from native session membership and events', async () => {
  const paths: string[] = [];
  let state = emptySessionWork;
  const owner = createSessionWork({
    current: () => true,
    request: async path => { paths.push(path); return { parent: { type: 'running' } }; },
    publish: next => { state = next; },
  });
  owner.setCatalog([{ id: 'parent', title: 'Parent', directory: '/project' }]);
  owner.enableLiveEvents();
  await owner.refresh();
  owner.event({ key: 'global', type: 'shell.created', directory: '/project', body: { info: { id: 'terminal', status: 'running', metadata: { sessionID: 'other' } } } });
  await flush();
  expect(paths).toEqual(['/api/session/active']);
  expect(state.authoritative).toBe(true);
  expect([...state.running]).toEqual(['parent']);
  owner.dispose();
});

test('only current execution starts contribute timing to their family', async () => {
  let state = emptySessionWork;
  const owner = createSessionWork({ current: () => true, request: async () => [], publish: next => { state = next; } });
  owner.setCatalog([
    { id: 'parent', title: 'Parent', directory: '/project' },
    { id: 'child', title: 'Child', directory: '/project', parentID: 'parent' },
  ]);
  const event = (type: string, sessionID: string, created: number) => owner.event({ key: 'global', type, created, directory: '/project', body: { sessionID } });
  event('session.execution.started', 'parent', 100);
  event('session.execution.started', 'child', 200);
  event('session.retry.scheduled', 'child', 300);
  await flush();
  expect(state.runStartedAt.get('parent')).toBe(100);
  event('session.execution.succeeded', 'parent', 400);
  await flush();
  expect(state.runStartedAt.get('parent')).toBe(200);
  event('session.execution.succeeded', 'child', 500);
  event('session.execution.started', 'child', 600);
  event('session.execution.succeeded', 'child', 500);
  await flush();
  expect(state.runStartedAt.get('parent')).toBe(600);
});

test('an older busy frame cannot restore running after a newer completion', async () => {
  let state = emptySessionWork;
  const owner = createSessionWork({ current: () => true, request: async () => [], publish: next => { state = next; } });
  owner.setCatalog([{ id: 'root', title: 'Root', directory: '/project' }]);
  owner.event({ key: 'global', type: 'session.execution.succeeded', directory: '/project', created: 200, body: { sessionID: 'root' } });
  await flush();
  owner.event({ key: 'global', type: 'session.status', directory: '/project', created: 100, body: { sessionID: 'root', status: 'busy' } });
  await flush();
  expect(state.running.has('root')).toBe(false);
});

test('known work recovers a lost completion without polling idle or expired Hosts', async () => {
  vi.useFakeTimers();
  try {
    let state = emptySessionWork, current = true;
    let active: unknown = { data: {} };
    const readActive = vi.fn(async () => {
      if (active instanceof Error) throw active;
      return active;
    });
    const owner = createSessionWork({ current: () => current, request: async path => path === '/api/session/active' ? readActive() : [], publish: next => { state = next; } });
    owner.setCatalog([{ id: 'root', title: 'Root', directory: '/project' }]);
    owner.enableLiveEvents(); await owner.refresh(); await vi.advanceTimersByTimeAsync(30_000);
    expect(readActive).toHaveBeenCalledTimes(1);

    owner.event({ key: 'global', type: 'session.execution.started', directory: '/project', body: { sessionID: 'root' } });
    active = new Error('Host temporarily unavailable');
    await vi.advanceTimersByTimeAsync(16_000);
    expect(readActive).toHaveBeenCalledTimes(2);
    expect(state.running.has('root')).toBe(true);

    active = { data: {} };
    await vi.advanceTimersByTimeAsync(15_000);
    expect(state.running.has('root')).toBe(false);
    await vi.advanceTimersByTimeAsync(30_000);
    expect(readActive).toHaveBeenCalledTimes(3);

    owner.event({ key: 'global', type: 'session.execution.started', directory: '/project', body: { sessionID: 'root' } });
    await vi.advanceTimersByTimeAsync(1); current = false;
    await vi.advanceTimersByTimeAsync(30_000);
    expect(readActive).toHaveBeenCalledTimes(3);
  } finally { vi.useRealTimers(); }
});

test('updates session work identity directory when session.moved arrives', async () => {
  vi.useFakeTimers();
  try {
    let state = emptySessionWork;
    const owner = createSessionWork({
      current: () => true,
      request: vi.fn(async () => ({ data: [] })),
      publish: next => { state = next; },
    });
    owner.setCatalog([{ id: 'ses_move', title: 'Move me', directory: '/repo/main' }]);
    owner.event({
      key: 'global',
      type: 'session.moved',
      directory: '/repo/main',
      body: { sessionID: 'ses_move', location: { directory: '/worktrees/feat' } },
    });
    await vi.advanceTimersByTimeAsync(50);
    expect(state.identities.get('ses_move')).toMatchObject({ id: 'ses_move', title: 'Move me', directory: '/worktrees/feat' });
  } finally { vi.useRealTimers(); }
});

test('session.updated with null parentID or empty title preserves child ancestry and catalog children sync into identities', async () => {
  let state = emptySessionWork;
  const owner = createSessionWork({ current: () => true, request: async () => ({ data: {} }), publish: next => { state = next; } });
  owner.setCatalog([
    { id: 'parent', title: 'Parent', directory: '/project' },
    { id: 'catalog_child', title: 'Catalog Child', directory: '/project', parentID: 'parent' },
  ]);
  await flush();
  expect(state.identities.get('catalog_child')).toEqual({ id: 'catalog_child', title: 'Catalog Child', directory: '/project', parentID: 'parent' });

  owner.event({ key: 'global', type: 'session.created', directory: '/project', body: { info: { id: 'live_child', parentID: 'parent', title: 'Initial Title', directory: '/project' } } });
  owner.event({ key: 'global', type: 'session.execution.started', directory: '/project', body: { sessionID: 'live_child' } });
  await flush();
  expect(state.identities.get('live_child')?.parentID).toBe('parent');
  expect(state.running.has('parent')).toBe(true);

  // Sparse update without parentID/title (or null parentID) must never erase parent ancestry.
  owner.event({ key: 'global', type: 'session.updated', directory: '/project', body: { info: { id: 'live_child', parentID: null, title: '', directory: '/project' } } });
  await flush();
  expect(state.identities.get('live_child')).toEqual({ id: 'live_child', title: 'Initial Title', directory: '/project', parentID: 'parent' });
  expect(state.running.has('parent')).toBe(true);

  owner.event({ key: 'global', type: 'session.updated', directory: '/project', body: { info: { id: 'live_child', parentID: null, title: 'Renamed Title', directory: '/project' } } });
  await flush();
  expect(state.identities.get('live_child')).toEqual({ id: 'live_child', title: 'Renamed Title', directory: '/project', parentID: 'parent' });
});

test('background waits clear when execution ends or resumes model work', async () => {
  let state = emptySessionWork;
  let waitingShell = true;
  const owner = createSessionWork({ current: () => true, request: async () => ({ data: { job: { type: 'running', waitingShell } } }), publish: next => { state = next; } });
  owner.setCatalog([{ id: 'job', title: 'Build', directory: '/project' }]);
  await owner.refresh(); await flush();
  expect(state.waitingShell?.has('job')).toBe(true);
  waitingShell = false;
  await owner.refresh(); await flush();
  expect(state.waitingShell?.has('job')).toBe(false);
  expect(state.executing.has('job')).toBe(true);
  owner.dispose();
});
