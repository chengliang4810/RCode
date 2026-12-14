import { Scroll, Text, View } from 'nsh';
import { token } from './appearance-colors';
import { t } from './i18n';
import { Icon } from './Icon';
import { text, type Row } from './model';
import type { SettingsCallbacks, SettingsRoute } from './settings';
import { createStore, SettingsFeedback, SettingsGroup, SettingsRow, SettingsSelectRow, SettingsToggleRow, settingsPageContent, settingsPageLifetime, type SettingsOperation } from './settings-controls';
import { settingsObject, settingsRows } from './settings-protocol';
import { gitIdentityColor } from './settings-git-fields';

const identityIcons: Record<string, Parameters<typeof Icon>[0]['name']> = { branch: 'git-branch', briefcase: 'briefcase', house: 'home', graduation: 'graduation-cap', code: 'code', heart: 'heart' };

function profileName(row: Row) {
  const name = text(row.name).trim() || text(row.userName).trim();
  return name && !name.includes('@') ? name : t('common.unavailable');
}

export function SettingsGit(_props: SettingsCallbacks & SettingsRoute & { active?: boolean }) {
  const state = settingsPageLifetime(), identities = settingsPageLifetime();
  const [s, setS] = createStore({ profiles: [] as Row[], defaultID: '', preferences: {} as Row });
  const loadProfiles = (op: SettingsOperation | null) => {
    if (!op?.current()) return;
    void identities.perform(async lane => {
      const rows = settingsRows(await lane.request('/api/git/identities'));
      if (!lane.current()) return;
      setS('profiles', rows.map(row => ({ id: text(row.id), name: profileName(row), icon: text(row.icon), color: text(row.color) })));
      identities.ready.set(true);
    }, op);
  };
  const load = (op: SettingsOperation | null) => {
    if (!op?.current()) return;
    void state.perform(async lane => {
      const settings = settingsObject(await lane.request('/api/config/settings'));
      if (!lane.current()) return;
      setS('defaultID', text(settings.defaultGitIdentityId));
      if (!state.ready()) setS('preferences', {
        gitmojiEnabled: settings.gitmojiEnabled === true,
        filesViewShowGitignored: settings.filesViewShowGitignored === true,
        gitChangesViewMode: settings.gitChangesViewMode || 'flat',
      });
      state.ready.set(true);
    }, op);
  };

  function changePreference(key: string, value: string | boolean) {
    if (state.busy() || !state.ready() || s.preferences()[key] === value) return;
    void state.perform(async op => {
      await op.transaction('/api/config/settings', 'PUT', { [key]: value });
      if (op.current()) setS('preferences', { ...s.preferences(), [key]: value });
    });
  }
  loadProfiles(identities.operation());
  identities.observeOperation(loadProfiles);
  load(state.operation());
  state.observeOperation(load);
  return <Scroll class="flex-1" keyboardShouldPersistTaps="handled" contentStyle={settingsPageContent()}>
    <SettingsFeedback state={state} />
    <SettingsFeedback state={identities} />
    <If when={identities.ready()}>
      <SettingsGroup label={t('settings.gitIdentities.page.section.title')}>
        <Each of={s.profiles()} key={r => text(r.id)}>{(p, i) => <SettingsRow separated={i() > 0} layout="stacked">
          <View testID={`settings-git-identity-${text(p().id)}`} class="min-w-0 flex-row items-center gap-3">
            <Icon name={identityIcons[text(p().icon)] ?? 'git-branch'} size={16} color={gitIdentityColor(text(p().color))} />
            <Text class="flex-1 min-w-0 text-sm" style={{ color: token('foreground'), numberOfLines: 1 }}>{text(p().name)}</Text>
            <If when={s.defaultID() === p().id}><Text class="text-xs" style={{ color: token('muted-foreground') }}>{t('settings.gitIdentities.page.badge.default')}</Text></If>
          </View>
        </SettingsRow>}</Each>
        <If when={!s.profiles().length}><SettingsRow label={t('settings.gitIdentities.page.empty.title')} layout="stacked" /></If>
      </SettingsGroup>
    </If>
    <If when={state.ready()}>
      <SettingsGroup label={t('settings.gcode.git.title')}>
        <SettingsSelectRow label={t('settings.gcode.git.changesViewTitle')} selectLabel={t('settings.gcode.git.changesViewAria')} value={text(s.preferences().gitChangesViewMode)} disabled={state.busy()} items={[{ value: 'flat', title: t('settings.gcode.git.option.flatList') }, { value: 'tree', title: t('settings.gcode.git.option.treeView') }]} onChange={next => changePreference('gitChangesViewMode', next)} />
        <SettingsToggleRow testID="settings-git-gitmoji" separated label={t('settings.gcode.git.enableGitmoji')} accessibilityLabel={t('settings.gcode.git.enableGitmojiAria')} checked={s.preferences().gitmojiEnabled === true} disabled={state.busy()} onChange={next => changePreference('gitmojiEnabled', next)} />
        <SettingsToggleRow separated label={t('settings.gcode.git.showGitignored')} accessibilityLabel={t('settings.gcode.git.showGitignoredAria')} checked={s.preferences().filesViewShowGitignored === true} disabled={state.busy()} onChange={next => changePreference('filesViewShowGitignored', next)} />
      </SettingsGroup>
    </If>
  </Scroll>;
}
