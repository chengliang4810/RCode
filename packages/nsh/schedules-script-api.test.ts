import { describe, expect, it } from 'vitest';
import { readScriptCompletions, scriptCompletions } from './schedules-script-api';
import { scriptMethods } from './tests/schedules-methods';

const catalog = readScriptCompletions({ methods: scriptMethods });

function complete(source: string) {
  const word = /[\w$]*$/.exec(source)![0];
  const lines = source.split('\n');
  return scriptCompletions(catalog, source, { offset: source.length, queryStart: source.length - word.length, position: { line: lines.length - 1, column: lines.at(-1)!.length } });
}

describe('scheduled script completion', () => {
  it('exposes the three supported namespaces and exact method signatures', () => {
    expect(complete('return gcode.')).toEqual(['sessions', 'models', 'projects'].map(label => ({ label, kind: 'module' })));
    for (const { name, signature, description } of scriptMethods) {
      const dot = name.lastIndexOf('.');
      expect(complete('await ' + name.slice(0, dot + 1))).toEqual([
        { label: name.slice(dot + 1), kind: 'method', detail: signature, documentation: description },
      ]);
    }
  });

  it('replaces only the partial word after the dot at the current line and column', () => {
    expect(complete('await gcode.sessions.cr')[0]).toMatchObject({
      label: 'create', range: { start: { line: 0, column: 21 }, end: { line: 0, column: 23 } },
    });
    expect(complete('const a = 1;\n  gcode.models.ma')[0]).toMatchObject({
      label: 'match', range: { start: { line: 1, column: 15 }, end: { line: 1, column: 17 } },
    });
    expect(complete('gcode.projects.li')[0]).toMatchObject({
      label: 'list', range: { start: { line: 0, column: 15 }, end: { line: 0, column: 17 } },
    });
  });

  it('ignores unsupported methods and unrelated identifiers and rejects malformed catalogs', () => {
    for (let i = 0; i < 50; i++) expect(complete(`${'x'.repeat(i)}; obj.sessions.foo`)).toEqual([]);
    expect(complete('obj.gcode.sessions.')).toEqual([]);
    expect(complete('gcode.unknown.')).toEqual([]);
    const filtered = readScriptCompletions({ methods: [...scriptMethods, { name: 'gcode.sessions.list', signature: 'list()', description: '' }] });
    expect(filtered.get('gcode.sessions')).toEqual(catalog.get('gcode.sessions'));
    expect(() => readScriptCompletions({})).toThrow('invalid_script_api');
    expect(() => readScriptCompletions({ methods: [{ name: 'gcode.models.match' }] })).toThrow('invalid_script_api');
  });
});
