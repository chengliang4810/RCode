import { expect, test } from 'vitest';
import { collectionJSONCEntry, collectionJSONCInsert, parseCollectionJSONC } from './settings-collection-jsonc';

const raw = '\uFEFF{\r\n // root comment\r\n "command": {\r\n   // source note\r\n   "old": {"template": "echo // keep", /* private field note */ "custom": {"x": [1, 2,],}, "description": "old",},\r\n },\r\n "unrelated": true,\r\n}\r\n';
test('JSONC copy parses real comments, trailing commas and BOM without deleting unknown fields or comments', () => {
  const source = collectionJSONCEntry(raw, 'command', 'old');
  expect(source.value).toEqual({ template: 'echo // keep', custom: { x: [1, 2] }, description: 'old' });
  const next = collectionJSONCInsert(raw, 'command', 'new', source.raw, { description: 'changed' });
  expect(next).toContain('/* private field note */');
  expect(next.match(/\/\* private field note \*\//g)).toHaveLength(2);
  expect(next.startsWith('\uFEFF')).toBe(true);
  const parsed = parseCollectionJSONC(next);
  expect(parsed.unrelated).toBe(true);
  expect(parsed.command).toEqual({ old: source.value, new: { ...source.value, description: 'changed' } });
  expect(raw).toContain('"description": "old"');
});
