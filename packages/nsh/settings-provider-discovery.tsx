import { cleanup, List, Text, View } from 'nsh';
import { Icon } from './Icon';
import { t } from './i18n';
import { text, type Row } from './model';
import { NativeSheet } from './native-sheet';
import { editModel, type ModelDraft } from './settings-model-draft';
import { createStore, SettingsActionButton, SettingsConfirmButton, SettingsEditorSheetHeader, SettingsTextInput, settingsCanvasStyle, settingsPalette, settingsType } from './settings-controls';

type Candidate = { draft: ModelDraft; configured: boolean };

export function createProviderDiscovery(options: {
  models: () => ModelDraft[];
  request: () => Promise<Row[]>;
  apply: (models: ModelDraft[]) => void;
}) {
  const [s, set] = createStore({
    open: false, loading: false, failure: '' as '' | 'settings.providers.custom.discoveryAuthFailed' | 'settings.providers.custom.discoveryFailed', invalid: '', filter: '',
    rows: [] as Candidate[], selected: new Set<string>(), edits: new Map<string, ModelDraft>(),
  });
  let generation = 0;
  const close = () => {
    generation++;
    set.reset();
  };
  cleanup(() => { generation++; });
  async function open() {
    const ticket = ++generation;
    set({ open: true, loading: true, failure: '', invalid: '', filter: '', rows: [], selected: new Set(), edits: new Map() });
    try {
      const results = await options.request();
      if (ticket !== generation) return;
      const current = new Map(options.models().map(m => [m.id, m]));
      const selected = new Set<string>(), rows: Candidate[] = [];
      for (const item of results) {
        const id = text(item.id).trim();
        if (!id || selected.has(id)) continue;
        selected.add(id);
        const existing = current.get(id);
        const draft = existing ?? {
          id, name: text(item.name) || id, tools: item.tools !== false, vision: item.vision === true,
          context: item.context ? String(item.context) : '', output: item.output ? String(item.output) : '',
        };
        rows.push({ draft, configured: !!existing });
      }
      set({ rows, selected, loading: false });
    } catch (error) {
      if (ticket !== generation) return;
      const authFailed = error && typeof error === 'object' && 'code' in error && error.code === 'MODEL_AUTH_FAILED';
      set({ loading: false, failure: authFailed ? 'settings.providers.custom.discoveryAuthFailed' : 'settings.providers.custom.discoveryFailed' });
    }
  }
  const filtered = () => {
    const q = s.filter().trim().toLowerCase();
    return q ? s.rows().filter(({ draft }) => draft.id.toLowerCase().includes(q) || draft.name.toLowerCase().includes(q)) : s.rows();
  };
  function select(ids: string[], checked: boolean) {
    const next = new Set(s.selected());
    for (const id of ids) checked ? next.add(id) : next.delete(id);
    set({ selected: next, invalid: '' });
  }
  const allSelected = () => {
    const rows = filtered(), selected = s.selected();
    return rows.length > 0 && rows.every(row => selected.has(row.draft.id));
  };
  function update(model: ModelDraft) {
    set({ edits: new Map(s.edits()).set(model.id, model), invalid: '' });
  }
  function confirm() {
    if (!s.open() || s.loading() || !!s.failure() || !s.selected().size) return;
    const current = options.models(), merged = new Map(current.map(m => [m.id, m]));
    for (const { draft } of s.rows()) {
      if (!s.selected().has(draft.id)) continue;
      const model = s.edits().get(draft.id) ?? draft;
      if (model.context && (!/^\d+$/.test(model.context) || !Number.isSafeInteger(+model.context) || +model.context < 1 || +model.context < Number(model.output))) {
        set({ invalid: model.id, filter: model.id });
        return;
      }
      if (!merged.has(model.id) || model.context !== draft.context || model.vision !== draft.vision) merged.set(model.id, model);
    }
    const next = [...merged.values()];
    close();
    if (next.length !== current.length || next.some((m, i) => m !== current[i])) options.apply(next);
  }
  const palette = () => settingsPalette();
  const render = () => <NativeSheet testID="settings-provider-discovery" open={s.open()} popupStyle={settingsCanvasStyle()} detents={[.85, 1]} onOpenChange={e => { if (!e.open) close(); }}>
    <SettingsEditorSheetHeader title={t('settings.providers.custom.fetchModels')} closeTestID="provider-discovery-cancel" onClose={close} actions={
      <SettingsConfirmButton testID="provider-discovery-confirm" label={t('gitView.stashes.actions.apply')} disabled={s.loading() || !!s.failure() || !s.selected().size} onPress={confirm} />
    } />
    <If when={s.open()}>
      <If when={s.loading() || !!s.failure() || !s.rows().length}>
        <View class="flex-1 items-center justify-center gap-3 px-5">
          <Text testID="provider-discovery-message" style={{ ...settingsType('label'), textAlign: 'center', color: palette().secondaryLabel }}>{t(s.loading() ? 'common.loading' : s.failure() || 'settings.providers.custom.discoveryEmpty')}</Text>
          <If when={!s.loading()}>
            <View class="w-full flex-row justify-center">
              <SettingsActionButton compact testID="provider-discovery-retry" label={t('common.actionRetry')} onPress={() => { void open(); }} />
            </View>
          </If>
        </View>
      </If>
      <If when={s.rows().length > 0}>
        <View class="gap-2" style={{ padding: 14 }}>
          <SettingsTextInput fullWidth testID="provider-discovery-filter" accessibilityLabel={t('settings.providers.page.models.filterPlaceholder')} placeholder={t('settings.providers.page.models.filterPlaceholder')} value={s.filter()} onChange={next => set('filter', next)} />
          <View class="flex-row items-center justify-between gap-2">
            <SettingsActionButton compact testID="provider-discovery-all" disabled={!filtered().length}
              label={t(allSelected() ? 'settings.skills.catalog.installFromRepo.actions.selectNone' : 'settings.skills.catalog.installFromRepo.actions.selectAll')}
              onPress={() => select(filtered().map(row => row.draft.id), !allSelected())} />
            <Text style={{ ...settingsType('helper'), color: palette().secondaryLabel, fontVariant: ['tabular-nums'] }}>{t('settings.skills.catalog.installFromRepo.selectedCount', { selected: s.selected().size, total: s.rows().length })}</Text>
          </View>
          <If when={!!s.invalid()}><Text role="alert" style={{ color: palette().label }}>{s.invalid()} · {t('settings.providers.custom.invalidModel')}</Text></If>
          <If when={!filtered().length}><Text style={{ color: palette().secondaryLabel }}>{t('settings.providers.page.models.noModelsMatchFilter')}</Text></If>
        </View>
        <List class="flex-1" each={filtered()} keyExtractor={row => row.draft.id}>{row => {
          const id = () => row().draft.id;
          const model = () => s.edits().get(id()) ?? row().draft;
          const checked = () => s.selected().has(id());
          return <View class="flex-row flex-wrap items-center gap-2" style={{ paddingHorizontal: 14, paddingVertical: 8 }}>
            <View role="checkbox" accessible testID={`provider-discovery-select-${id()}`} accessibilityLabel={id()} accessibilityState={{ checked: checked() }}
              class="flex-row flex-1 items-center gap-2" style={{ minWidth: 140, minHeight: 34 }} onPress={() => select([id()], !checked())}>
              <Icon name={checked() ? 'checkbox' : 'checkbox-blank'} size={17} color={palette().label} />
              <View class="flex-1 min-w-0">
                <Text style={{ ...settingsType('label'), color: palette().label }}>{id()}</Text>
                <If when={row().configured}><Text style={{ ...settingsType('helper'), color: palette().secondaryLabel }}>{t('directoryExplorerDialog.actions.alreadyAdded')}</Text></If>
              </View>
            </View>
            <View class="flex-row items-center gap-2">
              <Text style={{ ...settingsType('helper'), color: palette().secondaryLabel }}>{t('chat.modelControls.context')}</Text>
              <View style={{ width: 100 }}>
                <SettingsTextInput fullWidth testID={`provider-discovery-context-${id()}`} accessibilityLabel={t('settings.providers.custom.context') + ' ' + id()} value={model().context}
                  onChange={value => update(editModel(model(), 'context', value))} />
              </View>
              <View role="checkbox" accessible testID={`provider-discovery-vision-${id()}`} accessibilityLabel={t('settings.providers.custom.vision') + ' ' + id()}
                accessibilityState={{ checked: model().vision }} class="flex-row items-center gap-1" style={{ minHeight: 34 }}
                onPress={() => update(editModel(model(), 'vision', !model().vision))}>
                <Icon name={model().vision ? 'checkbox' : 'checkbox-blank'} size={16} color={palette().label} />
                <Text style={{ ...settingsType('helper'), color: palette().label }}>{t('chat.image.actions.sheetTitle')}</Text>
              </View>
            </View>
          </View>;
        }}</List>
      </If>
    </If>
  </NativeSheet>;
  return { open, close, visible: s.open, render };
}
