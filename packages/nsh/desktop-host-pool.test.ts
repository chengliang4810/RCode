import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const hoisted = vi.hoisted(() => {
  type ContextImpl<T> = {
    (): T;
    Provider: (props: { value: T; children?: unknown }) => unknown;
  };
  type Computation = {
    run: () => void;
    deps: Set<Set<Computation>>;
    cleanups: Array<() => void>;
    disposed: boolean;
  };

  let currentComp: Computation | null = null;
  let currentCleanups: Array<() => void> | null = null;
  let batchDepth = 0;
  const queued = new Set<Computation>();
  let rootCleanups: Array<() => void> = [];
  let eventListeners = new Map<string, Set<(payload: unknown) => void>>();
  const storageMap = new Map<string, string>();
  let callHandler: (name: string, body: Record<string, unknown>) => Promise<unknown> = async () => ({});

  function flush() {
    if (batchDepth > 0) return;
    while (queued.size > 0) {
      const next = [...queued];
      queued.clear();
      for (const comp of next) {
        if (!comp.disposed) comp.run();
      }
    }
  }

  function signal<T>(initial: T, options?: { equals?: false | ((a: T, b: T) => boolean) }) {
    let value = initial;
    const subs = new Set<Computation>();
    const equals = options?.equals;
    const read = (() => {
      if (currentComp) {
        subs.add(currentComp);
        currentComp.deps.add(subs);
      }
      return value;
    }) as { (): T; set: (next: T) => void; update: (fn: (prev: T) => T) => void };
    read.set = (next: T) => {
      const same = equals === false ? false : equals ? equals(value, next) : Object.is(value, next);
      if (same) return;
      value = next;
      for (const sub of [...subs]) queued.add(sub);
      flush();
    };
    read.update = (fn: (prev: T) => T) => read.set(fn(value));
    return read;
  }

  function untracked<T>(fn: () => T): T {
    const prev = currentComp;
    currentComp = null;
    try {
      return fn();
    } finally {
      currentComp = prev;
    }
  }

  function batch<T>(fn: () => T): T {
    batchDepth++;
    try {
      return fn();
    } finally {
      batchDepth--;
      flush();
    }
  }

  function cleanup(fn: () => void) {
    if (currentCleanups) currentCleanups.push(fn);
    else rootCleanups.push(fn);
  }

  function runCleanups(list: Array<() => void>) {
    for (const fn of list.splice(0, list.length)) fn();
  }

  function detach(comp: Computation) {
    for (const set of comp.deps) set.delete(comp);
    comp.deps.clear();
  }

  function effect(fn: () => void | (() => void)) {
    const comp: Computation = {
      deps: new Set(),
      cleanups: [],
      disposed: false,
      run() {
        if (comp.disposed) return;
        runCleanups(comp.cleanups);
        detach(comp);
        const prevComp = currentComp;
        const prevCleanups = currentCleanups;
        currentComp = comp;
        currentCleanups = comp.cleanups;
        try {
          const ret = fn();
          if (typeof ret === 'function') comp.cleanups.push(ret);
        } finally {
          currentComp = prevComp;
          currentCleanups = prevCleanups;
        }
      },
    };
    cleanup(() => {
      comp.disposed = true;
      runCleanups(comp.cleanups);
      detach(comp);
      queued.delete(comp);
    });
    comp.run();
  }

  function computed<T>(fn: (prev: T | undefined) => T) {
    const out = signal<T>(undefined as T);
    let prev: T | undefined;
    effect(() => {
      prev = fn(prev);
      out.set(prev);
    });
    return () => out();
  }

  const lifecycleSig = signal<'active' | 'background' | 'inactive'>('active');

  function makeContext<T>(defaultValue: T): ContextImpl<T> {
    const stack: T[] = [];
    const read = (() => (stack.length > 0 ? stack[stack.length - 1]! : defaultValue)) as ContextImpl<T>;
    read.Provider = (props: { value: T; children?: unknown }) => {
      stack.push(props.value);
      try {
        return typeof props.children === 'function' ? (props.children as () => unknown)() : props.children;
      } finally {
        stack.pop();
      }
    };
    return read;
  }

  const rt = {
    signal,
    computed,
    effect,
    batch,
    untracked,
    cleanup,
    lifecycle: lifecycleSig,
    host: {
      on(event: string, listener: (payload: unknown) => void) {
        let set = eventListeners.get(event);
        if (!set) {
          set = new Set();
          eventListeners.set(event, set);
        }
        set.add(listener);
        return () => set!.delete(listener);
      },
      emit(event: string, payload: unknown) {
        eventListeners.get(event)?.forEach(fn => fn(payload));
      },
    },
    Storage: {
      _map: storageMap,
      getItem: async (key: string) => storageMap.get(key) ?? null,
      setItem: async (key: string, value: string) => {
        storageMap.set(key, value);
      },
      removeItem: async (key: string) => {
        storageMap.delete(key);
      },
    },
  };

  return {
    rt,
    resetRuntime() {
      runCleanups(rootCleanups);
      queued.clear();
      eventListeners = new Map();
      storageMap.clear();
      lifecycleSig.set('active');
    },
    setCallHandler(fn: (name: string, body: Record<string, unknown>) => Promise<unknown>) {
      callHandler = fn;
    },
    call(name: string, body: Record<string, unknown>) {
      return callHandler(name, body);
    },
    makeContext,
  };
});

vi.mock('./confirm-dialog', () => ({
  showNativeConfirm: vi.fn(async () => ({ action: 'cancel' })),
}));

vi.mock('nsh', () => ({
  signal: (...args: unknown[]) => (hoisted.rt.signal as any)(...args),
  computed: (...args: unknown[]) => (hoisted.rt.computed as any)(...args),
  effect: (...args: unknown[]) => (hoisted.rt.effect as any)(...args),
  batch: (...args: unknown[]) => (hoisted.rt.batch as any)(...args),
  untracked: (...args: unknown[]) => (hoisted.rt.untracked as any)(...args),
  cleanup: (...args: unknown[]) => (hoisted.rt.cleanup as any)(...args),
  lifecycle: () => hoisted.rt.lifecycle(),
  locale: () => 'en',
  platform: { os: 'macos', desktop: true },
  context: hoisted.makeContext,
  host: {
    params: { desktop: true },
    available: () => true,
    call: (name: string, body: Record<string, unknown> = {}) => hoisted.call(name, body),
    on: (event: string, listener: (payload: unknown) => void) => hoisted.rt.host.on(event, listener),
  },
  Storage: {
    getItem: (key: string) => hoisted.rt.Storage.getItem(key),
    setItem: (key: string, value: string) => hoisted.rt.Storage.setItem(key, value),
    removeItem: (key: string) => hoisted.rt.Storage.removeItem(key),
  },
}));

import {
  desktopHostPool,
  HostRuntimeProvider,
  installDesktopHostRuntimeResolver,
  observeHostRuntime,
  registerDesktopHostRuntimeFallback,
  runWithHostRuntime,
  useHostRuntime,
} from './desktop-host-pool';
import { createScopeLane } from './kit/scope';
import { app, captureHostOperation, captureHostRequest, createChat, createSession, epoch, refresh } from './state';
import type { Connection } from './model';

async function flushMicrotasks(rounds = 8) {
  for (let i = 0; i < rounds; i++) {
    await Promise.resolve();
  }
}

const localConn: Connection = {
  id: 'local',
  label: 'Local Mac',
  url: 'http://127.0.0.1:3456',
  lastUsedAt: 100,
  transport: 'direct',
};

const remoteConn: Connection = {
  id: 'remote-prod',
  label: 'Prod Direct',
  url: 'http://127.0.0.1:45678',
  lastUsedAt: 200,
  transport: 'direct',
};

function createMultiHostMock() {
  const calls: Array<{ name: string; body: Record<string, unknown> }> = [];
  const leases = new Map<string, { hostID: string; lease: string }>([
    ['local', { hostID: 'local', lease: 'lease-local-1' }],
    ['remote-prod', { hostID: 'remote-prod', lease: 'lease-remote-1' }],
  ]);
  const conns = new Map<string, Connection>([
    ['local', localConn],
    ['remote-prod', remoteConn],
  ]);
  let allowActivate = true;

  const handler = async (name: string, body: Record<string, unknown>): Promise<unknown> => {
    calls.push({ name, body });

    if (name === 'connection.activate') {
      if (!allowActivate) throw new Error('unknown_method: connection.activate');
      const id = String(body.id ?? '');
      const conn = conns.get(id);
      const scope = leases.get(id);
      if (!conn || !scope) throw new Error('connection_not_found');
      return {
        connection: conn,
        runtimeScope: scope,
        snapshot: {
          connections: [...conns.values()],
          selected: 'local',
          runtimeScope: leases.get('local') ?? null,
          leases: Object.fromEntries(leases.entries()),
        },
      };
    }

    if (name === 'connection.list') {
      return {
        connections: [...conns.values()],
        selected: 'local',
        runtimeScope: leases.get('local') ?? null,
        leases: Object.fromEntries(leases.entries()),
      };
    }

    if (name === 'runtime.stream' || name === 'runtime.stop') {
      return true;
    }

    if (name === 'runtime.request') {
      const expectedHost = body.expectedHost as { hostID?: string; lease?: string } | undefined;
      const hostID = expectedHost?.hostID ?? '';
      const path = String(body.path ?? '');
      const method = String(body.method ?? 'GET');

      if (hostID === 'local') {
        if (path === '/api/config/settings') {
          return {
            status: 200,
            body: {
              activeProjectId: 'proj-local',
              projects: [{ id: 'proj-local', name: 'Local Repo', path: '/Users/dev/local-repo' }],
            },
          };
        }
        if (path === '/api/gcode/session-index') {
          return {
            status: 200,
            body: {
              available: true,
              supportsTaskSettle: true,
              pinnedSessionIds: ['ses-local-1'],
              directories: [
                {
                  directory: '/Users/dev/local-repo',
                  sessions: [{ id: 'ses-local-1', title: 'Local Session', time: { updated: 1000 } }],
                },
              ],
            },
          };
        }
        if (path === '/api/gcode/assistants/snapshot') {
          return { status: 200, body: { enabled: true, assistants: [{ id: 'bot-local', name: 'Local Bot' }] } };
        }
        if (path === '/api/gcode/scheduled-tasks') {
          return { status: 200, body: { tasks: [], failedProjectIds: [] } };
        }
        if (path === '/api/session/active') {
          return { status: 200, body: { data: {} } };
        }
        if (path === '/api/session' && method === 'POST') {
          return { status: 200, body: { data: { id: 'ses-local-new', title: 'New Local' } } };
        }
        if (path === '/api/custom-ping') {
          return { status: 200, body: { from: 'local', lease: expectedHost?.lease } };
        }
      }

      if (hostID === 'remote-prod') {
        if (path === '/api/config/settings') {
          return {
            status: 200,
            body: {
              activeProjectId: 'proj-prod',
              projects: [{ id: 'proj-prod', name: 'Prod Service', path: '/srv/prod-service' }],
            },
          };
        }
        if (path === '/api/gcode/session-index') {
          return {
            status: 200,
            body: {
              available: true,
              supportsTaskSettle: false,
              pinnedSessionIds: ['ses-prod-1'],
              directories: [
                {
                  directory: '/srv/prod-service',
                  sessions: [{ id: 'ses-prod-1', title: 'Prod Debug', time: { updated: 2000 } }],
                },
              ],
            },
          };
        }
        if (path === '/api/gcode/assistants/snapshot') {
          return { status: 200, body: { enabled: false, assistants: [] } };
        }
        if (path === '/api/gcode/scheduled-tasks') {
          return {
            status: 200,
            body: {
              tasks: [
                { projectId: 'proj-prod', task: { id: 'task-prod-1', name: 'Nightly Check' } },
                { projectId: '', task: { id: 'task-global', name: 'Global reminder' } },
              ],
              failedProjectIds: [],
            },
          };
        }
        if (path === '/api/session/active') {
          return { status: 200, body: { data: {} } };
        }
        if (path === '/api/session' && method === 'POST') {
          return { status: 200, body: { data: { id: 'ses-prod-new', title: 'New Prod' } } };
        }
        if (path === '/api/custom-ping') {
          return { status: 200, body: { from: 'remote-prod', lease: expectedHost?.lease } };
        }
      }

      return { status: 404, body: { error: `unhandled ${hostID} ${path}` } };
    }

    return null;
  };

  return {
    calls,
    leases,
    conns,
    setAllowActivate(v: boolean) {
      allowActivate = v;
    },
    handler,
  };
}

describe('desktopHostPool multi-active HostRuntime pool', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    hoisted.resetRuntime();
    desktopHostPool.disposeAll();
    installDesktopHostRuntimeResolver();
  });

  afterEach(() => {
    desktopHostPool.disposeAll();
    hoisted.resetRuntime();
    vi.useRealTimers();
  });

  it('shares desktop Relay chats, isolates directories and repairs a silent running session', async () => {
    const mock = createMultiHostMock();
    mock.conns.set('local', { ...mock.conns.get('local')!, transport: 'relay' });
    let advanced = false, reads = 0;
    hoisted.setCallHandler(async (name, body) => {
      const path = String(body.path);
      if (name === 'runtime.request' && path === '/api/session/active') return { status: 200, body: { s: { type: 'running' } } };
      if (name === 'runtime.request' && path.startsWith('/api/session/s/')) {
        if (!path.includes('/message?')) return { status: 200, body: [] };
        reads++;
        return { status: 200, body: { data: [{ id: advanced ? 'new' : 'old', type: 'user', text: 'test' }] } };
      }
      if (name === 'runtime.request' && path.startsWith('/api/session/s?')) return { status: 200, body: { id: 's' } };
      return mock.handler(name, body);
    });
    const rt = desktopHostPool.getOrCreate('local');
    const release = rt.acquire(); await flushMicrotasks(40);
    const open = (directory = '/repo') => runWithHostRuntime(rt, () => createChat({ kind: 'session', id: 's', title: 'test', directory }));
    const streams = (name = 'runtime.stream') => mock.calls.filter(c => c.name === name && c.body.ownerID).map(c => c.body);
    const first = open(); await flushMicrotasks();
    const wire = streams()[0]!;
    hoisted.rt.host.emit('runtime.event', { ...wire, type: 'reconnected' });
    await vi.advanceTimersByTimeAsync(300);
    const second = open(); await vi.advanceTimersByTimeAsync(300);
    expect(streams()).toHaveLength(1);
    expect(second.streamState()).toBe('live');
    const other = open('/other'); await flushMicrotasks();
    expect(streams()[1]?.key).not.toBe(wire.key);
    const data = JSON.stringify({ type: 'session.text.delta', data: { sessionID: 's', assistantMessageID: 'm', ordinal: 0, delta: 'hello' } });
    hoisted.rt.host.emit('runtime.events', { ...wire, items: [data] });
    await vi.advanceTimersByTimeAsync(100);
    for (const chat of [first, second]) expect(chat.messages().some(m => m.id === 'm')).toBe(true);
    expect(other.messages().some(m => m.id === 'm')).toBe(false);
    first.active.set(false); other.active.set(false); await flushMicrotasks();
    expect(streams('runtime.stop').map(s => s.key)).toEqual([streams()[1]?.key]);
    expect(second.busy()).toBe(true);
    reads = 0;
    for (let i = 0; i < 50; i++) {
      hoisted.rt.host.emit('runtime.event', { ...wire, data });
      await vi.advanceTimersByTimeAsync(1000);
    }
    expect(reads).toBe(0);
    expect(streams()).toHaveLength(2);
    advanced = true;
    await vi.advanceTimersByTimeAsync(12000); expect(reads).toBe(0);
    await vi.advanceTimersByTimeAsync(12000); expect(reads).toBe(1);
    expect(second.messages().some(m => m.id === 'new')).toBe(true);
    hoisted.rt.host.emit('runtime.disconnected', wire);
    expect(second.streamState()).toBe('disconnected');
    hoisted.rt.host.emit('runtime.event', { ...wire, type: 'reconnected' });
    expect(second.streamState()).toBe('live');
    second.active.set(false); await flushMicrotasks();
    expect(streams('runtime.stop').filter(s => s.key === wire.key)).toHaveLength(1);
    release();
  });

  it('routes concurrent direct sessions by id, rejects retired tickets and separates reasoning modes', async () => {
    const mock = createMultiHostMock();
    hoisted.setCallHandler(mock.handler);
    const rt = desktopHostPool.getOrCreate('local');
    const release = rt.acquire(); await flushMicrotasks(40);
    const open = (id: string, reasoning = true) => runWithHostRuntime(rt, () => createChat(
      { kind: 'session', id, title: id, directory: '/repo' }, { includeReasoning: () => reasoning },
    ));
    const streams = () => mock.calls.filter(c => c.name === 'runtime.stream' && c.body.ownerID).map(c => c.body);
    const a = open('a'), b = open('b'); await flushMicrotasks(40);
    expect(streams()).toHaveLength(1);
    const wire = streams()[0]!;
    const send = (ticket: Record<string, unknown>, sessionID: string, id: string) => hoisted.rt.host.emit('runtime.event', {
      ...ticket, data: JSON.stringify({ type: 'session.text.delta', data: { sessionID, assistantMessageID: id, ordinal: 0, delta: 'hello' } }),
    });
    hoisted.rt.host.emit('runtime.event', { ...wire, type: 'reconnected' });
    send(wire, 'a', 'one'); send(wire, 'b', 'two');
    await vi.advanceTimersByTimeAsync(50);
    expect(a.messages().map(m => m.id)).toEqual(['one']);
    expect(b.messages().map(m => m.id)).toEqual(['two']);
    a.active.set(false); b.active.set(false);
    const next = open('c'); open('d', false); await flushMicrotasks(40);
    expect(new Set(streams().map(s => s.key)).size).toBe(3);
    send(wire, 'c', 'retired'); send(streams()[1]!, 'c', 'current');
    await vi.advanceTimersByTimeAsync(50);
    expect(next.messages().map(m => m.id)).toEqual(['current']);
    release();
  });

  it('maintains isolated projects, sessions, runtimeScope, streams, and scope lanes for two concurrent hosts', async () => {
    const mock = createMultiHostMock();
    hoisted.setCallHandler(mock.handler);

    const localRt = desktopHostPool.getOrCreate('local');
    const remoteRt = desktopHostPool.getOrCreate('remote-prod');

    const releaseLocal = localRt.acquire();
    const releaseRemote = remoteRt.acquire();
    await flushMicrotasks();

    expect(desktopHostPool.activeConnectionIds().sort()).toEqual(['local', 'remote-prod']);

    expect(localRt.runtimeScope()).toEqual({ hostID: 'local', lease: 'lease-local-1' });
    expect(remoteRt.runtimeScope()).toEqual({ hostID: 'remote-prod', lease: 'lease-remote-1' });

    expect(localRt.online()).toBe(true);
    expect(remoteRt.online()).toBe(true);
    expect(localRt.projects().map(p => p.id)).toEqual(['proj-local']);
    expect(remoteRt.projects().map(p => p.id)).toEqual(['proj-prod']);
    expect(localRt.sessions().map(s => s.id)).toEqual(['ses-local-1']);
    expect(remoteRt.sessions().map(s => s.id)).toEqual(['ses-prod-1']);
    expect(localRt.botsEnabled()).toBe(true);
    expect(remoteRt.botsEnabled()).toBe(false);
    expect(remoteRt.tasks().map(row => row.projectId)).toEqual(['proj-prod', '']);
    expect(localRt.sessionIndexPins()).toEqual(['ses-local-1']);
    expect(remoteRt.sessionIndexPins()).toEqual(['ses-prod-1']);

    // Verify independent SSE stream keys were opened for each host.
    const streamCalls = mock.calls.filter(c => c.name === 'runtime.stream');
    expect(streamCalls.map(c => c.body.key).sort()).toEqual(['global:local', 'global:remote-prod']);

    // Verify transparent routing of state.ts exports via runWithHostRuntime.
    expect(runWithHostRuntime(localRt, () => app.connection()?.id)).toBe('local');
    expect(runWithHostRuntime(remoteRt, () => app.connection()?.id)).toBe('remote-prod');
    expect(runWithHostRuntime(localRt, () => app.projects()[0]?.name)).toBe('Local Repo');
    expect(runWithHostRuntime(remoteRt, () => app.projects()[0]?.name)).toBe('Prod Service');
    expect(runWithHostRuntime(localRt, () => epoch())).toBe(localRt.epoch());

    // Verify createSession routes to the bound HostRuntimeInstance and carries workspaceId metadata.
    const createdRemote = await runWithHostRuntime(remoteRt, () =>
      createSession({ id: 'ws_prod_multi', name: 'Prod Combo', path: '/srv/prod-service', paths: ['/srv/prod-service', '/srv/prod-shared'] }),
    );
    expect(createdRemote.id).toBe('ses-prod-new');
    const createRemoteCall = mock.calls.find(c => c.name === 'runtime.request' && c.body.path === '/api/session' && c.body.method === 'POST');
    expect(createRemoteCall?.body.body).toEqual({
      id: expect.stringMatching(/^ses_[0-9a-f]{12}[0-9A-Za-z]{14}$/),
      location: { directory: '/srv/prod-service' },
      metadata: { gcode: { workspaceId: 'ws_prod_multi' } },
    });

    // Empty project ID omits metadata rather than sending an empty workspaceId.
    const createdUnregistered = await runWithHostRuntime(localRt, () =>
      createSession({ id: '', name: 'Loose Dir', path: '/tmp/loose' }),
    );
    expect(createdUnregistered.id).toBe('ses-local-new');
    const createLocalCall = mock.calls.filter(c => c.name === 'runtime.request' && c.body.path === '/api/session' && c.body.method === 'POST').at(-1);
    expect(createLocalCall?.body.body).toEqual({ id: expect.stringMatching(/^ses_[0-9a-f]{12}[0-9A-Za-z]{14}$/), location: { directory: '/tmp/loose' } });
    expect(createLocalCall?.body.body.id).not.toBe(createRemoteCall?.body.body.id);

    // Verify createScopeLane locks onto the HostRuntimeInstance captured at creation time,
    // even when later executed inside another host's context or after the other host is disposed.
    const localLane = runWithHostRuntime(localRt, () => createScopeLane());
    const remoteLane = runWithHostRuntime(remoteRt, () => createScopeLane());

    expect(localLane.current()).toBe(true);
    expect(remoteLane.current()).toBe(true);

    const localPing = await runWithHostRuntime(remoteRt, () => localLane.capture().request('/api/custom-ping'));
    expect(localPing).toEqual({ from: 'local', lease: 'lease-local-1' });

    const remotePing = await runWithHostRuntime(localRt, () => remoteLane.capture().request('/api/custom-ping'));
    expect(remotePing).toEqual({ from: 'remote-prod', lease: 'lease-remote-1' });

    // Verify HostRuntimeProvider NSH context routing.
    const fromProvider = HostRuntimeProvider({
      value: remoteRt,
      children: () => ({
        ctxId: useHostRuntime()?.connectionId,
        routedProject: app.projects()[0]?.id,
      }) as any,
    }) as unknown as { ctxId: string; routedProject: string };
    expect(fromProvider).toEqual({ ctxId: 'remote-prod', routedProject: 'proj-prod' });

    releaseLocal();
    releaseRemote();
  });

  it('shares a single HostRuntimeInstance across multiple windows via ref-counting with zero duplicate streams or fetches', async () => {
    const mock = createMultiHostMock();
    hoisted.setCallHandler(mock.handler);

    const rtA = desktopHostPool.getOrCreate('local');
    const rtB = desktopHostPool.getOrCreate('local');
    expect(rtA).toBe(rtB);

    const releaseWin1 = rtA.acquire();
    await flushMicrotasks();

    const activateCountAfterWin1 = mock.calls.filter(c => c.name === 'connection.activate').length;
    const streamCountAfterWin1 = mock.calls.filter(c => c.name === 'runtime.stream').length;
    const settingsCountAfterWin1 = mock.calls.filter(
      c => c.name === 'runtime.request' && c.body.path === '/api/config/settings',
    ).length;

    expect(rtA.refCount()).toBe(1);
    expect(activateCountAfterWin1).toBe(1);
    expect(streamCountAfterWin1).toBe(1);
    expect(settingsCountAfterWin1).toBe(1);

    // Second window acquires the same connection: zero extra activate, stream, or catalog fetches.
    const releaseWin2 = rtB.acquire();
    await flushMicrotasks();

    expect(rtA.refCount()).toBe(2);
    expect(mock.calls.filter(c => c.name === 'connection.activate')).toHaveLength(1);
    expect(mock.calls.filter(c => c.name === 'runtime.stream')).toHaveLength(1);
    expect(
      mock.calls.filter(c => c.name === 'runtime.request' && c.body.path === '/api/config/settings'),
    ).toHaveLength(1);

    // Releasing window 1 keeps the shared stream alive.
    releaseWin1();
    await flushMicrotasks();
    expect(rtA.refCount()).toBe(1);
    expect(mock.calls.filter(c => c.name === 'runtime.stop')).toHaveLength(0);
    expect(desktopHostPool.activeConnectionIds()).toEqual(['local']);

    // Idempotent duplicate release must not decrement refCount below 1.
    releaseWin1();
    expect(rtA.refCount()).toBe(1);

    // Releasing the last window stops only that connection's stream.
    releaseWin2();
    await flushMicrotasks();
    expect(rtA.refCount()).toBe(0);
    expect(desktopHostPool.activeConnectionIds()).toEqual([]);
    const stopCalls = mock.calls.filter(c => c.name === 'runtime.stop');
    expect(stopCalls).toHaveLength(1);
    expect(stopCalls[0]!.body).toEqual({
      key: 'global:local',
      expectedHost: { hostID: 'local', lease: 'lease-local-1' },
    });
  });

  it('isolates single-host disconnect and release without affecting other active hosts', async () => {
    const mock = createMultiHostMock();
    hoisted.setCallHandler(mock.handler);

    const localRt = desktopHostPool.getOrCreate('local');
    const remoteRt = desktopHostPool.getOrCreate('remote-prod');
    const releaseLocal = localRt.acquire();
    const releaseRemote = remoteRt.acquire();
    await flushMicrotasks();

    expect(localRt.online()).toBe(true);
    expect(remoteRt.online()).toBe(true);

    // Emit disconnect only for local host.
    hoisted.rt.host.emit('runtime.disconnected', {
      key: 'global:local',
      expectedHost: { hostID: 'local', lease: 'lease-local-1' },
      reason: 'unauthorized',
    });

    expect(localRt.online()).toBe(false);
    expect(localRt.authExpired()).toBe(true);
    // remote-prod remains online and unaffected.
    expect(remoteRt.online()).toBe(true);
    expect(remoteRt.authExpired()).toBe(false);

    // Releasing local stops only global:local and leaves remote-prod active.
    releaseLocal();
    await flushMicrotasks();
    expect(desktopHostPool.activeConnectionIds()).toEqual(['remote-prod']);
    expect(remoteRt.online()).toBe(true);
    expect(remoteRt.refCount()).toBe(1);

    // Host-scoped requests on remote-prod continue working seamlessly.
    const res = await runWithHostRuntime(remoteRt, () => captureHostRequest()('/api/custom-ping'));
    expect(res).toEqual({ from: 'remote-prod', lease: 'lease-remote-1' });

    releaseRemote();
  });

  it('auto-retires removed connections on syncConnections and keeps remaining hosts healthy', async () => {
    const mock = createMultiHostMock();
    hoisted.setCallHandler(mock.handler);

    const localRt = desktopHostPool.getOrCreate('local');
    const remoteRt = desktopHostPool.getOrCreate('remote-prod');
    const releaseLocal = localRt.acquire();
    const releaseRemote = remoteRt.acquire();
    await flushMicrotasks();

    const remoteOp = runWithHostRuntime(remoteRt, () => captureHostOperation());
    expect(remoteOp.current()).toBe(true);

    // Sync snapshot with remote-prod removed.
    desktopHostPool.syncConnections({
      connections: [localConn],
      selected: 'local',
      runtimeScope: { hostID: 'local', lease: 'lease-local-1' },
      leases: { local: { hostID: 'local', lease: 'lease-local-1' } },
    });
    await flushMicrotasks();

    expect(remoteRt.disposed()).toBe(true);
    expect(remoteRt.ready()).toBe(false);
    expect(remoteRt.runtimeScope()).toBeNull();
    expect(remoteOp.current()).toBe(false);
    expect(desktopHostPool.get('remote-prod')).toBeUndefined();
    expect(desktopHostPool.activeConnectionIds()).toEqual(['local']);

    // Local host remains completely unaffected.
    expect(localRt.disposed()).toBe(false);
    expect(localRt.online()).toBe(true);
    expect(localRt.projects().map(p => p.id)).toEqual(['proj-local']);

    releaseLocal();
    releaseRemote();
  });

  it('gracefully falls back to synced leases when older hosts do not implement connection.activate', async () => {
    const mock = createMultiHostMock();
    mock.setAllowActivate(false);
    hoisted.setCallHandler(mock.handler);

    desktopHostPool.syncConnections({
      connections: [localConn, remoteConn],
      selected: 'local',
      runtimeScope: { hostID: 'local', lease: 'lease-local-1' },
      leases: {
        local: { hostID: 'local', lease: 'lease-local-1' },
        'remote-prod': { hostID: 'remote-prod', lease: 'lease-remote-1' },
      },
    });

    const remoteRt = desktopHostPool.getOrCreate('remote-prod');
    const release = remoteRt.acquire();
    await flushMicrotasks();

    expect(remoteRt.ready()).toBe(true);
    expect(remoteRt.runtimeScope()).toEqual({ hostID: 'remote-prod', lease: 'lease-remote-1' });
    expect(remoteRt.projects().map(p => p.id)).toEqual(['proj-prod']);

    await runWithHostRuntime(remoteRt, () => refresh());
    expect(remoteRt.online()).toBe(true);

    release();
  });

  it('observeHostRuntime delivers only events matching its bound host', async () => {
    const mock = createMultiHostMock();
    hoisted.setCallHandler(mock.handler);

    const localRt = desktopHostPool.getOrCreate('local');
    const remoteRt = desktopHostPool.getOrCreate('remote-prod');
    const releaseLocal = localRt.acquire();
    const releaseRemote = remoteRt.acquire();
    await flushMicrotasks();

    const localChanges = vi.fn();
    const localEvents: string[] = [];
    const remoteEvents: string[] = [];

    const stopLocalObs = observeHostRuntime(localRt, localChanges, ev => localEvents.push(ev.type));
    const stopRemoteObs = observeHostRuntime(remoteRt, () => {}, ev => remoteEvents.push(ev.type));

    hoisted.rt.host.emit('runtime.event', {
      key: 'global:local',
      expectedHost: { hostID: 'local', lease: 'lease-local-1' },
      data: JSON.stringify({ type: 'gcode:session-index-changed' }),
    });

    hoisted.rt.host.emit('runtime.event', {
      key: 'global:remote-prod',
      expectedHost: { hostID: 'remote-prod', lease: 'lease-remote-1' },
      data: JSON.stringify({ type: 'gcode:project-order-changed' }),
    });

    expect(localEvents).toEqual(['gcode:session-index-changed']);
    expect(remoteEvents).toEqual(['gcode:project-order-changed']);

    await vi.advanceTimersByTimeAsync(150);
    expect(localChanges).toHaveBeenCalledTimes(1);

    stopLocalObs();
    stopRemoteObs();
    releaseLocal();
    releaseRemote();
  });

  it('bootstraps and syncs session unread independently per host and across multiple desktop windows', async () => {
    const baseMock = createMultiHostMock();
    let localUnread = {
      revision: 1,
      sessions: {
        'local-s1': { directory: '/local/app', unreadCount: 1, manual: false, hasError: false, revision: 1 },
      },
    };
    let remoteUnread = {
      revision: 1,
      sessions: {
        'remote-s1': { directory: '/srv/prod', unreadCount: 1, manual: true, hasError: false, revision: 1 },
      },
    };
    const unreadWrites: Array<{ hostID: string; path: string; body: unknown }> = [];

    hoisted.setCallHandler(async (name, body) => {
      if (name === 'runtime.request') {
        const expectedHost = body.expectedHost as { hostID?: string } | undefined;
        const hostID = expectedHost?.hostID ?? '';
        const reqPath = String(body.path ?? '');
        const method = String(body.method ?? 'GET');
        if (reqPath === '/api/gcode/session-unread' && method === 'GET') {
          return { status: 200, body: hostID === 'local' ? localUnread : remoteUnread };
        }
        if (reqPath.startsWith('/api/gcode/session-unread/') && method === 'PUT') {
          unreadWrites.push({ hostID, path: reqPath, body: body.body });
          const sid = decodeURIComponent(reqPath.slice('/api/gcode/session-unread/'.length));
          const reqBody = body.body as { unread?: boolean };
          if (hostID === 'local') {
            const nextRev = localUnread.revision + 1;
            localUnread = {
              revision: nextRev,
              sessions: {
                ...localUnread.sessions,
                [sid]: {
                  directory: '/local/app',
                  unreadCount: reqBody.unread ? 1 : 0,
                  manual: Boolean(reqBody.unread),
                  hasError: false,
                  revision: nextRev,
                },
              },
            };
            return { status: 200, body: localUnread };
          }
          const nextRev = remoteUnread.revision + 1;
          remoteUnread = {
            revision: nextRev,
            sessions: {
              ...remoteUnread.sessions,
              [sid]: {
                directory: '/srv/prod',
                unreadCount: reqBody.unread ? 1 : 0,
                manual: Boolean(reqBody.unread),
                hasError: false,
                revision: nextRev,
              },
            },
          };
          return { status: 200, body: remoteUnread };
        }
      }
      return baseMock.handler(name, body);
    });

    const localRt = desktopHostPool.getOrCreate('local');
    const remoteRt = desktopHostPool.getOrCreate('remote-prod');
    const releaseLocal1 = localRt.acquire();
    const releaseLocal2 = localRt.acquire();
    const releaseRemote = remoteRt.acquire();
    await flushMicrotasks(16);

    const localKey = JSON.stringify([localRt.epoch(), 'local']);
    const remoteKey = JSON.stringify([remoteRt.epoch(), 'remote-prod']);

    // Both hosts bootstrap unread independently; activating remote-prod never retires local.
    expect(localRt.attention.snapshot(localKey).unseenBySession).toEqual({ 'local-s1': 1 });
    expect(remoteRt.attention.snapshot(remoteKey).unseenBySession).toEqual({ 'remote-s1': 1 });

    // Closing one of two windows sharing the same host preserves unread sync for the remaining window.
    releaseLocal2();
    await flushMicrotasks();

    // Window 1 views local-s1 -> writes PUT unread:false to local host.
    localRt.attention.setViewedSession(localKey, 'local-s1', 'main');
    await flushMicrotasks(16);
    expect(unreadWrites).toContainEqual({
      hostID: 'local',
      path: '/api/gcode/session-unread/local-s1',
      body: { unread: false, expectedRevision: 1 },
    });
    expect(localRt.attention.snapshot(localKey).unseenBySession).toEqual({});
    // remote-prod remains untouched.
    expect(remoteRt.attention.snapshot(remoteKey).unseenBySession).toEqual({ 'remote-s1': 1 });

    // Unfocusing window 1 (viewer 'main' -> null) prevents auto-clearing new remote completions while unfocused.
    localRt.attention.setViewedSession(localKey, null, 'main');
    localUnread = {
      revision: 3,
      sessions: {
        'local-s1': { directory: '/local/app', unreadCount: 1, manual: false, hasError: false, revision: 3 },
      },
    };
    hoisted.rt.host.emit('runtime.event', {
      key: 'global:local',
      expectedHost: { hostID: 'local', lease: 'lease-local-1' },
      data: JSON.stringify({ type: 'gcode:session-unread-changed', properties: { revision: 3, occurredAt: 100 } }),
    });
    await flushMicrotasks(16);
    expect(localRt.attention.snapshot(localKey).unseenBySession).toEqual({ 'local-s1': 1 });

    // Refocusing window 1 on local-s1 acknowledges revision 3 on the Host.
    localRt.attention.setViewedSession(localKey, 'local-s1', 'main');
    await flushMicrotasks(16);
    expect(unreadWrites).toContainEqual({
      hostID: 'local',
      path: '/api/gcode/session-unread/local-s1',
      body: { unread: false, expectedRevision: 3 },
    });
    expect(localRt.attention.snapshot(localKey).unseenBySession).toEqual({});

    // Explicit mark unread writes PUT { unread: true } to the Host.
    localRt.attention.markSessionUnread(localKey, 'local-s1');
    await flushMicrotasks(16);
    expect(unreadWrites).toContainEqual({
      hostID: 'local',
      path: '/api/gcode/session-unread/local-s1',
      body: { unread: true },
    });
    expect(localRt.attention.snapshot(localKey).unseenBySession).toEqual({ 'local-s1': 1 });

    releaseLocal1();
    releaseRemote();
  });

  it('forwards lazy children getter and reactive host accessor through HostRuntimeProvider, and resolves fallback outside synchronous context', async () => {
    const mock = createMultiHostMock();
    hoisted.setCallHandler(mock.handler);

    const localRt = desktopHostPool.getOrCreate('local');
    const remoteRt = desktopHostPool.getOrCreate('remote-prod');
    const releaseLocal = localRt.acquire();
    const releaseRemote = remoteRt.acquire();
    await flushMicrotasks();

    // Verify HostRuntimeProvider does not eagerly read props.children before pushing context.
    let currentRuntime: typeof localRt | null = null;
    const providerProps = {
      value: () => currentRuntime,
      get children() {
        return (() => ({
          initialId: useHostRuntime()?.connectionId ?? null,
          readNow: () => ({
            id: useHostRuntime()?.connectionId ?? null,
            sessions: app.sessions().map(s => s.id),
          }),
        })) as any;
      },
    };
    const rendered = HostRuntimeProvider(providerProps) as unknown as {
      initialId: string | null;
      readNow: () => { id: string | null; sessions: string[] };
    };
    expect(rendered.initialId).toBeNull();

    // Switching the reactive accessor transitions HostRuntimeContext consumers without remounting.
    currentRuntime = remoteRt;
    const insideAfterSwitch = HostRuntimeProvider({
      value: () => currentRuntime,
      children: (() => ({
        id: useHostRuntime()?.connectionId ?? null,
        sessions: app.sessions().map(s => s.id),
      })) as any,
    }) as unknown as { id: string | null; sessions: string[] };
    expect(insideAfterSwitch).toEqual({ id: 'remote-prod', sessions: ['ses-prod-1'] });

    // Outside synchronous HostRuntimeProvider, registered fallback resolves the active desktop host,
    // while explicit runWithHostRuntime still takes precedence.
    expect(useHostRuntime()).toBeNull();
    const unregister = registerDesktopHostRuntimeFallback(() => localRt);
    try {
      expect(useHostRuntime()?.connectionId).toBe('local');
      expect(epoch()).toBe(localRt.epoch());
      expect(runWithHostRuntime(remoteRt, () => useHostRuntime()?.connectionId)).toBe('remote-prod');
    } finally {
      unregister();
    }
    expect(useHostRuntime()).toBeNull();

    releaseLocal();
    releaseRemote();
  });

  it('applies live gcode:session-metadata and session.renamed immediately and preserves them across in-flight session-index refreshes', async () => {
    const baseMock = createMultiHostMock();
    let releaseIndexFetch: (() => void) | null = null;
    let blockNextIndex = false;

    hoisted.setCallHandler(async (name, body) => {
      if (name === 'runtime.request' && body.path === '/api/gcode/session-index' && blockNextIndex) {
        blockNextIndex = false;
        await new Promise<void>(resolve => {
          releaseIndexFetch = resolve;
        });
      }
      return baseMock.handler(name, body);
    });

    const localRt = desktopHostPool.getOrCreate('local');
    const releaseLocal = localRt.acquire();
    await flushMicrotasks(24);

    expect(localRt.sessions().find(s => s.id === 'ses-local-1')?.title).toBe('Local Session');

    // Start a session-index refresh, then emit live gcode:session-metadata while the HTTP read is still in flight.
    blockNextIndex = true;
    const inflight = localRt.refresh();
    await flushMicrotasks(24);

    const deadline = Date.now() + 60_000;
    hoisted.rt.host.emit('runtime.event', {
      key: 'global:local',
      expectedHost: { hostID: 'local', lease: 'lease-local-1' },
      data: JSON.stringify({
        type: 'gcode:session-metadata',
        properties: {
          sessionID: 'ses-local-1',
          metadata: { gcode: { titleRefresh: { isGenerating: true, generationExpiresAt: deadline } } },
        },
      }),
    });

    expect(localRt.sessions().find(s => s.id === 'ses-local-1')?.metadata).toMatchObject({
      gcode: { titleRefresh: { isGenerating: true, generationExpiresAt: deadline } },
    });

    // When the stale in-flight session-index response completes, live metadata must remain intact.
    releaseIndexFetch?.();
    await inflight;
    expect(localRt.sessions().find(s => s.id === 'ses-local-1')?.metadata).toMatchObject({
      gcode: { titleRefresh: { isGenerating: true, generationExpiresAt: deadline } },
    });

    // Completion events update the title and clear isGenerating immediately.
    hoisted.rt.host.emit('runtime.event', {
      key: 'global:local',
      expectedHost: { hostID: 'local', lease: 'lease-local-1' },
      data: JSON.stringify({
        type: 'session.renamed',
        properties: { sessionID: 'ses-local-1', title: 'AI 摘要完成' },
      }),
    });
    hoisted.rt.host.emit('runtime.event', {
      key: 'global:local',
      expectedHost: { hostID: 'local', lease: 'lease-local-1' },
      data: JSON.stringify({
        type: 'gcode:session-metadata',
        properties: { sessionID: 'ses-local-1', metadata: { gcode: { titleRefresh: {} } } },
      }),
    });

    const settled = localRt.sessions().find(s => s.id === 'ses-local-1');
    expect(settled?.title).toBe('AI 摘要完成');
    expect((settled?.metadata?.gcode as { titleRefresh?: { isGenerating?: unknown } } | undefined)?.titleRefresh?.isGenerating).toBeUndefined();

    blockNextIndex = true;
    const stale = localRt.refresh();
    await flushMicrotasks(24);
    const announce = (lease: string, archivedAt: number) => hoisted.rt.host.emit('runtime.event', {
      key: 'global:local', expectedHost: { hostID: 'local', lease },
      data: JSON.stringify({ type: 'gcode:session-index-changed', properties: {
        sessionID: 'ses-local-1', directory: '/Users/dev/local-repo', archivedAt,
        session: archivedAt ? undefined : { id: 'ses-local-1', title: 'Restored', directory: '/Users/dev/local-repo', time: { updated: 2000 } },
      } }),
    });
    announce('retired-lease', 123);
    expect(localRt.sessions()).toHaveLength(1);
    announce('lease-local-1', 123);
    expect(localRt.sessions()).toEqual([]);
    releaseIndexFetch?.();
    await stale;
    expect(localRt.sessions()).toEqual([]);
    announce('lease-local-1', 0);
    expect(localRt.sessions().map(row => row.title)).toEqual(['Restored']);

    releaseLocal();
  });

  it('delivers global:<connectionId> gcode:session-order-changed and batched runtime.events to createRuntimeEvent on desktop', async () => {
    const mock = createMultiHostMock();
    hoisted.setCallHandler(mock.handler);
    const { createRuntimeEvent } = await import('./kit/primitives');
    const localRt = desktopHostPool.getOrCreate('local');
    const remoteRt = desktopHostPool.getOrCreate('remote-prod');
    const releaseLocal = localRt.acquire();
    const releaseRemote = remoteRt.acquire();
    await flushMicrotasks();

    const received: string[] = [];
    const activeHost = hoisted.rt.signal(localRt);
    const unregister = registerDesktopHostRuntimeFallback(() => activeHost());
    try {
      createRuntimeEvent({ events: ['gcode:session-order-changed', 'reconnected'], debounceMs: 0 }, events => {
        received.push(...events.map(e => e.type));
      });

      // Single runtime.event on global:local arrives normalized as 'global'.
      hoisted.rt.host.emit('runtime.event', {
        key: 'global:local',
        expectedHost: { hostID: 'local', lease: 'lease-local-1' },
        data: JSON.stringify({ type: 'gcode:session-order-changed', properties: { occurredAt: 100 } }),
      });
      // Batched runtime.events on global:local also arrives.
      hoisted.rt.host.emit('runtime.events', {
        key: 'global:local',
        expectedHost: { hostID: 'local', lease: 'lease-local-1' },
        items: [JSON.stringify({ type: 'gcode:session-order-changed', properties: { occurredAt: 200 } })],
      });
      // Another host's event is isolated and not delivered to the local window subscriber.
      hoisted.rt.host.emit('runtime.event', {
        key: 'global:remote-prod',
        expectedHost: { hostID: 'remote-prod', lease: 'lease-remote-1' },
        data: JSON.stringify({ type: 'gcode:session-order-changed', properties: { occurredAt: 300 } }),
      });

      expect(received).toEqual(['gcode:session-order-changed', 'gcode:session-order-changed']);
    } finally {
      unregister();
      releaseLocal();
      releaseRemote();
    }
  });

  it('hydrates persisted model/agent catalog into nativeCatalogCache when activating a desktop host', async () => {
    const { nativeCatalogCache } = await import('./catalog-cache');
    const { catalogHydrationRevision, stableCatalogScope } = await import('./catalog-persistence');
    nativeCatalogCache.clear();

    const hydratedConn = { ...localConn, id: 'cold-local', authorizationID: 'auth-cold-hydrate' };
    const scope = stableCatalogScope(hydratedConn)!;
    const partitionKey = JSON.stringify([hydratedConn.id, hydratedConn.authorizationID]);
    const storageKey = `nsh:catalog-cache:v2:${encodeURIComponent(partitionKey)}`;
    hoisted.rt.Storage._map.set(
      storageKey,
      JSON.stringify({
        version: 1,
        savedAt: Date.now(),
        scopes: {
          [scope]: {
            preferences: {
              recentModels: [{ providerID: 'codex', modelID: 'gpt-6.2-sol', variant: 'high' }],
            },
            directories: {
              '/local/app': {
                updatedAt: Date.now(),
                providers: {
                  providers: [{ id: 'codex', name: 'Codex', models: { 'gpt-6.2-sol': { id: 'gpt-6.2-sol', name: 'GPT-6.2 Sol' } } }],
                  partial: false,
                  complete: true,
                },
                agents: [{ id: 'build', name: 'build', displayName: 'Build', mode: 'primary' }],
              },
            },
            sessions: {},
          },
        },
      }),
    );

    const revBefore = catalogHydrationRevision();
    const baseMock = createMultiHostMock();
    hoisted.setCallHandler(async (name, body) => {
      if (name === 'connection.activate' && body.id === hydratedConn.id) {
        return {
          connection: hydratedConn,
          runtimeScope: { hostID: hydratedConn.id, lease: 'lease-cold-1' },
        };
      }
      return baseMock.handler(name, body);
    });

    const coldRt = desktopHostPool.getOrCreate(hydratedConn.id);
    const releaseCold = coldRt.acquire();
    await flushMicrotasks(16);

    expect(catalogHydrationRevision()).toBeGreaterThan(revBefore);
    expect(nativeCatalogCache.peek(JSON.stringify([scope, null, 'preferences']))).toEqual({
      recentModels: [{ providerID: 'codex', modelID: 'gpt-6.2-sol', variant: 'high' }],
    });
    expect(nativeCatalogCache.peek(JSON.stringify([scope, '/local/app', 'providers']))).toMatchObject({
      complete: true,
      partial: false,
      providers: [{ id: 'codex', name: 'Codex' }],
    });
    expect(nativeCatalogCache.peek(JSON.stringify([scope, '/local/app', 'agents']))).toEqual([
      { id: 'build', name: 'build', displayName: 'Build', mode: 'primary' },
    ]);

    releaseCold();
  });

  it('re-binds reactive hostRuntime subscribers when a pending or disposed connection appears in syncConnections', async () => {
    const mock = createMultiHostMock();
    let localRegistered = false;
    hoisted.setCallHandler(async (name, body) => {
      if (!localRegistered && name === 'connection.activate' && body.id === 'local') {
        throw new Error('connection not found');
      }
      if (!localRegistered && name === 'connection.list') {
        return { connections: [], selected: null, runtimeScope: null, leases: {} };
      }
      return mock.handler(name, body);
    });

    const boundId = hoisted.rt.signal<string | null>('local');
    const hostRuntime = hoisted.rt.computed(() => {
      const id = boundId();
      return id ? desktopHostPool.getOrCreate(id) : null;
    });
    const observed: Array<ReturnType<typeof desktopHostPool.getOrCreate>> = [];
    hoisted.rt.effect(() => {
      const rt = hostRuntime();
      if (!rt) return;
      observed.push(rt);
      const release = rt.acquire();
      hoisted.rt.cleanup(() => release());
    });

    await flushMicrotasks(24);
    const initialRt = observed[0];
    expect(initialRt).toBeDefined();
    // Pending runtime was disposed after initial empty connection.list fallback.
    expect(initialRt!.disposed()).toBe(true);
    expect(initialRt!.connection()).toBeNull();
    // No infinite recreation loop while `local` is still absent.
    expect(observed).toHaveLength(1);

    // Local server finishes booting and registers `local` in native store.
    localRegistered = true;
    desktopHostPool.syncConnections({
      connections: [localConn],
      selected: 'local',
      runtimeScope: { hostID: 'local', lease: 'lease-local-1' },
      leases: { local: { hostID: 'local', lease: 'lease-local-1' } },
    });
    await flushMicrotasks(24);

    const revivedRt = hostRuntime();
    expect(revivedRt).not.toBeNull();
    expect(revivedRt).not.toBe(initialRt);
    expect(revivedRt!.disposed()).toBe(false);
    expect(revivedRt!.connection()?.id).toBe('local');
    expect(revivedRt!.online()).toBe(true);
    expect(revivedRt!.projects().map(p => p.id)).toEqual(['proj-local']);
    expect(observed).toHaveLength(2);
  });

  it('syncs sessionIndexPins across gcode:session-index-changed events and hydrates older pinned sessions missing from directory heads', async () => {
    const baseMock = createMultiHostMock();
    let serverPins = ['ses-local-1'];
    let revision = 1;

    hoisted.setCallHandler(async (name, body) => {
      if (name === 'runtime.request') {
        const expectedHost = body.expectedHost as { hostID?: string } | undefined;
        const reqPath = String(body.path ?? '');
        if (expectedHost?.hostID === 'local' && reqPath.startsWith('/api/gcode/session-index')) {
          if (reqPath === '/api/gcode/session-index/session/ses-old-mobile-pin') {
            return {
              status: 200,
              body: {
                available: true,
                session: {
                  id: 'ses-old-mobile-pin',
                  title: 'Older Mobile Pinned Session',
                  directory: '/Users/dev/local-repo',
                  time: { created: 100, updated: 200 },
                },
              },
            };
          }
          if (reqPath === '/api/gcode/session-index' || reqPath.startsWith('/api/gcode/session-index?')) {
            return {
              status: 200,
              body: {
                available: true,
                contentTag: `tag-v${revision}`,
                supportsTaskSettle: true,
                pinnedSessionIds: serverPins,
                directories: [
                  {
                    directory: '/Users/dev/local-repo',
                    sessions: [{ id: 'ses-local-1', title: 'Local Session', time: { updated: 1000 } }],
                  },
                ],
              },
            };
          }
        }
      }
      return baseMock.handler(name, body);
    });

    const localRt = desktopHostPool.getOrCreate('local');
    const release = localRt.acquire();
    await flushMicrotasks(24);
    expect(localRt.sessionIndexPins()).toEqual(['ses-local-1']);

    // Another client (e.g. mobile) pins an older session outside the head page and unpins ses-local-1.
    serverPins = ['ses-old-mobile-pin'];
    revision = 2;
    hoisted.rt.host.emit('runtime.event', {
      key: 'global:local',
      expectedHost: { hostID: 'local', lease: 'lease-local-1' },
      data: JSON.stringify({ type: 'gcode:session-index-changed', properties: { revision: 2, occurredAt: 2000 } }),
    });
    await vi.advanceTimersByTimeAsync(400);
    await flushMicrotasks(24);

    expect(localRt.sessionIndexPins()).toEqual(['ses-old-mobile-pin']);
    expect(localRt.sessions().map(s => s.id)).toContain('ses-old-mobile-pin');
    expect(localRt.sessions().find(s => s.id === 'ses-old-mobile-pin')?.title).toBe('Older Mobile Pinned Session');

    // Mobile unpins it; desktop clears it on the next index event without local resurrection.
    serverPins = [];
    revision = 3;
    hoisted.rt.host.emit('runtime.event', {
      key: 'global:local',
      expectedHost: { hostID: 'local', lease: 'lease-local-1' },
      data: JSON.stringify({ type: 'gcode:session-index-changed', properties: { revision: 3, occurredAt: 3000 } }),
    });
    await vi.advanceTimersByTimeAsync(400);
    await flushMicrotasks(24);

    expect(localRt.sessionIndexPins()).toEqual([]);

    release();
  });
});
