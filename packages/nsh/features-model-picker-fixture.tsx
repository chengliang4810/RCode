import { mount, safeArea, signal, Storage, View } from 'nsh';
import { FeaturesModelPicker } from './features-model-picker';
import type { ModelRef } from './chat-models-helpers';

const providers = Array.from({ length: 8 }, (_, p) => ({ id: `p${p}`, name: `Provider ${p}`, models: Object.fromEntries(Array.from({ length: 50 }, (_, m) => {
  const id = `m${p}-${m}`;
  return [id, { id, name: `Bulk ${p}-${m}`, variants: { low: {}, high: {} } }];
})) }));

function PickerFixture() {
  const selected = signal<ModelRef>({ providerID: 'p0', modelID: 'm0-0' });
  let release: (() => void) | undefined;
  let writes = 0, selections = 0;
  async function request(path: string, method = 'GET', body?: unknown) {
    if (path !== '/api/config/settings') throw new Error('unexpected picker request');
    const key = 'picker.preferences';
    if (method === 'GET') return JSON.parse(await Storage.getItem(key) ?? '{}');
    if (method !== 'PUT') throw new Error('unexpected picker mutation');
    const accepted = new Promise<void>(resolve => { release = resolve; });
    await Storage.setItem(key, JSON.stringify(body));
    await accepted;
    await Storage.setItem('picker.receipt', JSON.stringify({ writes: ++writes, selections }));
    return body;
  }
  return <View class="flex-1" style={{ paddingTop: safeArea().top }}>
    <FeaturesModelPicker providers={providers} selected={selected()} disabled={false} loading={false} error="" partial={false}
      current={() => true} request={request} reload={() => { release?.(); release = undefined; }} onChange={value => { selections++; selected.set(value); }} />
  </View>;
}
mount(PickerFixture);
