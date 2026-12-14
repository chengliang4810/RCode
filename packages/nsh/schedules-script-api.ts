import type { EditorCompletionItem, EditorCompletionRequest } from 'nsh/base';
import { record } from './model';

const supported = new Set(['gcode.sessions.create', 'gcode.models.match', 'gcode.projects.list']);
const ownerAtCaret = /(?:^|[^\w$.])(gcode(?:\.[A-Za-z_$][\w$]*)?)\.$/;
const MAX_CONTEXT = 256;

export function readScriptCompletions(payload: unknown) {
  const { methods } = record(payload);
  if (!Array.isArray(methods)) throw new Error('invalid_script_api');
  const index = new Map<string, EditorCompletionItem[]>();
  const modules: EditorCompletionItem[] = [];
  for (const method of methods) {
    const { name, signature, description } = record(method);
    if (typeof name !== 'string' || !/^gcode\.\w+\.\w+$/.test(name) || typeof signature !== 'string' || typeof description !== 'string') {
      throw new Error('invalid_script_api');
    }
    if (!supported.has(name)) continue;
    const [, namespace, label] = name.split('.');
    const owner = 'gcode.' + namespace;
    if (index.has(owner)) throw new Error('invalid_script_api');
    modules.push({ label: namespace, kind: 'module' });
    index.set(owner, [{ label, kind: 'method', detail: signature, documentation: description }]);
  }
  index.set('gcode', modules);
  return index;
}

export function scriptCompletions(
  catalog: ReturnType<typeof readScriptCompletions> | undefined,
  source: string,
  request: Pick<EditorCompletionRequest, 'offset' | 'queryStart' | 'position'>,
): EditorCompletionItem[] {
  const { position, offset, queryStart } = request;
  if (!catalog || source[queryStart - 1] !== '.' || offset < queryStart || offset > source.length) return [];
  const prefix = source.slice(Math.max(0, queryStart - MAX_CONTEXT), queryStart);
  const owner = ownerAtCaret.exec(prefix)?.[1];
  const candidates = owner ? catalog.get(owner) : undefined;
  if (!candidates) return [];
  const length = offset - queryStart;
  if (!length) return candidates;
  if (length > position.column || !/^[\w$]+$/.test(source.slice(queryStart, offset))) return [];
  const start = { line: position.line, column: position.column - length };
  return candidates.map(item => ({ ...item, range: { start, end: position } }));
}
