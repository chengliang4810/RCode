import { effect, lifecycle, platform, Scroll, untracked, View, type ScrollRef } from 'nsh';
import { Button } from 'nsh/base';
import { Icon } from './Icon';
import { t } from './i18n';
import { androidNavigationHeaderTopInset } from './navigation-inset';
import type { SettingsCallbacks, SettingsRoute } from './settings';
import {
  createStore,
  SettingsActionButton,
  SettingsFeedback,
  SettingsGroup,
  SettingsHeaderIconButton,
  SettingsRow,
  SettingsSheetLoading,
  SettingsValue,
  settingsPageContent,
  settingsPageLifetime,
  settingsPalette,
  settingsPullToRefresh,
  type SettingsOperation,
} from './settings-controls';
import { createSettingsTargetNavigation } from './settings-search-core';
import { SettingsTarget } from './settings-target';
import {
  readMcpServerRows,
  mcpRuntimeDisabled,
  mcpStatusKey,
  type McpServerRow,
} from './settings-mcp-servers-core';

const isDesktop = () => platform?.desktop === true;

export function SettingsMcpServers(props: SettingsCallbacks & SettingsRoute & { directory?: string; active?: boolean }) {
  const pageCurrent = () => props.active !== false && lifecycle() === 'active';
  const state = settingsPageLifetime(pageCurrent);
  const [s, setS] = createStore({
    mcpRows: [] as McpServerRow[],
    mcpBusy: '' as string,
  });
  let scroll!: ScrollRef;
  const navigation = createSettingsTargetNavigation(
    () => scroll,
    state.current,
    () => state.operation()?.current ?? (() => false),
    androidNavigationHeaderTopInset,
  );

  async function load(op: SettingsOperation | null = state.operation()) {
    if (!op?.current()) return;
    await state.perform(async lane => {
      const mcpRows = await readMcpServerRows(lane.request, props.directory);
      if (!lane.current()) return;
      setS({
        mcpRows,
      });
      state.ready.set(true);
    }, op);
  }

  async function toggleMcp(row: McpServerRow) {
    const op = state.operation();
    if (!op?.current() || s.mcpBusy() || mcpRuntimeDisabled(row)) return;
    const isConnected = row.status === 'connected';
    const action = isConnected ? 'disconnect' : 'connect';
    const location = props.directory ? `?location%5Bdirectory%5D=${encodeURIComponent(props.directory)}` : '';
    setS('mcpBusy', row.name);
    try {
      await op.transaction(`/api/mcp/${encodeURIComponent(row.name)}/${action}${location}`, 'POST');
      if (!op.current()) return;
      const next = await readMcpServerRows(op.request, props.directory);
      if (op.current()) setS('mcpRows', next);
    } catch {
      if (op.current()) state.error.set(t('settings.globalConfig.toast.saveFailed'));
    } finally {
      if (s.mcpBusy() === row.name) setS('mcpBusy', '');
    }
  }
  function statusLabel(status: string) {
    const key = mcpStatusKey(status);
    return key ? t(key) : status || undefined;
  }

  effect(() => {
    const op = state.operation();
    const active = pageCurrent();
    untracked(() => {
      if (active && op?.current() && !state.ready() && !state.busy()) {
        void load(op);
      }
    });
  });
  state.observeOperation(op => {
    state.ready.set(false);
    if (op && pageCurrent()) void load(op);
  });


  return (
    <View class="flex-1">
      <Scroll
        ref={scroll}
        onScroll={navigation.onScroll}
        class="flex-1"
        contentStyle={settingsPageContent()}
        onScrollDragEnd={settingsPullToRefresh(() => { void load(); })}
      >
        <SettingsFeedback state={state} />

        <SettingsTarget id="mcp-servers.mcp" target={props.target} onReveal={navigation.reveal}>
          <SettingsGroup
            label={t('settings.page.mcp.title')}
            actions={
              <SettingsHeaderIconButton
                testID="settings-mcp-servers-mcp-add"
                placement="group"
                accessibilityLabel={t('settings.mcp.sidebar.actions.addServerTitle')}
                disabled={state.busy()}
                onPress={() => props.onOpen({ page: 'mcp', directory: props.directory, create: true })}
              >
                <Icon name="add" size={isDesktop() ? 15 : 18} />
              </SettingsHeaderIconButton>
            }
          >
            <Each of={s.mcpRows()} key={row => row.name}>
              {(row, index) => (
                <SettingsRow
                  separated={index() > 0}
                  label={row().name}
                  description={statusLabel(row().status)}
                  onLabelPress={() => props.onOpen({ page: 'mcp', directory: props.directory, entity: row().name })}
                >
                  <View class="flex-row items-center gap-2">
                    <View
                      style={{
                        width: 7,
                        height: 7,
                        borderRadius: 3.5,
                        backgroundColor: row().status === 'connected' ? settingsPalette().onlineDot : settingsPalette().offlineDot,
                      }}
                    />
                    <SettingsActionButton
                      compact
                      testID={`settings-mcp-servers-mcp-toggle-${row().name}`}
                      disabled={state.busy() || !!s.mcpBusy() || mcpRuntimeDisabled(row())}
                      label={t(row().status === 'connected' ? 'settings.mcp.page.actions.disconnect' : 'settings.mcp.page.actions.connect')}
                      onPress={() => { void toggleMcp(row()); }}
                    />
                    <Button
                      testID={`settings-mcp-servers-mcp-edit-${row().name}`}
                      accessibilityLabel={row().name}
                      class="h-7 w-7 items-center justify-center rounded-md active:opacity-70"
                      hoverStyle={isDesktop() ? { backgroundColor: settingsPalette().rowHover } : undefined}
                      onPress={() => props.onOpen({ page: 'mcp', directory: props.directory, entity: row().name })}
                    >
                      <Icon name="arrow-right-s" size={16} color={settingsPalette().chevron} />
                    </Button>
                  </View>
                </SettingsRow>
              )}
            </Each>
            <If when={state.ready() && !s.mcpRows().length}>
              <SettingsRow
                label={t('settings.mcp.page.empty.selectServer')}
                description={t('settings.mcp.page.empty.addNewOne')}
              />
            </If>
          </SettingsGroup>
        </SettingsTarget>
      </Scroll>
      <If when={state.busy() && !state.ready()}>
        <SettingsSheetLoading active={pageCurrent()} />
      </If>
    </View>
  );
}
