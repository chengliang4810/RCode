import { it, expect } from 'vitest';
import { messageFrom, messagesFrom } from './model';
import { nativeBodyRows } from './transcript-body-model';
import { metricNumber, turnStatistics } from './turn-statistics';

it('counts the current turn only, merges overlapping calls and computes speed from timed output', () => {
  const messages = [
    { type: 'user', id: 'q', text: 'inspect', time: { created: 1000 } },
    { type: 'assistant', parentID: 'q', id: 'step', modelID: 'A', providerID: 'provider', finish: 'tool-calls',
      time: { created: 2000, requestMs: 1000, firstTokenMs: 200, completed: 4000 },
      tokens: { input: 650, output: 60, reasoning: 20, cache: { read: 300, write: 50 } },
      content: [3000, 4000].map(end => ({ type: 'tool', id: String(end), name: 'read', state: { status: 'completed', input: {}, time: { start: 2000, end } } })) },
    { type: 'assistant', parentID: 'q', id: 'final', modelID: 'B', finish: 'stop', time: { created: 5000, completed: 6000, requestMs: 1500, firstTokenMs: 300 },
      tokens: { input: 100, output: 20 }, content: [{ type: 'text', text: 'done' }] },
  ].map(m => messageFrom(m)!);
  const stats = turnStatistics(nativeBodyRows(messages).at(-1)!.turn!);
  expect(stats).toMatchObject({ requests: 2, toolMs: 2000, firstMs: 250, requestMs: 2500, decodeMs: 2000, speed: 50,
    total: { input: 1100, output: 100, cacheInput: 1000, cached: 300 } });
  expect(stats.models.map(([name]) => name)).toEqual(['provider / A', 'B']);
  expect(metricNumber(12000, true)).toBe('1.2万');
  expect([10_751_654, 9_867_264, 20_022].map(value => metricNumber(value, true)))
    .toEqual(['1075.2万', '986.7万', '2万']);
  expect(metricNumber(10_751_654, false)).toBe('10.8M');
});

it('keeps missing timing, token and cache measurements unknown', () => {
  const row = nativeBodyRows([messageFrom({ type: 'assistant', id: 'old', finish: 'stop', text: 'done' })!])[0]!;
  expect(turnStatistics(row.turn!)).toMatchObject({ total: { hasInput: false, hasOutput: false, hasCache: false }, firstMs: undefined, speed: undefined });
});

it('restores timing and usage from a newest-first Rust history page', () => {
  const user = { id: 'prompt', role: 'user', time: { created: 1000 } };
  const answer = { id: 'answer', role: 'assistant', parentID: user.id, finish: 'stop',
    time: { created: 6000, completed: 6000, requestMs: 4500, firstTokenMs: 500 },
    tokens: { input: 10, output: 12, reasoning: 4, cache: { read: 20, write: 10 } } };
  const { messages } = messagesFrom({ data: [answer, user].map(info => ({ info, parts: [{ type: 'text', text: 'fixture' }] })) }, false);
  const stats = turnStatistics(nativeBodyRows(messages).at(-1)!.turn!);
  expect(stats).toMatchObject({ duration: 5000, requestMs: 4500, firstMs: 500, speed: 4, total: { input: 40, output: 16 } });
});
