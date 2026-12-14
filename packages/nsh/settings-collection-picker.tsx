import { FeaturesModelPicker } from './features-model-picker';
import { parseModelIdentifier } from './shared/lib/modelIdentifier';
import { t } from './i18n';
import type { Row } from './model';
import { SettingsRow, settingsPageLifetime, type SettingsOperation } from './settings-controls';
import { scopedSettingsPath, settingsObject, settingsRows } from './settings-protocol';
import { createStore } from './kit';

/** The existing composable picker owns preferences/presentation, never feature editor state. */
export function SettingsCollectionPicker(props: { value: string; directory?: string; disabled: boolean; current: () => boolean; onChange: (value: string) => void }) {
  const state = settingsPageLifetime(props.current);
  const [s, setS] = createStore({ providers: [] as Row[], partial: false });
  const load = (op: SettingsOperation | null = state.operation()) => op?.current() ? state.perform(async lane => {
    const next = settingsObject(await lane.request(scopedSettingsPath('/api/config/catalog/providers', props.directory)));
    if (next.schemaVersion !== 1) throw new Error(t('assistants.state.invalidConfiguration'));
    if (lane.current()) setS({ providers: settingsRows(next.providers), partial: next.partial === true || next.complete === false });
  }, op) : Promise.resolve();
  void load(); state.observeOperation(op => { if (op) void load(op); });
  const selected = () => { const v = parseModelIdentifier(props.value); return { providerID: v?.providerId || '', modelID: v?.modelId || '', variant: v?.variant || '' }; };
  return <SettingsRow label={t('settings.agents.page.field.overrideModel')}>
    <FeaturesModelPicker providers={s.providers()} directory={props.directory} selected={selected()} disabled={props.disabled} loading={state.busy()} error={state.error()} partial={s.partial()} current={props.current} request={(...args) => { const lane = state.operation(); return lane?.current() ? lane.request(...args) : Promise.reject(new Error('Runtime changed')); }} reload={() => { void load(); }} onChange={next => props.onChange(next.providerID && next.modelID ? `${next.providerID}/${next.modelID}${next.variant ? `#${next.variant}` : ''}` : '')} />
  </SettingsRow>;
}
