import { expect, test } from 'vitest';
import { planNativeComposerCommand, type NativeCommandSnapshot } from './composer-command-router';
import { editNativeReferences, insertNativeReference, type ScopedReferenceDocument } from './composer-references';

test.each(['new', 'undo', 'redo', 'fork', 'compact', 'model', 'timeline', 'summary', 'explore', 'init', 'btw'])('Native %s selection insertion and preset match the native command contract for Tab/Enter with trailing text and inline refs', name => {
  for (const submit of [false, true]) {
    const scope = { host: 'host', draft: 'draft', directory: '/repo' };
    const raw: ScopedReferenceDocument = { text: '/x\nold trailing text ', references: [], scope };
    const document = { ...insertNativeReference(raw, { kind: 'file', value: 'a.ts', label: 'a.ts', scope }), scope };
    const snapshot: NativeCommandSnapshot = { owner: {}, revision: 1, document, context: { hasSession: true, hasMessages: name !== 'init', hasNewDraft: false }, inputMode: 'normal' };
    const actual = planNativeComposerCommand(snapshot, { command: { name, id: `gcode:${name}`, source: 'gcode' }, submit,
      context: { owner: snapshot.owner, scope, text: document.text, query: 'x', start: 0, end: 2, editing: true } });
    const insertion = '/\u2003' + name + ' ';
    const expected = name === 'btw'
      ? { ...editNativeReferences(document, insertion + document.text.slice(2)), scope }
      : { text: insertion, references: [], scope };
    const auto = ['new', 'undo', 'redo', 'fork', 'compact', 'model', 'btw'].includes(name);
    expect(actual.kind).toBe('insert');
    if (actual.kind !== 'insert') throw new Error('Expected a candidate insertion');
    expect(actual.document).toEqual(expected);
    expect(actual.submit).toBe(auto && submit ? '/' + name : undefined);
  }
});
