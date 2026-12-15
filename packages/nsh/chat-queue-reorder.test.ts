import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';
import ts from 'typescript';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { inboxDraft, stoppedInboxDraft, planInboxReorder } from './inbox';
import type { Row } from './model';
import { captureIssuedStream, issuedStream, resetIssuedStreams } from './tests/session-stream-fixture';

const directory = path.dirname(fileURLToPath(import.meta.url));
const harness = vi.hoisted(() => ({
  listeners: new Map<string, Set<(payload: unknown) => void>>(),
  cleanups: [] as Array<() => void>,
  effects: [] as Array<() => void | (() => void)>,
  disposers: [] as Array<() => void>,
  lifecycle: 'active',
  locale: 'en-US',
  call: vi.fn(),
  storage: new Map<string, string>(),
  getItem: vi.fn(),
  setItem: vi.fn(),
}));

vi.mock('nsh', () => ({
  batch: <T,>(work: () => T) => work(),
  Storage: { getItem: harness.getItem, setItem: harness.setItem },
  signal: <T,>(initial: T) => {
    let value = initial;
    return Object.assign(() => value, { set: (next: T) => { value = next; } });
  },
  lifecycle: () => harness.lifecycle,
  locale: () => harness.locale,
  untracked: <T,>(work: () => T) => work(),
  effect: (work: () => void | (() => void)) => {
    harness.effects.push(work);
    const stop = work();
    if (stop) harness.disposers.push(stop);
  },
  cleanup: (work: () => void) => harness.cleanups.push(work),
  host: {
    available: () => true,
    call: harness.call,
    on: (name: string, work: (payload: unknown) => void) => {
      const listeners = harness.listeners.get(name) ?? new Set();
      listeners.add(work);
      harness.listeners.set(name, listeners);
      return () => { listeners.delete(work); };
    },
  },
}));

const emit = (type: string, body: Record<string, unknown>, key = 'chat') => {
  for (const listener of harness.listeners.get('runtime.event') ?? []) {
    listener({ ...issuedStream(harness.call, key), data: JSON.stringify({ type, data: body }) });
  }
};
const flush = async () => {
  for (let i = 0; i < 40; i++) await Promise.resolve();
};
const target = { kind: 'session' as const, id: 's', title: 'Session', directory: '/repo' };
const fixtureScope = { hostID: 'one', lease: 'one-lease' };

let handle: (path: string, method: string, body: unknown) => unknown;

beforeEach(() => {
  vi.resetModules();
  vi.useFakeTimers();
  harness.lifecycle = 'active';
  harness.locale = 'en-US';
  resetIssuedStreams(harness.call);
  harness.listeners.clear();
  harness.cleanups = [];
  harness.effects = [];
  harness.disposers = [];
  harness.storage.clear();
  harness.getItem.mockReset().mockImplementation(async (key: string) => harness.storage.get(key) ?? null);
  harness.setItem.mockReset().mockImplementation(async (key: string, value: string) => { harness.storage.set(key, value); });
  handle = (reqPath) => {
    if (reqPath === '/api/debug/location') return [];
    if (reqPath.includes('/message?')) return { data: [] };
    if (reqPath === '/api/session/active') return { s: { type: 'running' } };
    if (/^\/api\/session\/[^/?]+\?/.test(reqPath)) return { id: 's' };
    if (reqPath.includes('/inbox?') || reqPath.includes('/form?') || reqPath.includes('/permission/request?')) return [];
    return null;
  };
  harness.call.mockReset().mockImplementation(async (name: string, input?: Record<string, unknown>) => {
    if (name === 'runtime.stream') captureIssuedStream(harness.call, input ?? {});
    if (name === 'connection.list') return { connections: [{ id: 'one', url: 'https://host.example', label: 'Host', lastUsedAt: 0 }], selected: 'one', runtimeScope: fixtureScope };
    if (name === 'runtime.request') {
      const value = await handle(String(input?.path ?? ''), String(input?.method ?? 'GET'), input?.body);
      return { status: 200, body: value };
    }
    return true;
  });
});

afterEach(() => {
  for (const stop of harness.disposers) stop();
  for (const stop of harness.cleanups) stop();
  vi.clearAllTimers();
  vi.useRealTimers();
});

const queueRow = (id: string, text: string, extra?: Record<string, unknown>): Row => ({
  id,
  sessionID: 's',
  type: 'user',
  delivery: 'queue',
  payload: { text, ...extra },
});

describe('planInboxReorder & inboxDraft', () => {
  it('compares the original follow-up IDs for swaps, downward moves, upward moves, and mixed steer rows', () => {
    const a = queueRow('a', 'A');
    const b = queueRow('b', 'B');
    const c = queueRow('c', 'C');
    const d = queueRow('d', 'D');
    const steer: Row = { id: 'st', sessionID: 's', type: 'user', delivery: 'steer', payload: { text: 'Steer' } };

    const swap = planInboxReorder([a, b], 'a', 'b');
    expect(swap?.targetQueue.map(i => i.id)).toEqual(['b', 'a']);

    const down = planInboxReorder([a, b, c], 'a', 'c');
    expect(down?.targetQueue.map(i => i.id)).toEqual(['b', 'c', 'a']);

    const up = planInboxReorder([a, b, c], 'c', 'a');
    expect(up?.targetQueue.map(i => i.id)).toEqual(['c', 'a', 'b']);

    const mid = planInboxReorder([a, b, c, d], 'c', 'b');
    expect(mid?.targetQueue.map(i => i.id)).toEqual(['a', 'c', 'b', 'd']);

    // Steering item remains anchored in place while queued items reorder around it
    const mixed = planInboxReorder([steer, a, b], 'a', 'b');
    expect(mixed?.reorderedAll.map(i => i.id)).toEqual(['st', 'b', 'a']);

    expect(mixed?.expectedIDs).toEqual(['a', 'b']);
    const suspended = { ...c, suspended: true };
    expect(planInboxReorder([a, suspended, b], 'a', 'c')).toBeNull();
    expect(planInboxReorder([a, suspended, b], 'b', 'a')?.reorderedAll.map(i => i.id)).toEqual(['b', 'c', 'a']);

    // Invalid / no-op cases
    expect(planInboxReorder([a, b], 'a', 'a')).toBeNull();
    expect(planInboxReorder([a], 'a', 'b')).toBeNull();
    expect(planInboxReorder([steer, a], 'st', 'a')).toBeNull();
  });

  it('keeps slash commands in edited and stopped drafts with attachments', () => {
    const goal = queueRow('x', 'fix', { name: 'goal', draftText: '/goal fix', files: [{ uri: 'file:///repo/file', name: 'file' }] });
    const command = queueRow('y', '[command:test] text', { draftText: '/test text' });
    const scope = { directory: '/repo', sessions: [] };
    expect(inboxDraft(goal, scope).text).toBe('/goal fix');
    expect(inboxDraft(command, scope).text).toBe('/test text');
    const restored = stoppedInboxDraft([goal, command], { text: '', files: [], references: [] }, scope);
    expect(restored.text).toBe('/goal fix\n\n/test text');
    expect(restored.files[0]?.uri).toBe('file:///repo/file');
  });
});

describe('createChat().reorderInbox', () => {
  async function openSession(onQueueError = vi.fn()) {
    const state = await import('./state');
    await state.loadConnections();
    const chat = state.createChat(target, { onQueueError });
    await chat.draftReady;
    await flush();
    return { chat, onQueueError };
  }

  it.each(['down', 'up', 'stale', 'consumed', 'lost-response'])('moves original IDs once and refreshes after %s', async scenario => {
    const items = [
      queueRow('q1', 'goal', { draftText: '/goal goal', name: 'goal', files: [{ uri: 'file:///a' }], metadata: { custom: 1 } }),
      queueRow('q2', 'second'), queueRow('q3', 'third'),
    ];
    let server = [...items];
    const ops: unknown[] = [];
    const up = scenario === 'up';
    const activeID = up ? 'q3' : 'q1', overID = up ? 'q1' : 'q3';
    handle = (path, method, body) => {
      if (method !== 'GET') ops.push([method, path.split('?')[0], body]);
      if (path.includes('/inbox?')) {
        if (method === 'GET') return [...server];
        if (method === 'PATCH') {
          if (scenario === 'stale') throw new Error('queue changed');
          if (scenario === 'consumed') {
            server.shift();
            emit('session.inbox.delivered', { sessionID: 's', inboxID: 'q1' });
            throw new Error('consumed');
          }
          server = up ? [items[2]!, items[0]!, items[1]!] : [items[1]!, items[2]!, items[0]!];
          if (scenario === 'lost-response') throw new Error('timeout');
          return true;
        }
      }
      if (path === '/api/session/active') return { s: { type: 'running' } };
      if (/^\/api\/session\/s\?/.test(path)) return { id: 's' };
      return [];
    };
    const { chat, onQueueError } = await openSession();
    const success = up || scenario === 'down';
    expect(await chat.reorderInbox(activeID, overID)).toBe(success);
    expect(onQueueError).toHaveBeenCalledTimes(success ? 0 : 1);
    expect(ops).toEqual([['PATCH', '/api/session/s/inbox', { expectedIDs: ['q1','q2','q3'], activeID, overID }]]);
    expect(chat.inbox()).toEqual(server);
  });

  it('reconciles another device’s change and preserves the last confirmed order on a failed reorder and refresh', async () => {
    let server = [queueRow('a', 'A'), queueRow('b', 'B')];
    let offline = false;
    handle = (path, method) => {
      if (path.includes('/inbox?')) {
        if (offline || method !== 'GET') { offline = true; throw new Error('offline'); }
        return [...server];
      }
      if (path === '/api/session/active') return { s: { type: 'running' } };
      if (/^\/api\/session\/s\?/.test(path)) return { id: 's' };
      return [];
    };
    const { chat } = await openSession();
    expect(chat.inbox()).toEqual(server);
    for (const listener of harness.listeners.get('runtime.event') ?? []) listener({ ...issuedStream(harness.call), type: 'reconnected' });
    await vi.advanceTimersByTimeAsync(700);
    server = [...server].reverse();
    emit('session.inbox.changed', { sessionID: 's' });
    await vi.advanceTimersByTimeAsync(700);
    expect(chat.inbox()).toEqual(server);
    expect(await chat.reorderInbox('b', 'a')).toBe(false);
    expect(chat.inbox()).toEqual(server);
  });

  it('blocks reorderInbox when compaction barrier or read-only subagent is active', async () => {
    const serverInbox: Row[] = [queueRow('q1', 'First'), queueRow('q2', 'Second')];
    const mutations: string[] = [];
    handle = (reqPath, method) => {
      if (method !== 'GET') mutations.push(`${method} ${reqPath}`);
      if (reqPath.includes('/inbox?') && method === 'GET') return [...serverInbox];
      if (reqPath === '/api/session/active') return { s: { type: 'running' } };
      if (/^\/api\/session\/s\?/.test(reqPath)) return { id: 's', parentID: 'parent_1' };
      return [];
    };

    const { chat } = await openSession();
    expect(await chat.reorderInbox('q1', 'q2')).toBe(false);
    expect(mutations).toEqual([]);
  });
});

describe('NativeChatQueue PC & Mobile drag-to-reorder UI', () => {
  type Node = { type: unknown; props: Record<string, any>; children: unknown[] };
  const jsx = (type: unknown, props: Node['props'], ...children: unknown[]): Node => ({ type, props: props ?? {}, children });
  const transpile = (file: string) => ts.transpileModule(readFileSync(path.join(directory, file), 'utf8'), {
    fileName: file,
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2023, jsx: ts.JsxEmit.React, jsxFactory: 'jsx', jsxFragmentFactory: 'Fragment' },
  }).outputText;

  function mountQueue(options: { os: 'macos' | 'windows' | 'ios' | 'android'; desktop: boolean; items?: Row[]; reorderInbox?: ReturnType<typeof vi.fn>; zoom?: () => number }) {
    const cleanups: Array<() => void> = [];
    const hapticsImpact = vi.fn();
    const makeSignal = <T,>(initial: T) => {
      let value = initial;
      return Object.assign(() => value, { set(next: T) { value = next; } });
    };
    const nshStub = {
      batch: (fn: () => void) => fn(),
      cleanup: (fn: () => void) => { cleanups.push(fn); },
      colorScheme: () => 'dark',
      computed: <T,>(fn: () => T) => fn,
      effect: (fn: () => void) => fn(),
      lifecycle: () => 'active',
      Overlay: 'Overlay',
      platform: { os: options.os, desktop: options.desktop },
      reduceMotion: () => false,
      Scroll: 'Scroll',
      setColorScheme: () => {},
      signal: makeSignal,
      Text: 'Text',
      token: (name: string) => `token:${name}`,
      untracked: <T,>(fn: () => T) => fn(),
      View: 'View',
    };
    const themeExports = {} as Record<string, unknown>;
    vm.runInNewContext(transpile('desktop-theme.ts'), {
      exports: themeExports,
      module: { exports: themeExports },
      require(id: string) {
        if (id === 'nsh') return nshStub;
        if (id === './glass-surface') return { hasMacGlass: () => options.os === 'macos' };
        if (id === './shared/lib/theme/baseTextColors') return { withBaseTextFloor: (c: string) => c };
        if (id === './appearance') return { nativeAgentPaletteTokens: () => ({}), nativeAppearance: { current: () => null } };
        throw new Error(`Unexpected desktop-theme import: ${id}`);
      },
    });
    const dragExports = {} as Record<string, unknown>;
    vm.runInNewContext(transpile('projects-order-touch.ts'), {
      exports: dragExports,
      module: { exports: dragExports },
      setTimeout,
      clearTimeout,
      require(id: string) { throw new Error(`Unexpected import: ${id}`); },
    });
    const queueExports = {} as typeof import('./chat-queue');
    vm.runInNewContext(transpile('chat-queue.tsx'), {
      exports: queueExports,
      module: { exports: queueExports },
      jsx,
      Fragment: 'Fragment',
      If: 'If',
      Each: 'Each',
      require(id: string) {
        if (id === './glass-surface') return { hasMacGlass: () => options.os === 'macos' };
        if (id === 'nsh' || id === './appearance-colors') return nshStub;
        if (id === 'nsh/base') return { Button: 'Button' };
        if (id === 'nsh/mobile') return { Haptics: { impact: hapticsImpact } };
        if (id === './shared/lib/messages/references/detect') return { buildMessageReferenceParts: () => null };
        if (id === './shared/stores/composerQuotes') return { splitQuotedConversationMessage: () => null };
        if (id === './appearance') return { nativeAppearance: { current: () => null } };
        if (id === './attachment-presentation') return { nativeAttachmentImage: () => false, nativeAttachmentName: () => '' };
        if (id === './composer-attachments') return { restoreAttachmentCitations: (s: string) => s };
        if (id === './composer-inline-chips') return { referenceChipColors: () => ({ primary: '#4C9DF3', skill: '#A3BE8C' }) };
        if (id === './desktop-theme') return themeExports;
        if (id === './i18n') return { t: (key: string) => key };
        if (id === './model') return {
          list: (v: unknown) => (Array.isArray(v) ? v : []),
          record: (v: unknown) => (v && typeof v === 'object' ? v : {}),
          text: (v: unknown) => (typeof v === 'string' ? v : ''),
        };
        if (id === './message-references') return {
          nativeReferenceLabel: () => '',
          stripNativeSessionMentionInstruction: (s: string) => s,
          nativeSessionMentionsFromText: () => ({}),
          nativeMessageReferenceContext: () => ({}),
        };
        if (id === './projects-order-touch') return dragExports;
        if (id === './Icon') return { Icon: 'Icon' };
        if (id === './agent-avatar') return { NativeAgentAvatar: 'NativeAgentAvatar' };
        throw new Error(`Unexpected chat-queue import: ${id}`);
      },
    });
    const reorderInbox = options.reorderInbox ?? vi.fn(async () => true);
    const items = options.items ?? [queueRow('q1', '提交推送'), queueRow('q2', '把耗时的都砍掉哦')];
    const chat = {
      inbox: () => items,
      pendingInboxAdmission: () => null,
      active: () => true,
      queueBusy: () => '',
      sending: () => false,
      compactionBarrier: () => false,
      editInbox: async () => true,
      steerInbox: async () => true,
      cancelInbox: async () => true,
      reorderInbox,
    };
    const tree = queueExports.NativeChatQueue({ chat, zoom: options.zoom });
    const collect = (value: unknown): Node[] => {
      if (Array.isArray(value)) return value.flatMap(collect);
      if (!value || typeof value !== 'object' || !('props' in value)) return [];
      const node = value as Node;
      if (node.type === 'If') return node.props.when ? collect(node.children) : collect(node.props.else);
      if (node.type === 'Each') {
        const ofList = Array.isArray(node.props.of) ? node.props.of : [];
        const render = node.children[0];
        return typeof render === 'function' ? ofList.flatMap((item, i) => collect((render as (v: () => unknown, idx: () => number) => unknown)(() => item, () => i))) : [];
      }
      if (typeof node.type === 'function') return collect((node.type as (p: Record<string, unknown>) => unknown)(node.props));
      return [node, ...collect(node.children)];
    };
    const nodes = collect(tree);
    const scroll = nodes.find(n => n.props.testID === 'chat-queue-list')!;
    scroll.props.ref({
      measure: vi.fn(async () => ({ pagePosition: { x: 10, y: 100 }, bounds: { size: { width: 340, height: 120 } } })),
      scrollTo: vi.fn(),
    });
    items.forEach((item, index) => {
      const row = nodes.find(n => n.props.testID === `queue-row-${item.id}`)!;
      row.props.ref({
        measure: vi.fn(async () => ({ pagePosition: { x: 16, y: 104 + index * 36 * (options.zoom?.() ?? 1) }, bounds: { size: { width: 328, height: 32 } } })),
      });
    });
    return {
      nodes,
      reorderInbox,
      hapticsImpact,
      find: (id: string) => nodes.find(n => n.props.testID === id)!,
      dispose: () => { for (const fn of cleanups) fn(); },
    };
  }

  const pointer = (y: number, pointerType: 'mouse' | 'touch', count = 1) => ({
    identifier: 1,
    pageX: 24,
    pageY: y,
    pointerType,
    touches: Array.from({ length: count }, (_, i) => ({ identifier: i + 1 })),
  });

  it.each([1, 0.8])('Windows at zoom %s: quick upward drag commits once after measurement', async zoom => {
    const f = mountQueue({ os: 'windows', desktop: true, zoom: () => zoom });
    const handle = f.find('queue-reorder-q2').props;
    handle.onTouchStartCapture(pointer(104 + 52 * zoom, 'mouse'));
    handle.onTouchMoveCapture(pointer(104 + 16 * zoom, 'mouse'));
    handle.onTouchEndCapture(pointer(104 + 16 * zoom, 'mouse', 0));
    handle.onResponderRelease(pointer(104 + 16 * zoom, 'mouse', 0));
    await flush();
    expect(f.reorderInbox).toHaveBeenCalledExactlyOnceWith('q2', 'q1');
    f.dispose();
  });

  it.each(['macos', 'windows'] as const)('PC desktop (%s): dragging handle or preview text reorders immediately with mouse', async os => {
    const f = mountQueue({ os, desktop: true });
    const handleNode = f.find('queue-reorder-q1');
    expect(handleNode.props.style.cursor).toBe('grab');
    expect(handleNode.props.onStartShouldSetResponder()).toBe(true);

    // Drag via handle
    handleNode.props.onTouchStartCapture(pointer(120, 'mouse'));
    handleNode.props.onResponderMove(pointer(126, 'mouse')); // 6px >= 5px activates
    await flush();
    handleNode.props.onResponderMove(pointer(158, 'mouse')); // over q2
    handleNode.props.onResponderRelease(pointer(158, 'mouse', 0));
    expect(f.reorderInbox).toHaveBeenCalledExactlyOnceWith('q1', 'q2');
    expect(f.hapticsImpact).not.toHaveBeenCalled();

    // Drag via preview wrapper
    const row1 = f.find('queue-row-q1');
    const previewWrapper = row1.children[1] as Node;
    previewWrapper.props.onTouchStartCapture(pointer(120, 'mouse'));
    previewWrapper.props.onTouchMoveCapture(pointer(126, 'mouse'));
    expect(previewWrapper.props.onMoveShouldSetResponderCapture()).toBe(true);
    await flush();
    previewWrapper.props.onResponderMove(pointer(158, 'mouse'));
    previewWrapper.props.onResponderRelease(pointer(158, 'mouse', 0));
    expect(f.reorderInbox).toHaveBeenCalledTimes(2);
    expect(f.reorderInbox).toHaveBeenLastCalledWith('q1', 'q2');
    f.dispose();
  });

  it.each(['ios', 'android'] as const)('Mobile (%s): dragging handle activates immediately without scroll theft, while preview requires 200ms hold', async os => {
    const f = mountQueue({ os, desktop: false });
    const handleNode = f.find('queue-reorder-q1');
    expect(handleNode.props.onStartShouldSetResponder()).toBe(true);
    expect(handleNode.props.onResponderTerminationRequest()).toBe(false);

    // Immediate touch drag on the handle (no 200ms wait required)
    handleNode.props.onTouchStartCapture(pointer(120, 'touch'));
    handleNode.props.onResponderMove(pointer(126, 'touch'));
    await flush();
    expect(f.hapticsImpact).toHaveBeenCalledTimes(1);
    handleNode.props.onResponderMove(pointer(158, 'touch'));
    handleNode.props.onResponderRelease(pointer(158, 'touch', 0));
    expect(f.hapticsImpact).toHaveBeenCalledTimes(2);
    expect(f.reorderInbox).toHaveBeenCalledExactlyOnceWith('q1', 'q2');

    // Quick vertical swipe on preview cancels drag candidate so ScrollView keeps scrolling
    const row1 = f.find('queue-row-q1');
    const previewWrapper = row1.children[2] as Node;
    expect(previewWrapper.props.onStartShouldSetResponder).toBeUndefined();
    previewWrapper.props.onTouchStartCapture(pointer(120, 'touch'));
    previewWrapper.props.onTouchMoveCapture(pointer(132, 'touch')); // > 6pt before 200ms cancels
    await vi.advanceTimersByTimeAsync(250);
    await flush();
    expect(previewWrapper.props.onMoveShouldSetResponderCapture()).toBe(false);
    previewWrapper.props.onTouchEndCapture(pointer(132, 'touch', 0));
    expect(f.reorderInbox).toHaveBeenCalledTimes(1);

    // 200ms long-press on preview activates drag and commits reorder on release
    previewWrapper.props.onTouchStartCapture(pointer(120, 'touch'));
    await vi.advanceTimersByTimeAsync(200);
    await flush();
    expect(previewWrapper.props.onMoveShouldSetResponderCapture()).toBe(true);
    previewWrapper.props.onResponderMove(pointer(158, 'touch'));
    previewWrapper.props.onResponderRelease(pointer(158, 'touch', 0));
    expect(f.reorderInbox).toHaveBeenCalledTimes(2);
    expect(f.reorderInbox).toHaveBeenLastCalledWith('q1', 'q2');
    f.dispose();
  });

  it('disables drag when fewer than two queued rows exist or on steering rows', () => {
    const single = mountQueue({ os: 'macos', desktop: true, items: [queueRow('q1', 'Only one')] });
    const handle = single.find('queue-reorder-q1');
    expect(handle.props.onStartShouldSetResponder()).toBe(false);
    expect(handle.props.style.cursor).toBe('default');
    single.dispose();

    const steerRow: Row = { id: 'st', sessionID: 's', type: 'user', delivery: 'steer', payload: { text: 'Steering' } };
    const mixed = mountQueue({ os: 'ios', desktop: false, items: [steerRow, queueRow('q1', 'One'), queueRow('q2', 'Two')] });
    expect(mixed.find('queue-reorder-st').props.onStartShouldSetResponder()).toBe(false);
    expect(mixed.find('queue-reorder-q1').props.onStartShouldSetResponder()).toBe(true);
    expect(mixed.find('queue-reorder-q2').props.onStartShouldSetResponder()).toBe(true);
    mixed.dispose();
  });
});
