import { describe, expect, it, vi } from 'vitest';
import { nativeMagicDefaults, nativeMagicDescriptions, nativeMagicPlaceholders } from './settings-magic-defaults';
import { magicCommands } from './prompt-commands';
import { commandPromptEntries, createMagicPromptsEditor, parseMagicOverrides } from './settings-magic-state';

describe('Native magic prompts', () => {
  it('preserves templates, descriptions, empty instructions and placeholders', () => {
    expect({ nativeMagicDefaults, nativeMagicDescriptions, nativeMagicPlaceholders }).toMatchSnapshot();
    expect(commandPromptEntries.flatMap(item => [item.id + '.visible', item.id + '.instructions']).sort()).toEqual(Object.keys(nativeMagicDefaults).sort());
  });
  it('lists only slash commands in command order', () => {
    expect(commandPromptEntries.map(entry => entry.id)).toEqual(magicCommands.map(command => command.prompt));
  });
  it('uses only split prompt fields', () => {
    expect(parseMagicOverrides({ version: 1, overrides: {
      'session.summary': ' visible\n instructions ',
      'session.review': ' old ',
      'session.summary.visible': 'new split',
      'session.review.instructions': '',
      ignored: 123,
    } })).toEqual({ 'session.summary.visible': 'new split', 'session.review.instructions': '' });
    expect(() => parseMagicOverrides({ version: 1 })).toThrow('Invalid settings response');
    expect(() => parseMagicOverrides({ version: 2, overrides: {} })).toThrow('Invalid magic prompts version');
  });
});

describe('Magic Prompts native editor', () => {
  const id = 'session.summary.visible';
  const fixture = (overrides: Record<string, string> = {}) => {
    let saved = { ...overrides };
    const send = vi.fn(async (path: string, method?: string, body?: unknown) => {
      const key = decodeURIComponent(path.slice('/api/magic-prompts/'.length));
      if (method === 'PUT') saved[key] = (body as { text: string }).text;
      if (method === 'DELETE') { delete saved[key]; }
      return { version: 1, overrides: { ...saved } };
    });
    const changes = vi.fn();
    const editor = createMagicPromptsEditor(send, () => true, changes);
    return { send, editor, changes };
  };
  it('loads authoritative overrides and edits independent visible/instructions drafts', async () => {
    const { editor, send } = fixture({ [id]: 'server override' });
    await editor.load();
    expect(editor.value(id)).toBe('server override');
    const instructionsID = 'session.summary.instructions';
    editor.setDraft(id, 'new visible'); editor.setDraft(instructionsID, 'new instructions');
    await editor.save(id);
    expect(send).toHaveBeenLastCalledWith('/api/magic-prompts/session.summary.visible', 'PUT', { text: 'new visible' });
    expect(editor.dirty(id)).toBe(false);
    expect(editor.dirty(instructionsID)).toBe(true);
    expect(editor.value(instructionsID)).toBe('new instructions');
  });
  it('saves a built-in default by deleting the override, not by persisting a redundant copy', async () => {
    const { editor, send } = fixture({ [id]: 'server override' });
    await editor.load(); editor.setDraft(id, nativeMagicDefaults[id]); await editor.save(id);
    expect(send).toHaveBeenLastCalledWith('/api/magic-prompts/session.summary.visible', 'DELETE', undefined);
    expect(editor.overridden(id)).toBe(false);
    expect(editor.value(id)).toBe(nativeMagicDefaults[id]);
  });
  it('forbids empty visible prompts but preserves explicit empty instructions overrides', async () => {
    const { editor, send } = fixture(); await editor.load();
    editor.setDraft(id, '  '); await editor.save(id);
    expect(send).toHaveBeenCalledTimes(1);
    expect(editor.snapshot().error).toBe('settings.magicPrompts.page.toast.visiblePromptRequired');
    editor.setDraft('session.summary.instructions', ''); await editor.save('session.summary.instructions');
    expect(send).toHaveBeenLastCalledWith('/api/magic-prompts/session.summary.instructions', 'PUT', { text: '' });
    expect(editor.value('session.summary.instructions')).toBe('');
  });
  it('retains both drafts and previous overrides across a rejected write and failed reload', async () => {
    const { editor, send } = fixture({ [id]: 'before' }); await editor.load();
    editor.setDraft(id, 'retained draft'); editor.setDraft('session.summary.instructions', 'other draft');
    send.mockRejectedValueOnce(new Error('HTTP 409'));
    await editor.save(id);
    expect(editor.value(id)).toBe('retained draft');
    expect(editor.snapshot().overrides[id]).toBe('before');
    expect(editor.snapshot().error).toBe('settings.magicPrompts.page.toast.saveFailed');
    send.mockRejectedValueOnce(new Error('network')); await editor.load();
    expect(editor.snapshot().ready).toBe(true);
    expect(editor.value('session.summary.instructions')).toBe('other draft');
    await editor.save(id); expect(editor.snapshot().overrides[id]).toBe('retained draft');
  });
  it('restores one block only after confirmed reset and keeps unrelated drafts', async () => {
    const { editor, send } = fixture({ [id]: 'before' }); await editor.load();
    editor.setDraft(id, 'unsaved'); editor.setDraft('session.summary.instructions', 'other draft');
    send.mockRejectedValueOnce(new Error('network')); await editor.reset(id);
    expect(editor.value(id)).toBe('unsaved');
    await editor.reset(id);
    expect(editor.value(id)).toBe(nativeMagicDefaults[id]);
    expect(editor.value('session.summary.instructions')).toBe('other draft');
  });
  it('ignores a retired Host response and refuses mutation on a replaced Host', async () => {
    let current = true;
    let finish!: (value: unknown) => void;
    const send = vi.fn(() => new Promise(resolve => { finish = resolve; }));
    const changed = vi.fn(), editor = createMagicPromptsEditor(send, () => current, changed);
    const loading = editor.load(); current = false; finish({ version: 1, overrides: { [id]: 'old host' } }); await loading;
    expect(editor.snapshot().ready).toBe(false);
    await editor.save(id); expect(send).toHaveBeenCalledTimes(1);
    expect(changed.mock.calls.some(call => call[0].ready)).toBe(false);
  });
});
