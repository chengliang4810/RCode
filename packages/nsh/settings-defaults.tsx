import { platform, Text, View, type ViewRef } from 'nsh';
import { t } from './i18n';
import { record, text, type Row } from './model';
import type { SettingsRoute } from './settings';
import { type ModelRef, type PickerModel } from './chat-models-helpers';
import { ModelPicker } from './model-picker';
import { settingsCatalogModels, settingsSummaryModelPatch, settingsSummaryDefaults, settingsSummaryPrompts } from './settings-defaults-core';
import { createStore, SettingsActionButton, SettingsCodeEditor, SettingsFeedback, SettingsGroup, SettingsRow, settingsPageLifetime, settingsPalette, settingsType, type SettingsOperation } from './settings-controls';
import { readSettingsCollection, settingsObject } from './settings-protocol';
import { SettingsTarget } from './settings-target';

const isDesktop = () => platform?.desktop === true;

const PROMPT_FIELDS = [
  { key: 'summaryCommitPrompt', id: 'summary-ai.commit-prompt', label: 'settings.gcode.defaults.summary.commitPrompt' },
  { key: 'summarySessionTitlePrompt', id: 'summary-ai.title-prompt', label: 'settings.gcode.defaults.summary.sessionTitlePrompt' },
] as const;

export function SettingsDefaults(props: SettingsRoute & { directory?: string; onReveal?: (node: ViewRef) => void }) {
  const state = settingsPageLifetime(), directory = props.directory;
  const [s, setS] = createStore({ settings: {} as Row, providers: [] as Row[], models: [] as PickerModel[], catalogBusy: false, catalogReady: false, prompts: { ...settingsSummaryDefaults }, savedPrompts: { ...settingsSummaryDefaults } });
  const summaryModelRef = (): ModelRef => ({ providerID: text(s.settings().summaryProviderID), modelID: text(s.settings().summaryModelID) });
  const promptsDirty = () => Object.keys(settingsSummaryDefaults).some(k => s.prompts()[k as keyof typeof settingsSummaryDefaults] !== s.savedPrompts()[k as keyof typeof settingsSummaryDefaults]);

  async function loadCatalog(op: SettingsOperation | null = state.operation()) {
    if (!op?.current() || s.catalogBusy()) return;
    setS('catalogBusy', true);
    try {
      const [preferences, providers] = await Promise.all([
        op.request('/api/config/settings').then(settingsObject),
        readSettingsCollection(op.request, 'providers', directory),
      ]);
      if (op.current()) setS({ providers, models: settingsCatalogModels(providers, preferences), catalogReady: true });
    } catch {
      if (op.current()) setS('catalogReady', false);
    } finally {
      if (op.current()) setS('catalogBusy', false);
    }
  }
  async function load(op: SettingsOperation | null = state.operation()) {
    if (!op?.current()) return;
    await state.perform(async lane => {
      const value = settingsObject(await lane.request('/api/config/settings'));
      if (!lane.current()) return;
      const initial = promptsDirty() ? null : settingsSummaryPrompts(value);
      setS({ settings: value, ...(initial ? { prompts: initial, savedPrompts: initial } : {}) });
      state.ready.set(true);
    }, op);
    if (state.ready()) await loadCatalog(op);
  }
  void load();
  state.observeOperation(op => { setS('catalogBusy', false); if (op) void load(op); });

  const savePatch = (patch: Row, op: SettingsOperation | null = state.operation()) => !op?.current() ? Promise.resolve() : state.perform(async lane => {
    await lane.transaction('/api/config/settings', 'PUT', patch);
    if (lane.current()) { setS('settings', { ...s.settings(), ...patch }); state.notice.set(t('filesView.editor.saved')); }
  }, op);
  function savePrompt(key: keyof typeof settingsSummaryDefaults) {
    const value = s.prompts()[key];
    if (busy() || value === s.savedPrompts()[key]) return;
    void state.perform(async op => {
      await op.transaction('/api/config/settings', 'PUT', { [key]: value });
      if (op.current()) setS('savedPrompts', { ...s.savedPrompts(), [key]: value });
    });
  }
  const busy = () => state.busy() || !state.ready();
  const renderSummaryModelPicker = () => (
    <ModelPicker
      testID="settings-summary-model"
      value={summaryModelRef()}
      providers={s.providers()}
      providersReady={s.catalogReady()}
      loading={s.catalogBusy()}
      reload={() => loadCatalog()}
      current={state.current}
      request={(...args) => { const lane = state.operation(); return lane?.current() ? lane.request(...args) : Promise.reject(new Error('Runtime changed')); }}
      disabled={busy() || !s.catalogReady() || s.catalogBusy()}
      showVariants={false}
      allowClear
      emptyLabel={t('settings.gcode.defaults.summary.providerModelDefault')}
      accessibilityLabel={t('settings.gcode.defaults.summary.providerModel')}
      onChange={next => {
        const value = next.providerID && next.modelID ? `${next.providerID}/${next.modelID}` : '';
        void savePatch(settingsSummaryModelPatch(value, s.models()));
      }}
    />
  );
  const testConnection = () => { void state.perform(async op => { const r = record(await op.request('/api/small-model/test', 'POST', { mode: 'provider', providerID: text(s.settings().summaryProviderID), modelID: text(s.settings().summaryModelID) })); if (r.ok !== true) throw new Error(t('settings.gcode.defaults.summary.testError.provider', { code: text(r.code) || 'generation_failed' })); if (op.current()) state.notice.set(t('settings.gcode.defaults.summary.testConnectionOk')); }); };

  return <View class="gap-5">
    <SettingsFeedback state={state} />
    <If when={state.ready()}>
      <SettingsGroup label={t('settings.page.summaryAI.title')}><SettingsTarget id="summary-ai.configuration" target={props.target} onReveal={props.onReveal}><SettingsRow label={t('settings.gcode.defaults.summary.providerModel')} layout={isDesktop() ? 'inline' : 'stacked'}><View class="flex-row flex-wrap items-center justify-end gap-2">
        {renderSummaryModelPicker()}
        <SettingsTarget id="summary-ai.test-connection" target={props.target} onReveal={props.onReveal}><SettingsActionButton compact disabled={busy()} label={t(state.busy() ? 'settings.gcode.defaults.summary.testingConnection' : 'settings.gcode.defaults.summary.testConnection')} onPress={testConnection} /></SettingsTarget>
      </View></SettingsRow></SettingsTarget></SettingsGroup>
      <SettingsGroup label={t('settings.gcode.defaults.summary.promptTitle')}>
        <Each of={PROMPT_FIELDS}>{(f, i) => <SettingsTarget id={f().id} target={props.target} onReveal={props.onReveal}><SettingsRow separated={i() > 0} layout="stacked">
          <View class="flex-col w-full" style={{ gap: 10, paddingVertical: 4 }}>
            <View class="flex-row items-center justify-between gap-3 w-full">
              <Text style={{ ...settingsType('label'), color: settingsPalette().label }}>{t(f().label)}</Text>
              <SettingsActionButton compact disabled={busy()} label={t('settings.common.actions.reset')} onPress={() => { setS('prompts', { ...s.prompts(), [f().key]: settingsSummaryDefaults[f().key] }); savePrompt(f().key); }} />
            </View>
            <SettingsCodeEditor testID={`settings-basics-${f().key}`} accessibilityLabel={t(f().label)} language="markdown" variant="inset" minRows={4} maxRows={10} maxHeight={220} disabled={busy()} value={s.prompts()[f().key]} onBlur={() => savePrompt(f().key)} onChange={v => setS('prompts', { ...s.prompts(), [f().key]: v })} />
          </View>
        </SettingsRow></SettingsTarget>}</Each>
      </SettingsGroup>
    </If>
  </View>;
}
