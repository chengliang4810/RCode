import { signal } from 'nsh';
import { t } from './i18n';
import { record, text, type Row } from './model';
import { SettingsActionButton, SettingsFeedback, SettingsGroup, SettingsRow, SettingsValue, settingsPageLifetime, type SettingsOperation } from './settings-controls';
import { settingsObject, settingsRows } from './settings-protocol';
import { mcpRuntimeDisabled, mcpStatusKey } from './settings-mcp-servers-core';

export function SettingsMcpLive(props: { name: string; directory?: string; disabled: boolean }) {
  const state = settingsPageLifetime(), server = signal<Row>({});
  const location = props.directory ? `?location%5Bdirectory%5D=${encodeURIComponent(props.directory)}` : '';
  async function snapshot(op: SettingsOperation | null = state.operation()) {
    if (!op?.current()) return;
    const current = settingsRows(settingsObject(await op.request(`/api/mcp${location}`)).data).find(i => i.name === props.name);
    if (op.current()) { server.set(current || {}); state.ready.set(true); }
  }
  void state.perform(snapshot);
  state.observeOperation(op => { if (op) void state.perform(snapshot, op); });
  const status = () => text(record(server().status).status) || text(server().status);
  const label = () => {
    const key = mcpStatusKey(status());
    return key ? t(key) : status();
  };
  const disabled = (action: string) => props.disabled || state.busy() || !state.ready() ||
    mcpRuntimeDisabled({ status: status(), error: text(record(server().status).error) }) ||
    (action === 'connect') === (status() === 'connected');
  return <>
    <SettingsFeedback state={state} />
    <SettingsGroup label={t('settings.mcp.page.status.runtimeStatus')}>
      <If when={!!status()}><SettingsRow><SettingsValue>{label()}</SettingsValue></SettingsRow></If>
      <Each of={['connect', 'disconnect'] as const}>{(action, index) => <SettingsRow separated={!!status() || index() > 0}>
        <SettingsActionButton label={t(action() === 'connect' ? 'settings.mcp.page.actions.connect' : 'settings.mcp.page.actions.disconnect')} disabled={disabled(action())}
          onPress={() => { if (!disabled(action())) void state.perform(async op => { await op.transaction(`/api/experimental/mcp/${encodeURIComponent(props.name)}/${action()}${location}`, 'POST'); await snapshot(op); }); }} />
      </SettingsRow>}</Each>
    </SettingsGroup>
  </>;
}
