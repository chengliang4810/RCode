import { expect, it } from 'vitest';
import { parseDraftComposerDocument } from './shared/sync/input-draft-types';

it('restores local session references without redirecting retired project references', () => {
  const text = '@session';
  const reference = {
    id: 'ref', kind: 'session', start: 0, end: text.length, display: text,
    sessionId: 'session', directory: '/workspace',
  };
  const restored = JSON.parse(JSON.stringify([reference]));
  expect(parseDraftComposerDocument(text, restored)).toEqual({ text, references: [reference] });
  for (const target of [null, {}, { hubId: 'hub', hostId: 'peer', instanceId: 'instance' }]) {
    expect(parseDraftComposerDocument(text, [{ ...reference, target }])).toBeUndefined();
  }
});
