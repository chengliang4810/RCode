import { mount, signal, Storage, Text, View } from 'nsh';
import { ModelPicker } from './model-picker';
import type { ModelRef } from './chat-models-helpers';

const providers = [{ id: 'local', name: 'Local', models: {
  first: { id: 'first', name: 'First', variants: { high: {}, low: {} } },
  plain: { id: 'plain', name: 'Plain' },
  single: { id: 'single', name: 'Single', variants: { medium: {} } },
  second: { id: 'second', name: 'Second', variants: { low: {}, high: {} } },
} }];
const key = 'controlled-picker.preferences';

function ControlledPicker() {
  const value = signal<ModelRef>({ providerID: 'local', modelID: 'first' });
  const ready = signal(false), invalid = signal(false), recent = signal('');
  async function request(path: string, method = 'GET', body?: unknown) {
    if (path !== '/api/config/settings' || !['GET', 'PUT'].includes(method)) {
      invalid.set(true);
      throw new Error('Unexpected picker request');
    }
    const stored = JSON.parse(await Storage.getItem(key) ?? '{}');
    if (method === 'PUT') {
      Object.assign(stored, body);
      await Storage.setItem(key, JSON.stringify(stored));
      const saved = stored.recentModels[0];
      recent.set(saved.modelID + '/' + (saved.variant || 'none'));
    }
    ready.set(true);
    return stored;
  }
  return <View class="flex-1">
    <ModelPicker testID="summary" value={value()} providers={providers} request={request} onChange={next => value.set(next)} allowClear showVariants={false} />
    <ModelPicker testID="regular" value={value()} providers={providers} request={request} onChange={next => value.set(next)} />
    <View style={{ width: 216 }}>
      <ModelPicker fullWidth testID="narrow" value={{ providerID: 'local', modelID: 'second', variant: 'extended-reasoning-high-for-long-running-work' }} providers={providers} request={request} onChange={next => value.set(next)} />
    </View>
    <Text>{invalid() ? 'Unexpected request' : ready() ? 'Preferences loaded' : 'No reads'}</Text>
    <Text>{'Selection ' + value().modelID + '/' + (value().variant || 'none')}</Text>
    <Text>{'Recent ' + recent()}</Text>
  </View>;
}
mount(ControlledPicker);
