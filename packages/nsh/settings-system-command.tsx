import { effect, Scroll, signal, Text, untracked, View } from 'nsh';
import { Button } from 'nsh/base';
import { t } from './i18n';
import { nativeEditorTextStyle } from './native-editor-style';
import type { systemCommands } from './prompt-commands';
import type { SettingsCallbacks } from './settings';
import { confirmDiscardChanges, SettingsConfirmButton, SettingsFeedback, SettingsGroup, SettingsPageActions, SettingsRow, SettingsSheetLoading, SettingsTextInput, settingsAction, settingsPageContent, settingsPageLifetime, settingsPullToRefresh } from './settings-controls';
import { settingsObject } from './settings-protocol';

type Props = SettingsCallbacks & { command: typeof systemCommands[number]; active?: boolean };

export function SystemCommandEditor(props: Props) {
  const state = settingsPageLifetime(() => props.active !== false);
  const path = '/api/config/commands/' + props.command.name + '/instructions';
  const draft = signal(''), saved = signal(''), overridden = signal(false);
  const dirty = () => draft() !== saved();
  const locked = () => !state.current() || state.busy();
  const invalid = () => !draft().trim() || draft().length > 20000;
  const update = (method: 'GET' | 'PUT' | 'DELETE') => state.perform(async op => {
    const value = draft();
    const result = method === 'GET' ? settingsObject(await op.request(path))
      : await op.transaction(path, method, method === 'PUT' ? { text: value } : undefined);
    if (!op.current()) return;
    if (typeof result.text !== 'string' || !result.text.trim() || typeof result.overridden !== 'boolean'
      || (method === 'PUT' && result.text !== value) || (method === 'DELETE' && result.overridden)) {
      throw new Error(t(method === 'GET' ? 'settings.magicPrompts.page.toast.loadFailed' : 'settings.commands.page.toast.updateFailed'));
    }
    const preserveDraft = method === 'GET' && dirty();
    saved.set(result.text);
    if (!preserveDraft) draft.set(result.text);
    overridden.set(result.overridden);
    state.ready.set(true);
    if (method !== 'GET') state.notice.set(t(method === 'DELETE' ? 'settings.magicPrompts.page.toast.resetSuccess' : 'settings.magicPrompts.page.toast.saved'));
  });
  const back = async () => {
    const op = state.operation();
    if (op?.current() && !state.busy() && (!dirty() || await confirmDiscardChanges({ current: op.current })) && op.current()) props.onBack();
  };
  effect(() => {
    const blocked = state.busy() || dirty();
    untracked(() => props.onCollectionNavigation?.({ blocked, back: () => { void back(); } }));
  });
  state.observeOperation(op => { if (op) void update('GET'); });
  void update('GET');
  return <View class="flex-1">
    <Scroll class="flex-1" contentStyle={settingsPageContent()} keyboardShouldPersistTaps="handled" onScrollDragEnd={settingsPullToRefresh(() => { void update('GET'); })}>
      <SettingsFeedback state={state} />
      <If when={state.ready()}>
        <If when={!!state.error() && dirty()}><SettingsPageActions register={props.registerHeader}>
          <SettingsConfirmButton testID="system-command-retry" icon="refresh" inNavigationBar={!!props.registerHeader} label={t('settings.voice.volcengine.retry')} disabled={locked() || !dirty() || invalid()} onPress={() => { void update('PUT'); }} />
        </SettingsPageActions></If>
        <SettingsRow layout="flush" label={'/' + props.command.name + ' · ' + t(props.command.title)} description={t(props.command.description)} />
        <SettingsGroup label={t('settings.agents.page.section.systemPrompt')} actions={
          <Button testID="system-command-reset" class={settingsAction} disabled={locked() || !overridden() || dirty()} onPress={() => { void update('DELETE'); }}>
            <Text class="text-sm text-foreground">{t('settings.magicPrompts.page.actions.resetToDefault')}</Text>
          </Button>
        }>
          <SettingsRow layout="stacked" footer={<Text class={invalid() ? 'text-sm text-destructive' : 'text-sm text-muted-foreground'}>{t(invalid() ? 'settings.commands.system.invalid' : dirty() ? 'settings.magicPrompts.page.status.unsavedChanges' : overridden() ? 'settings.magicPrompts.page.status.usingSavedOverride' : 'settings.magicPrompts.page.status.usingBuiltinDefault')}</Text>}>
            <SettingsTextInput testID="system-command-text" accessibilityLabel={t('settings.agents.page.section.systemPrompt')} value={draft()} multiline inputStyle={nativeEditorTextStyle()} autoCapitalize="none" autoCorrect={false} disabled={locked()} onBlur={() => { if (!locked() && dirty() && !invalid()) void update('PUT'); }} onChange={value => draft.set(value)} />
          </SettingsRow>
        </SettingsGroup>
      </If>
      <If when={!state.ready() && !state.busy()}><Button class={settingsAction} onPress={() => { void update('GET'); }}><Text class="text-foreground">{t('contextPanel.preview.actions.retry')}</Text></Button></If>
    </Scroll>
    <If when={!state.ready() && state.busy()}><SettingsSheetLoading active={props.active} /></If>
  </View>;
}
