import { stripSessionMentionInstruction } from './shared/composer/session-mention-display';
import { magicCommands } from './prompt-commands';
import { nativeMagicDefaults } from './settings-magic-defaults';
import { parseMagicOverrides } from './settings-magic-state';
import { messageFrom, record, slashCommand, type Attachment, type CompiledSubmission } from './model';
import { contactDescriptor } from './attachments';
import { compileNativeReferences, sameReferenceScope, type ReferenceScope, type ScopedReferenceDocument } from './composer-references';

export function magicCommand(value: string) {
  const inv = slashCommand(value.replace(/^([\s]*)\/\u2003/, '$1/'));
  const def = inv && magicCommands.find(i => i.name === inv.name.toLowerCase());
  return def ? { ...def, argument: inv.text.trim() } : undefined;
}
export const renderNativeTemplate = (template: string, variables: Record<string, string>) =>
  template.replace(/\{\{\s*([a-zA-Z0-9_]+)\s*\}\}/g, (_m, k: string) => Object.prototype.hasOwnProperty.call(variables, k) ? variables[k] : '');

/** Runs only on submission, never on the text-echo path. No global override cache across Hosts. */
export async function compileNativePrompt(
  input: { text: string; files: Attachment[]; references?: ScopedReferenceDocument; scope?: ReferenceScope; isCurrentScope?: () => boolean },
  send: (path: string) => Promise<unknown>,
  includeSessionHistory = false,
): Promise<CompiledSubmission> {
  const scope = input.scope && { ...input.scope };
  const references = input.references && { ...input.references, scope: { ...input.references.scope }, references: input.references.references.map(r => ({ ...r, ...(r.scope ? { scope: { ...r.scope } } : {}) })) };
  const history = new Map<string, { role: string; text: string }[]>();
  const finish = (compiledText?: string): CompiledSubmission => {
    if (input.isCurrentScope && !input.isCurrentScope()) throw new Error('native-reference-scope-changed');
    if (references && (!scope || references.text !== input.text || !sameReferenceScope(references.scope, scope))) throw new Error('native-reference-snapshot-mismatch');
    if (!references?.references.length) return { text: compiledText ?? input.text, files: input.files };
    if (!scope) throw new Error('native-reference-snapshot-mismatch');
    const compiled = compileNativeReferences(references, scope, compiledText, history), files = [...input.files, ...(compiled.files ?? [])];
    const key = (f: NonNullable<CompiledSubmission['files']>[number]) => f.kind === 'contact' ? JSON.stringify([f.hostID, f.assistantID, contactDescriptor(f)]) : f.uri;
    return { ...compiled, files: files.filter((f, i) => files.findIndex(o => key(o) === key(f)) === i) };
  };
  const command = magicCommand(input.text);
  // Validate the complete snapshot before issuing any scoped message read.
  if (references) finish();
  for (const ref of includeSessionHistory ? references?.references ?? [] : []) {
    if (ref.kind !== 'session' || history.has(ref.value)) continue;
    if (input.isCurrentScope && !input.isCurrentScope()) throw new Error('native-reference-scope-changed');
    const directory = ref.directory || scope!.directory;
    const page = record(await send('/api/session/' + encodeURIComponent(ref.value) + '/message?directory=' +
      encodeURIComponent(directory) + '&limit=20&order=desc'));
    if (!Array.isArray(page.data)) throw new Error('session-reference-unavailable');
    const messages: { role: string; text: string }[] = [];
    let room = Math.floor(32000 / new Set(references!.references.filter(r => r.kind === 'session').map(r => r.value)).size);
    for (const raw of page.data.slice(0, 20)) {
      const row = record(raw);
      if (row.type === 'idle') continue;
      if ((record(row.info).sessionID ?? row.sessionID) !== ref.value) throw new Error('session-reference-mismatch');
      const info = record(row.info);
      const role = info.role ?? info.type ?? row.role ?? row.type;
      if (role !== 'user' && role !== 'assistant' && role !== 'peer') continue;
      const message = messageFrom(row);
      if (!message || (message.role !== 'user' && message.role !== 'assistant')) continue;
      const body = stripSessionMentionInstruction(message.text).trim().slice(0, room);
      if (body) messages.unshift({ role: message.role, text: body });
      room -= body.length;
      if (!room) break;
    }
    history.set(ref.value, messages);
  }
  if (!command) return finish();
  if (input.isCurrentScope && !input.isCurrentScope()) throw new Error('native-reference-scope-changed');
  // Unlike silently substituting defaults after a network error, a failed read
  // leaves the original draft intact so a saved custom prompt cannot be lost.
  const overrides = parseMagicOverrides(await send('/api/magic-prompts'));
  const template = (suffix: string) => { const id = `${command.prompt}.${suffix}`; return Object.prototype.hasOwnProperty.call(overrides, id) ? overrides[id] : nativeMagicDefaults[id]; };
  const variables: Record<string, string> = command.name === 'summary'
    ? { topic_line: command.argument ? ` focused on: ${command.argument}` : '', topic_block: command.argument ? `The user asked you to focus this summary on: ${command.argument}. Prioritize that topic; mention unrelated threads only in passing.` : '' }
    : command.name === 'craft-goal' ? { idea_block: command.argument ? `\n\nHere is my initial idea:\n${command.argument}` : '' } : {};
  // The runtime admission flattens Web's visible + synthetic text parts to this
  return finish([renderNativeTemplate(template('visible'), variables), renderNativeTemplate(template('instructions'), variables)].filter(p => p.trim()).join('\n'));
}
