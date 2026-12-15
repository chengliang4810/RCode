import { describe, expect, it } from 'vitest';
import { createBotCreationContext, readBotCreationDefaults, resolveBotDefaultModel } from './features-bot-defaults';
import { bot, featureFixture, settle } from './tests/features-fixture';
import { resolveAssistantAvatar } from './shared/lib/assistant-avatar/recipe';
import { record } from './model';

const providers = [{ id: 'z', models: { second: { id: 'second' }, first: { id: 'first' } } }];
const current = { providerID: 'selected', modelID: 'actual', variant: 'medium' };
describe('Bot creation native defaults', () => {
  it('saves the exact preview seed across renames and reload and generates a separate seed for each new assistant', async () => {
    const create = () => featureFixture({ request: async call => {
      if (call.path === '/api/config/settings') return { defaultModel: 'provider/model' };
      if (call.path === '/api/config') return {};
      if (call.path.includes('catalog')) return { schemaVersion: 1, providers: [] };
      if (call.path.endsWith('/snapshot')) return { assistants: [] };
      if (call.method === 'POST') return { ...record(call.body), id: 'created', revision: 1 };
      throw new Error('Unexpected request');
    } });
    const first = create(), page = first.element('bot');
    await settle();
    const preview = first.find(page, node => node.type === 'AssistantAvatarPicker').props.seed;
    expect(typeof preview).toBe('string');
    expect(resolveAssistantAvatar(String(preview))).toMatchObject({ shape: 'round', eyes: 'capsule' });
    (first.find(page, node => node.props.testID === 'features-bot-name').props.onChange as (value: string) => void)('Renamed');
    (first.header(page, 'features-bot-save').props.onPress as () => void)();
    await settle();
    const body = record(first.calls.find(call => call.method === 'POST')?.body);
    expect(body).toMatchObject({ name: 'Renamed', avatarSeed: preview });
    const reopened = featureFixture({ bot: { ...body, id: 'created', revision: 1 } });
    expect(reopened.find(reopened.element('bot'), node => node.type === 'AssistantAvatarPicker').props.seed).toBe(preview);
    const second = create();
    expect(second.find(second.element('bot'), node => node.type === 'AssistantAvatarPicker').props.seed).not.toBe(preview);
  });
  it.each(['custom-avatar-key', ''])('preserves an existing assistant avatar or its ID fallback on rename (%s)', async avatarSeed => {
    const f = featureFixture({ bot: { ...bot, avatarSeed } }), page = f.element('bot');
    await settle();
    expect(f.find(page, node => node.type === 'AssistantAvatarPicker').props.seed).toBe(avatarSeed || bot.id);
    (f.find(page, node => node.props.testID === 'features-bot-name').props.onChange as (value: string) => void)('Renamed');
    (f.header(page, 'features-bot-save').props.onPress as () => void)();
    await settle();
    expect(f.calls.find(call => call.method === 'PATCH')?.body).toMatchObject({ name: 'Renamed', avatarSeed: avatarSeed || bot.id });
  });
  it('captures only a real composer context and rejects it after a Host generation change', () => {
    let generation = 1;
    const context = createBotCreationContext(() => generation);
    expect(context.snapshot()).toBeUndefined();
    context.update('/workspace/actual', current);
    const snapshot = context.snapshot()!;
    expect(snapshot).toEqual({ directory: '/workspace/actual', selection: current });
    snapshot.selection!.modelID = 'must-not-change-authority';
    expect(context.snapshot()?.selection?.modelID).toBe('actual');
    context.update('/workspace/other');
    expect(context.snapshot()).toEqual({ directory: '/workspace/other' });
    generation++;
    expect(context.snapshot()).toBeUndefined();
    expect(snapshot.directory).toBe('/workspace/actual');
  });
  it('prefers settings including inline variant, then settings variant', () => {
    expect(resolveBotDefaultModel({ settings: { defaultModel: 'p/model#high', defaultVariant: 'low' }, providers, current })).toEqual({ providerID: 'p', modelID: 'model', variant: 'high' });
    expect(resolveBotDefaultModel({ settings: { defaultModel: 'p/model', defaultVariant: 'low' }, providers, current })).toEqual({ providerID: 'p', modelID: 'model', variant: 'low' });
  });
  it('uses actual selection before runtime, never recent/favorite/provider default guesses', () => {
    expect(resolveBotDefaultModel({ settings: { recentModels: [{ providerID: 'wrong', modelID: 'wrong' }] }, providers, current, runtimeDefaultModel: 'config/other#x' })).toEqual(current);
    expect(resolveBotDefaultModel({ settings: {}, providers, runtimeDefaultModel: 'config/other#x' })).toEqual({ providerID: 'config', modelID: 'other', variant: 'x' });
  });
  it('matches invalid/empty settings behavior and ordered catalog fallback', () => {
    expect(resolveBotDefaultModel({ settings: { defaultModel: 'invalid' }, current, providers, runtimeDefaultModel: 'config/other' })).toEqual(current);
    expect(resolveBotDefaultModel({ settings: { defaultModel: '' }, providers, runtimeDefaultModel: 'config/other' })).toEqual({ providerID: 'z', modelID: 'second' });
    expect(resolveBotDefaultModel({ settings: {}, providers: [{ id: 'first', models: [] }, { id: 'next', models: [{ id: 'actual-first' }] }] })).toEqual({ providerID: 'next', modelID: 'actual-first' });
    expect(resolveBotDefaultModel({ settings: {}, providers: [] })).toBeNull();
  });
  it('reads native config objects and first-name snapshot, with exact supplied directory only', async () => {
    const paths: string[] = [];
    const send = async (path: string) => {
      paths.push(path);
      if (path === '/api/config/settings') return { defaultVariant: 'settings-effort' };
      if (path.startsWith('/api/config?')) return { model: 'new/model#effort' };
      if (path.startsWith('/api/config/catalog')) return { schemaVersion: 1, providers };
      return { assistants: [] };
    };
    expect(await readBotCreationDefaults(send, { directory: '/workspace/selected' })).toEqual({ isFirst: true, model: { providerID: 'new', modelID: 'model', variant: 'effort' } });
    expect(paths).toEqual(['/api/config/settings', '/api/config?location%5Bdirectory%5D=%2Fworkspace%2Fselected', '/api/config/catalog/providers?directory=%2Fworkspace%2Fselected', '/api/gcode/assistants/snapshot']);
  });
  it('does not infer first project/current model, and only names the first bot', async () => {
    const paths: string[] = [];
    const result = await readBotCreationDefaults(async path => {
      paths.push(path);
      if (path === '/api/config/settings') return { projects: [{ path: '/must-not-read' }] };
      if (path === '/api/config') return {};
      if (path.includes('catalog')) return { schemaVersion: 1, providers: [] };
      return { assistants: [{ id: 'existing' }] };
    });
    expect(result).toEqual({ isFirst: false, model: null });
    expect(paths).not.toContainEqual(expect.stringContaining('must-not-read'));
  });
  it('does not treat partial/failed snapshot or config as empty authority', async () => {
    await expect(readBotCreationDefaults(async path => {
      if (path === '/api/config/settings') return {};
      if (path === '/api/config') return {};
      if (path.includes('catalog')) return { schemaVersion: 1, providers: [], partial: true };
      return { assistants: [], partial: true };
    })).rejects.toThrow();
    await expect(readBotCreationDefaults(async () => { throw new Error('offline'); })).rejects.toThrow('offline');
  });
  it('production BotEditor saves resolved defaults without touching a Host setting', async () => {
    const f = featureFixture({ request: async call => {
      if (call.path === '/api/config/settings') return { defaultModel: 'provider/model#high' };
      if (call.path === '/api/config') return {};
      if (call.path.includes('catalog')) return { schemaVersion: 1, providers: [{ id: 'provider', models: { model: { id: 'model', variants: { high: {} } } } }] };
      if (call.path.endsWith('/snapshot')) return { assistants: [] };
      if (call.path === '/api/gcode/assistants' && call.method === 'POST') return { id: 'created', revision: 1 };
      throw new Error('Unexpected wire');
    } });
    const root = f.element('bot'); await settle();
    (root.props.headerRight as { props: { onPress: () => void } }).props.onPress(); await settle();
    expect(f.calls.find(call => call.method === 'POST')?.body).toMatchObject({ name: 'assistants.settings.defaultName', providerID: 'provider', modelID: 'model', variant: 'high', workspacePath: null });
    expect(f.calls.some(call => call.path === '/api/config/settings' && call.method !== 'GET')).toBe(false);
  });
  it('resolved creation defaults are pristine, so Back does not show unsaved confirmation and no footer Cancel button is rendered', async () => {
    const f = featureFixture({ request: async call => {
      if (call.path === '/api/config/settings') return { defaultModel: 'provider/model#high' };
      if (call.path === '/api/config') return {};
      if (call.path.includes('catalog')) return { schemaVersion: 1, providers: [] };
      return { assistants: [] };
    } });
    const root = f.element('bot'); await settle();
    expect(f.nodes(root).some(node => node.props.testID === 'features-bot-cancel')).toBe(false);
    expect(root.props.popOnBack).toBe(true);
    (root.props.onBackPress as () => void)(); await settle();
    expect(f.dialogs).toHaveLength(0);
    (f.find(root, node => node.props.testID === 'features-bot-name').props.onChange as (value: string) => void)('Changed');
    (root.props.onBackPress as () => void)(); await settle();
    expect(f.dialogs).toHaveLength(1);
  });
  it('does not overwrite a user name typed before the defaults response, nor apply an old Host response', async () => {
    let finish!: (value: unknown) => void;
    const f = featureFixture({ request: async call => {
      if (call.path === '/api/config/settings') return new Promise(resolve => { finish = resolve; });
      if (call.path === '/api/config') return {};
      if (call.path.includes('catalog')) return { schemaVersion: 1, providers: [] };
      if (call.path.endsWith('/snapshot')) return { assistants: [] };
      return { id: 'created', revision: 1 };
    } });
    const root = f.element('bot');
    await settle();
    (f.find(root, node => node.props.testID === 'features-bot-name').props.onChange as (value: string) => void)('My bot');
    finish({ defaultModel: 'provider/model' }); await settle();
    (root.props.headerRight as { props: { onPress: () => void } }).props.onPress(); await settle();
    expect(f.calls.find(call => call.method === 'POST')?.body).toMatchObject({ name: 'My bot' });
    const old = featureFixture({ request: async call => call.path === '/api/config/settings' ? new Promise(resolve => { finish = resolve; }) : call.path === '/api/config' ? {} : call.path.includes('catalog') ? { schemaVersion: 1, providers: [] } : { assistants: [] } });
    const oldRoot = old.element('bot'); await settle(); old.changeHost(); finish({ defaultModel: 'provider/model' }); await settle();
    (oldRoot.props.headerRight as { props: { onPress: () => void } }).props.onPress(); await settle();
    expect(old.calls.some(call => call.method !== 'GET')).toBe(false);
  });
});
