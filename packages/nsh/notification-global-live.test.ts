import { expect, it } from 'vitest';
import { runtimeEventFrom, type RuntimeEvent, type Row } from './model';
import { notificationGlobalAuthority } from './notification-global-live';

const parsed = (type: string, data: Row, id?: string) => runtimeEventFrom({ key: 'global', data: JSON.stringify({ payload: { type, data, ...(id ? { id } : {}), location: { directory: '/project' } } }) })!;
const goal = { id: 'goal-a', objective: 'private objective', status: 'complete', reason: 'private reason', rounds: 1, maxRounds: 50, boot: 'boot-a', updatedAt: 10 };

const created = (sessionID: string, id: string) => parsed('form.created', {
  sessionID, form: { sessionID, id, metadata: { kind: 'question' }, fields: [{ key: 'q1', type: 'text', description: 'Private' }] },
});

it('uses only live question forms without retaining sensitive text or requiring an SSE ID', () => {
  const form = notificationGlobalAuthority(created('session-a', 'request-a'));
  expect(form).toMatchObject({ domain: 'session', kind: 'question', id: 'session-a', directory: '/project' });
  expect(JSON.stringify(form)).not.toMatch(/Private|fields|questions|action|message/);
  expect(notificationGlobalAuthority(parsed('permission.asked', { sessionID: 'session-a', id: 'request-a', action: 'edit' }))).toBeNull();
  expect(notificationGlobalAuthority(parsed('question.asked', { sessionID: 'a', id: 'q', questions: [{}] }))).toBeNull();
});

it('rejects conflicting identities and malformed/missing authority rather than using any first field or a timestamp', () => {
  const value = { sessionID: 'a', id: 'q', metadata: { kind: 'question' }, fields: [{}] };
  for (const form of [
    { ...value, sessionID: 'b' },
    { ...value, metadata: {} },
    { ...value, id: 'https://invalid' },
    { ...value, id: undefined },
    { ...value, fields: [] },
  ]) expect(notificationGlobalAuthority(parsed('form.created', { sessionID: 'a', form }, 'stable-event'))).toBeNull();
  for (const type of ['form.replied', 'form.cancelled', 'permission.replied', 'question.replied', 'session.idle', 'session.status']) {
    expect(notificationGlobalAuthority(parsed(type, { id: 'q', sessionID: 'a', status: 'complete', questions: [{}] }, 'event'))).toBeNull();
  }
});

it('only admits native complete Goal.State and deduplicates the same Goal despite later read timestamps/event IDs', () => {
  const first = notificationGlobalAuthority(parsed('rpc.gcode.goal.changed', { sessionID: 'session-a', goal }));
  expect(first).toMatchObject({ domain: 'session', kind: 'goal', id: 'session-a' });
  const reread = notificationGlobalAuthority(parsed('rpc.gcode.goal.changed', { sessionID: 'session-a', goal: { ...goal, updatedAt: 20 } }, 'another-event'));
  expect(reread).toEqual(first);
  expect(JSON.stringify(first)).not.toMatch(/private|reason|objective|boot|rounds/);
  for (const value of [null, {}, { ...goal, status: 'paused' }, { ...goal, status: 'active' }, { ...goal, rounds: '1' }, { ...goal, boot: null }]) {
    expect(notificationGlobalAuthority(parsed('rpc.gcode.goal.changed', { sessionID: 'session-a', goal: value }))).toBeNull();
  }
  expect(notificationGlobalAuthority(parsed('gcode:goal-changed', { sessionID: 'session-a', goal }))).toBeNull();
});

it('recognizes public bubble completion and explicit contact end while ignoring tokens/start/revision/history', () => {
  const base = { assistantID: 'bot-a', turnID: 'turn-a', occurredAt: 10 };
  const spoken = notificationGlobalAuthority(parsed('gcode:contact-bubble-delta', { ...base, bubbleIndex: 0, delta: 'Private', done: true }));
  const end = notificationGlobalAuthority(parsed('gcode:contact-turn-end', { ...base, status: 'complete' }));
  expect(spoken).toMatchObject({ domain: 'assistant', signal: 'spoken', id: 'bot-a' });
  expect(end).toMatchObject({ domain: 'assistant', signal: 'complete', eventID: spoken?.eventID });
  for (const delta of [{ done: false, delta: 'token' }, { done: true, delta: '' }, { done: true, delta: 'text', bubbleIndex: -1 }]) {
    expect(notificationGlobalAuthority(parsed('gcode:contact-bubble-delta', { ...base, bubbleIndex: 0, ...delta }))).toBeNull();
  }
  expect(notificationGlobalAuthority(parsed('gcode:contact-turn-end', { ...base, status: 'cancelled' }))).toMatchObject({ signal: 'cancelled' });
  expect(notificationGlobalAuthority(parsed('gcode:contact-turn-end', { ...base, status: 'error', error: 'Private' }))).toMatchObject({ signal: 'error' });
  expect(notificationGlobalAuthority(parsed('gcode:contact-turn-end', { ...base, status: 'complete', occurredAt: '10' }))).toBeNull();
  for (const type of ['gcode:contact-turn-start', 'gcode:assistants-changed']) expect(notificationGlobalAuthority(parsed(type, base))).toBeNull();
  const durable = runtimeEventFrom({ key: 'global', data: JSON.stringify({ type: 'rpc.gcode.goal.changed', data: { sessionID: 'session-a', goal }, durable: { source: 'sync' } }) });
  expect(durable).toBeNull();
  expect(notificationGlobalAuthority({ ...parsed('rpc.gcode.goal.changed', { sessionID: 'session-a', goal }), key: 'chat' })).toBeNull();
  const token = parsed('gcode:contact-bubble-delta', {});
  token.body = new Proxy({ done: false }, { get(target, key) { if (key !== 'done') throw new Error('Token must not read identity or text'); return target.done; } });
  for (let n = 0; n < 500; n++) expect(notificationGlobalAuthority(token)).toBeNull();
});

it('uses injective bounded safe IDs and does not adapt run tips or notification tags lacking unique run/turn authority', () => {
  const first = notificationGlobalAuthority(created('a_b', 'c'));
  const second = notificationGlobalAuthority(created('a', 'b_c'));
  expect(first?.eventID).not.toBe(second?.eventID);
  const maximum = notificationGlobalAuthority(created('a'.repeat(128), 'b'.repeat(128)));
  expect(maximum?.eventID.length).toBeGreaterThan(128); expect(maximum?.eventID.length).toBeLessThanOrEqual(384);
  expect(notificationGlobalAuthority(created('a'.repeat(129), 'b'))).toBeNull();
  const terminal: RuntimeEvent = parsed('session.execution.succeeded', { sessionID: 'session-a' }, 'event-a');
  expect(notificationGlobalAuthority(terminal)).toMatchObject({ kind: 'completion' });
  expect(notificationGlobalAuthority({ ...terminal, id: undefined })).toBeNull();
  for (const status of ['running', 'success', 'error']) {
    expect(notificationGlobalAuthority(parsed('gcode:scheduled-task-ran', { projectId: 'project-a', taskId: 'task-a', ranAt: 123, status }))).toBeNull();
  }
  expect(notificationGlobalAuthority(parsed('gcode:notification', { kind: 'contact', assistantID: 'bot-a', tag: 'contact-bot-a' }))).toBeNull();
});
