import { cleanup, Clipboard, computed, effect, platform, Scroll, Text, untracked, View, type ViewStyle } from 'nsh';
import { Button, Input, Popover } from 'nsh/base';
import { isAvailable as isDesktopAvailable, titleBar, windowState } from 'nsh/desktop';
import { windowsCaption } from './windows-caption';
import { Icon } from './Icon';
import { t } from './i18n';
import {
  createActive,
  createQuery,
  createScopeLane,
  createStore,
  type ScopeLane,
  type ScopeLaneController,
} from './kit';
import { mcpRuntimeDisabled, mcpStatusKey, readMcpServerRows } from './settings-mcp-servers-core';
import { connectionLabel, record, text, type Connection, type ChatTarget, type Session } from './model';
import { DesktopCheckoutButton } from './desktop-work-status';
import { buildDeepLink } from './shared/apps/deepLinks';
import { canSplitDesktopSession } from './desktop-session-pool';
import { app, sessionIndexPins } from './state';
import { toggleDesktopSessionPinned } from './desktop-session-mutations';
import {
  desktopInstanceChoices,
  openNewDesktopWindow,
  switchDesktopWindowConnection,
} from './desktop-window-manager';
import {
  desktopState,
  useDesktopWindowActions,
} from './desktop-state';
import {
  createDesktopSessionTitleMotion,
  DESKTOP_BTN_TRANSITION,
  DESKTOP_ICON_SPRING_ACTIVE_STYLE,
  DesktopSpinner,
  desktopIconSpringHoverStyle,
  desktopSpringTransition,
} from './desktop-motion';
import {
  DESKTOP_BUTTON_ACTIVE_STYLE,
  DESKTOP_GEOMETRY,
  desktopButtonHoverStyle,
  desktopButtonStyle,
  desktopColorWithAlpha,
  desktopGlassDividerColor,
  desktopGlassHoverFill,
  desktopGlassInsetFill,
  DESKTOP_GLASS_POPOVER_FADE_CLASS,
  desktopGlassPopoverStyle,
  desktopGlassSelectionStyle,
  desktopGlassToolbarCapsuleActiveStyle,
  desktopGlassToolbarCapsuleStyle,
  desktopIconButtonHoverStyle,
  desktopIconButtonStyle,
  desktopPalette,
  desktopStageOpaqueColor,
  desktopInterfaceFont,
} from './desktop-theme';

const desktopHostConnectionIcon = ({ isLocal, isRelay }: { isLocal: boolean; isRelay: boolean }) => isLocal ? 'connection-local' : isRelay ? 'connection-relay' : 'connection-lan';
const isMac = () => platform.os === 'macos';
const isWindows = () => platform.os === 'windows';

function isLoopbackHostUrl(raw: string | undefined): boolean {
  if (!raw) return false;
  try {
    const host = new URL(raw).hostname.toLowerCase();
    return host === 'localhost' || host === '127.0.0.1' || host === '::1' || host === '[::1]';
  } catch {
    return false;
  }
}

/** Connection-aware ScopeLane wrapper for persistent desktop titlebar controls. */
function createDesktopHostLane(active: () => boolean = () => true): ScopeLaneController {
  const [st, setSt] = createStore<{ ctrl: ScopeLaneController | null }>({ ctrl: null });
  const retireListeners = new Set<(prev: ScopeLane | null) => void>();
  const laneListeners = new Set<(next: ScopeLane | null) => void>();
  const connKey = computed(() => {
    const c = app.connection();
    return c ? `${c.id}\0${c.url}\0${c.authorizationID ?? ''}` : '';
  });

  effect(() => {
    if (!connKey()) {
      setSt('ctrl', null);
      return;
    }
    const next = untracked(() => createScopeLane({ active, requireLifecycleActive: false }));
    const u1 = next.onRetire(prev => retireListeners.forEach(fn => fn(prev)));
    const u2 = next.onLane(l => laneListeners.forEach(fn => fn(l)));
    setSt('ctrl', next);
    cleanup(() => { u1(); u2(); });
  });
  cleanup(() => { retireListeners.clear(); laneListeners.clear(); });

  return {
    lane: () => st.ctrl()?.lane() ?? null,
    current: () => st.ctrl()?.current() ?? false,
    displayCurrent: () => st.ctrl()?.displayCurrent() ?? false,
    active: () => st.ctrl()?.active() ?? false,
    get identityKey() { return untracked(st.ctrl)?.identityKey ?? ''; },
    capture: () => {
      const ctrl = untracked(st.ctrl);
      if (!ctrl) throw new Error('page_operation_stale');
      return ctrl.capture();
    },
    onRetire: fn => { retireListeners.add(fn); return () => retireListeners.delete(fn); },
    onLane: fn => { laneListeners.add(fn); return () => laneListeners.delete(fn); },
  };
}

const DESKTOP_DEFAULT_LEFT_INSET = 12;

function resolveTitleBarLeftInset(params: {
  isMac: boolean;
  isDesktopAvailable: boolean;
  zoomFactor: number;
  titleBarLeft: number;
  windowMode?: string | null;
}): number {
  const z = params.zoomFactor > 0 ? params.zoomFactor : 1;
  if (params.isDesktopAvailable) {
    if (params.titleBarLeft > 0) return Math.ceil((params.titleBarLeft + 8) / z);
    if (params.isMac && params.windowMode === 'fullScreen') return DESKTOP_DEFAULT_LEFT_INSET;
  }
  return params.isMac ? Math.ceil(78 / z) : DESKTOP_DEFAULT_LEFT_INSET;
}

function titleBarLeftInset(): number {
  const z = desktopState.zoomFactor();
  const mac = isMac();
  if (isDesktopAvailable) {
    const tb = titleBar();
    if (tb.left > 0) {
      return resolveTitleBarLeftInset({
        isMac: mac,
        isDesktopAvailable: true,
        zoomFactor: z,
        titleBarLeft: tb.left,
      });
    }
    return resolveTitleBarLeftInset({
      isMac: mac,
      isDesktopAvailable: true,
      zoomFactor: z,
      titleBarLeft: 0,
      windowMode: mac ? (windowState()?.mode ?? null) : null,
    });
  }
  return resolveTitleBarLeftInset({
    isMac: mac,
    isDesktopAvailable: false,
    zoomFactor: z,
    titleBarLeft: 0,
  });
}

export function titleBarRightInset(zoom?: number): number {
  const width = windowsCaption().right;
  return width ? Math.ceil(width / (zoom ?? desktopState.zoomFactor())) : 0;
}

export function desktopLeftControlsClearance(): number {
  return titleBarLeftInset() + 80;
}

export function DesktopTitlebarLeftControls() {
  const { desktopOpenCommandPalette, desktopState, desktopToggleSidebar } = useDesktopWindowActions();
  const p = () => desktopPalette();
  const iconBtnStyle = () => ({
    width: 28,
    height: 28,
    borderRadius: 14,
    alignItems: 'center' as const,
    justifyContent: 'center' as const,
    ...desktopSpringTransition(),
  });
  return (
    <View
      testID="desktop-titlebar-left-controls"
      desktop={{ windowDrag: false }}
      style={{
        position: 'absolute',
        left: Math.max(8, titleBarLeftInset() + (isMac() ? 2 : -4)),
        top: isMac() ? 7 : 0,
        zIndex: 30,
        height: isMac() ? 34 : DESKTOP_GEOMETRY.headerHeight,
        paddingHorizontal: 5,
        flexDirection: 'row',
        alignItems: 'center',
        gap: 2,
        ...(isMac() && !desktopState.sidebarOpen() ? desktopGlassToolbarCapsuleStyle(999) : {}),
      }}
    >
      <Button
        testID="desktop-sidebar-toggle-button"
        accessibilityLabel={t('header.actions.openSessionsAria')}
        style={iconBtnStyle()}
        hoverStyle={desktopIconSpringHoverStyle()}
        activeStyle={DESKTOP_ICON_SPRING_ACTIVE_STYLE}
        onPress={desktopToggleSidebar}
      >
        <Icon name="layout-left" size={16} color={p().mutedForeground} />
      </Button>
      <Button
        testID="desktop-global-search-button"
        accessibilityLabel={t('helpDialog.item.openCommandPalette')}
        style={iconBtnStyle()}
        hoverStyle={desktopIconSpringHoverStyle()}
        activeStyle={DESKTOP_ICON_SPRING_ACTIVE_STYLE}
        onPress={() => desktopOpenCommandPalette(true)}
      >
        <Icon name="search" size={16} color={p().mutedForeground} />
      </Button>
    </View>
  );
}

export function DesktopSidebarTopBar() {
  return (
    <View
      testID="desktop-sidebar-topbar"
      desktop={{ windowDrag: true }}
      style={{
        height: isMac() ? 32 : DESKTOP_GEOMETRY.headerHeight,
        flexShrink: 0,
      }}
    />
  );
}

export function DesktopSessionHeading(props: {
  target: () => ChatTarget;
  title: () => string;
  onSplit?: (session: Session) => void;
  onRenamed?: (title: string) => void;
  onClose?: () => void;
}) {
  const { desktopState, desktopShowToast, desktopToggleWorkStatus } = useDesktopWindowActions();
  const prefix = props.onClose ? 'desktop-split-' : 'desktop-';
  const p = () => desktopPalette();
  const host = createDesktopHostLane();
  const key = computed(() => props.target()?.id + ':' + props.target()?.directory);
  const motion = createDesktopSessionTitleMotion(key);
  const [ui, setUi] = createStore({ open: false, split: false, editing: false, draft: '', saving: false });
  const close = () => setUi({ open: false, split: false });
  effect(() => { key(); setUi({ open: false, split: false, editing: false, draft: '', saving: false }); });
  const pinned = computed(() => sessionIndexPins().includes(props.target()?.id ?? ''));
  const choices = computed(() => {
    const chat = props.target();
    if (!ui.split() || !chat) return [];
    const sessions = app.sessions();
    const project = sessions.find(row => row.id === chat.id)?.projectID;
    return sessions.filter(row => canSplitDesktopSession(chat, project, row));
  });
  async function rename() {
    const chat = props.target();
    const lane = host.lane();
    const title = ui.draft().trim();
    if (!ui.editing() || ui.saving() || !chat || !lane?.current()) return;
    if (!title || title === props.title()) { setUi('editing', false); return; }
    const start = key();
    setUi('saving', true);
    try {
      await lane.request('/api/session/' + encodeURIComponent(chat.id) + '?directory=' + encodeURIComponent(chat.directory), 'PATCH', { title });
      if (!lane.current()) return;
      app.sessions.set(app.sessions().map(row => row.id === chat.id ? { ...row, title } : row));
      const active = desktopState.activeChat();
      if (active?.kind === 'session' && active.id === chat.id) desktopState.activeChat.set({ ...active, title });
      if (key() === start) { props.onRenamed?.(title); setUi('editing', false); }
    } catch {
      if (lane.current() && key() === start) desktopShowToast(t('native.feedback.failed'), 'error');
    } finally {
      if (lane.current() && key() === start) setUi('saving', false);
    }
  }
  function copyLink() {
    const chat = props.target();
    close();
    if (!chat) return;
    void Clipboard.writeText(buildDeepLink({ type: 'session', sessionId: chat.id, directory: chat.directory }))
      .then(() => desktopShowToast(t('sessions.sidebar.session.menu.copied'), 'success'))
      .catch(() => desktopShowToast(t('gitView.toast.copyFailed'), 'error'));
  }
  const iconStyle = { width: 28, height: 28, flexShrink: 0, alignItems: 'center' as const, justifyContent: 'center' as const, borderRadius: 8 };
  const rowStyle = { height: 32, paddingHorizontal: 8, flexDirection: 'row' as const, gap: 8, alignItems: 'center' as const, borderRadius: 6 };
  const rowLabel = () => ({ fontFamily: desktopInterfaceFont(), fontSize: 13, color: p().foreground, numberOfLines: 1, flexShrink: 1, textOverflow: 'ellipsis' as const });
  return (
    <>
      <Each of={props.target() ? [key()] : []} key={id => id}>
        {() => <DesktopCheckoutButton prefix={prefix} sessionId={props.target()?.id ?? ''} directory={props.target()?.directory ?? ''} />}
      </Each>
      <If when={ui.editing()} else={() => (
        <View testID={prefix + 'session-title'} tooltip={props.title()} style={{ ...motion.style, flexShrink: 1, minWidth: 0 }}>
          <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 13.5, fontWeight: '500', color: p().foreground, flexShrink: 1, minWidth: 0, numberOfLines: 1, textOverflow: 'ellipsis' }}>{props.title()}</Text>
        </View>
      )}>
        <View desktop={{ windowDrag: false }} style={{ flex: 1, minWidth: 0, maxWidth: 340 }}>
          <Input testID={prefix + 'title-edit'} autoFocus value={ui.draft()} disabled={ui.saving()}
            onChange={e => setUi('draft', e.value)} onBlur={() => { void rename(); }} onSubmit={() => { void rename(); }}
            captureKeys={['escape']} onKeyDown={e => { if (e.key === 'Escape') setUi('editing', false); }}
            style={{ height: 28, fontFamily: desktopInterfaceFont(), fontSize: 13, paddingHorizontal: 6, color: p().foreground, borderColor: p().primary, borderWidth: 1, borderRadius: 6 }} />
        </View>
      </If>
      <View desktop={{ windowDrag: false }} style={{ flexShrink: 0 }}>
        <Popover open={ui.open()} placement="bottom" align="start" offset={4} margin={8} closeOnEscape closeOnPressOutside
          onOpenChange={e => setUi({ open: e.open, split: false })}
          popupStyle={{ ...desktopGlassPopoverStyle(12), width: ui.split() ? 260 : 190, padding: 5 }}
          trigger={
            <View testID={prefix + 'session-menu'} role="button" tooltip={t('sessions.sidebar.session.menu.label')} accessibilityLabel={t('sessions.sidebar.session.menu.label')}
              style={iconStyle} hoverStyle={{ backgroundColor: desktopGlassHoverFill() }}>
              <Icon name="more" size={16} color={p().mutedForeground} />
            </View>
          }>
          <If when={ui.split()} else={() => (
            <View>
              <Button testID={prefix + 'session-title-pin'} style={rowStyle} hoverStyle={{ backgroundColor: desktopGlassHoverFill() }}
                onPress={() => {
                  const chat = props.target();
                  const lane = host.lane();
                  close();
                  if (chat && lane?.current()) void toggleDesktopSessionPinned(lane, chat.id);
                }}>
                <Icon name={pinned() ? 'unpin' : 'pushpin'} size={15} color={p().mutedForeground} />
                <Text style={rowLabel()}>{pinned() ? t('sessions.sidebar.session.menu.unpin') : t('sessions.sidebar.session.menu.pin')}</Text>
              </Button>
              <Button testID={prefix + 'rename'} style={rowStyle} hoverStyle={{ backgroundColor: desktopGlassHoverFill() }}
                onPress={() => { close(); setUi({ editing: true, draft: props.title() }); }}>
                <Icon name="pencil-ai" size={15} color={p().mutedForeground} />
                <Text style={rowLabel()}>{t('sessions.sidebar.session.menu.rename')}</Text>
              </Button>
              <If when={!!props.onSplit}>
                <Button testID={prefix + 'split'} style={rowStyle} hoverStyle={{ backgroundColor: desktopGlassHoverFill() }} onPress={() => setUi('split', true)}>
                  <Icon name="layout-column" size={15} color={p().mutedForeground} />
                  <Text style={rowLabel()}>{t('sessions.sidebar.session.menu.split')}</Text>
                </Button>
              </If>
              <If when={!props.onClose}>
                <Button testID="desktop-session-overview" style={rowStyle} hoverStyle={{ backgroundColor: desktopGlassHoverFill() }}
                  onPress={() => { close(); desktopToggleWorkStatus(); }}>
                  <Icon name="list-check-3" size={15} color={p().mutedForeground} />
                  <Text style={rowLabel()}>{t('chat.workStatus.ariaLabel')}</Text>
                </Button>
              </If>
              <Button testID={prefix + 'copy-link'} style={rowStyle} hoverStyle={{ backgroundColor: desktopGlassHoverFill() }} onPress={copyLink}>
                <Icon name="file-copy" size={15} color={p().mutedForeground} />
                <Text style={rowLabel()}>{t('sessions.sidebar.session.menu.copyLink')}</Text>
              </Button>
            </View>
          )}>
            <Scroll style={{ maxHeight: 300 }}>
              <Button style={rowStyle} hoverStyle={{ backgroundColor: desktopGlassHoverFill() }} onPress={() => setUi('split', false)}>
                <Icon name="arrow-left-s" size={15} color={p().mutedForeground} />
                <Text style={rowLabel()}>{t('sessions.sidebar.session.menu.split')}</Text>
              </Button>
              <If when={!choices().length}><Text style={{ ...rowLabel(), padding: 8 }}>{t('mobile.sessions.empty.noSessionsTitle')}</Text></If>
              <Each of={choices()} key={row => row.id}>
                {row => <Button testID={prefix + 'split-' + row().id} style={rowStyle} tooltip={row().title}
                  hoverStyle={{ backgroundColor: desktopGlassHoverFill() }} onPress={() => { const selected = row(); close(); props.onSplit?.(selected); }}>
                  <Text style={rowLabel()}>{row().title || row().id}</Text>
                </Button>}
              </Each>
            </Scroll>
          </If>
        </Popover>
      </View>
      <If when={!!props.onClose}>
        <Button desktop={{ windowDrag: false }} testID={prefix + 'close'} tooltip={t('gitView.common.close')} accessibilityLabel={t('gitView.common.close')}
          style={iconStyle} hoverStyle={{ backgroundColor: desktopGlassHoverFill() }} onPress={() => props.onClose?.()}>
          <Icon name="close" size={15} color={p().mutedForeground} />
        </Button>
      </If>
    </>
  );
}

export function DesktopHeader(props: {
  sessionTitle?: string;
  onSplit?: (session: Session) => void;
  onRenamed?: (title: string) => void;
  split?: boolean;
  onRefresh?: () => void;
}) {
  const {
    desktopCurrentDirectory,
    desktopState,
  } = useDesktopWindowActions();
  const p = () => desktopPalette();
  const leftSpacerWidth = () => (desktopState.sidebarOpen() ? 0 : desktopLeftControlsClearance());
  const activeChat = () => desktopState.activeChat();
  const activeDir = () => desktopCurrentDirectory(app.projects());

  const headerTitle = computed(() => {
    if (desktopState.newSessionDraftOpen() && !activeChat()) return '';
    if (props.sessionTitle && props.sessionTitle.trim()) return props.sessionTitle;
    const chat = activeChat();
    if (chat?.title) return chat.title;
    return app.projects().find(item => item.path === activeDir())?.name ?? 'GCode';
  });

  return (
    <View
      testID="desktop-header"
      desktop={{ windowDrag: true }}
      style={{
        position: 'absolute',
        top: 0,
        left: 0,
        right: 0,
        zIndex: DESKTOP_GEOMETRY.headerZIndex,
        height: DESKTOP_GEOMETRY.headerHeight,
        flexShrink: 0,
        flexDirection: 'row',
        alignItems: 'center',
        backgroundColor: desktopStageOpaqueColor(),
        paddingLeft: 10,
        paddingRight: !props.split && !desktopState.contextPanelOpen() ? rightPanelControlsInset() : 12,
      }}
    >
      <View
        accessible={false}
        accessibilityElementsHidden
        style={{
          position: 'absolute',
          top: DESKTOP_GEOMETRY.headerHeight,
          left: 0,
          right: 0,
          height: p().dark ? 14 : 8,
          pointerEvents: 'none',
          backgroundImage: `linear-gradient(to bottom, ${desktopStageOpaqueColor()} 0%, ${desktopColorWithAlpha(desktopStageOpaqueColor(), 0)} 100%)`,
        }}
      />
      <View desktop={{ windowDrag: false }} style={{ width: leftSpacerWidth(), flexShrink: 0 }} />

      <View
        desktop={{ windowDrag: true }}
        style={{ flex: 1, minWidth: 0, overflow: 'visible', flexDirection: 'row', alignItems: 'center', gap: 6 }}
      >
        <If when={activeChat()?.kind === 'session'} else={() => (
          <If when={!!headerTitle()}><Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 13.5, color: p().foreground, numberOfLines: 1 }}>{headerTitle()}</Text></If>
        )}>
          <DesktopSessionHeading target={() => activeChat()!} title={headerTitle} onSplit={props.onSplit} onRenamed={props.onRenamed} />
        </If>
      </View>

      <If when={!!activeChat()}>
        <DesktopInstancePicker shortcutOnly onRefresh={props.onRefresh} />
      </If>
    </View>
  );
}

export const rightPanelControlsInset = () => titleBarRightInset() + 74;

export function DesktopRightPanelControls() {
  const { desktopState, desktopToggleContextPanel, desktopOpenRightSidebar } = useDesktopWindowActions();
  const p = () => desktopPalette();
  const filesSelected = () => desktopState.contextPanelOpen() && desktopState.rightSidebarOpen() && desktopState.rightSidebarTab() === 'files';
  const controlStyle = (selected: boolean): ViewStyle => ({
    width: 28, height: 28, alignItems: 'center', justifyContent: 'center',
    ...desktopGlassSelectionStyle(selected, 14),
  });
  return (
    <View desktop={{ windowDrag: false }} style={{
      flexDirection: 'row', gap: 6, flexShrink: 0,
      position: 'absolute',
      top: (DESKTOP_GEOMETRY.headerHeight - 28) / 2,
      right: titleBarRightInset() + (isWindows() ? 3 : 8),
      zIndex: 30,
    }}>
      <Button
        testID="desktop-header-files-button"
        accessibilityLabel={t('contextPanel.actions.toggleFileTree')}
        desktop={{ windowDrag: false }}
        style={controlStyle(filesSelected())}
        hoverStyle={desktopIconSpringHoverStyle(desktopGlassHoverFill())}
        activeStyle={desktopGlassToolbarCapsuleActiveStyle()}
        onPress={() => desktopOpenRightSidebar('files')}
      >
        <Icon name="folder" size={16} color={filesSelected() ? p().foreground : p().mutedForeground} />
      </Button>
      <Button
        testID="desktop-header-right-panel-button"
        accessibilityLabel={t('contextPanel.actions.togglePanel')}
        desktop={{ windowDrag: false }}
        style={controlStyle(desktopState.contextPanelOpen())}
        hoverStyle={desktopIconSpringHoverStyle(desktopGlassHoverFill())}
        activeStyle={desktopGlassToolbarCapsuleActiveStyle()}
        onPress={desktopToggleContextPanel}
      >
        <Icon name="layout-right" size={16} color={desktopState.contextPanelOpen() ? p().foreground : p().mutedForeground} />
      </Button>
    </View>
  );
}

export function DesktopInstancePicker(props: { onRefresh?: () => void; shortcutOnly?: boolean }) {
  const { desktopCurrentDirectory, desktopState } = useDesktopWindowActions();
  const p = () => desktopPalette();
  const label = () => {
    const conn = app.connection();
    return conn ? connectionLabel(conn, t) : t('desktopHostSwitcher.instance.local');
  };
  const icon = () => {
    const conn = app.connection();
    const isRelay = conn?.transport === 'relay';
    return desktopHostConnectionIcon({
      isLocal: !conn || (!isRelay && (conn.id === 'local' || isLoopbackHostUrl(conn.url))),
      isRelay,
    });
  };
  return (
    <Popover
      open={desktopState.servicesMenuOpen()}
      placement="bottom"
      align={props.shortcutOnly ? 'end' : 'start'}
      offset={6}
      margin={10}
      closeOnEscape
      closeOnPressOutside
      onOpenChange={e => {
        if (e.open && !props.shortcutOnly) desktopState.servicesTab.set('instance');
        desktopState.servicesMenuOpen.set(e.open);
      }}
      popupStyle={{ ...desktopGlassPopoverStyle(16), width: 416, maxHeight: 540, padding: 10 }}
      popupStartingClass={DESKTOP_GLASS_POPOVER_FADE_CLASS}
      popupEndingClass={DESKTOP_GLASS_POPOVER_FADE_CLASS}
      trigger={props.shortcutOnly ? (
        <View accessible={false} style={{ width: 0, height: 24, pointerEvents: 'none' }} />
      ) : (
        <View
          testID="desktop-draft-instance-chip"
          role="button"
          accessibilityLabel={t('header.actions.sessionMenu.servicesWithInstance', { current: label() })}
          style={{
            height: 24, paddingHorizontal: 8, flexDirection: 'row', alignItems: 'center', gap: 6,
            ...desktopGlassSelectionStyle(desktopState.servicesMenuOpen(), 8),
          }}
          hoverStyle={desktopState.servicesMenuOpen() ? undefined : { backgroundColor: p().hover }}
          activeStyle={desktopGlassToolbarCapsuleActiveStyle()}
        >
          <Icon name={icon()} size={15} color={p().mutedForeground} />
          <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 12, fontWeight: '500', color: p().mutedForeground, maxWidth: 120, numberOfLines: 1, textOverflow: 'ellipsis' }}>{label()}</Text>
          <Icon name="arrow-down-s" size={12} color={p().mutedForeground} />
        </View>
      )}
    >
      <View testID="desktop-services-popover">
        <DesktopServicesPopover directory={() => desktopCurrentDirectory(app.projects())} onRefresh={props.onRefresh} />
      </View>
    </Popover>
  );
}

type ServicesMcpServer = {
  name: string;
  status: string;
  error?: string;
};

function DesktopServicesPopover(props: {
  directory: () => string;
  onRefresh?: () => void;
}) {
  const {
    owner,
    desktopOpenAddConnection,
    desktopOpenSettings,
    desktopShowToast,
    desktopState,
  } = useDesktopWindowActions();
  const p = () => desktopPalette();
  const activeTab = () => desktopState.servicesTab();
  const detailInk = () => isMac() ? desktopColorWithAlpha(p().foreground, 0.78) : p().mutedForeground;
  const alive = createActive(() => true, false);
  const hostLane = createDesktopHostLane(alive);

  const [st, setSt] = createStore({
    mcpBusyName: null as string | null,
  });


  const mcpQuery = createQuery<ServicesMcpServer[]>({
    lane: hostLane,
    key: () => {
      const conn = app.connection();
      return desktopState.servicesMenuOpen() && activeTab() === 'mcp' && conn
        ? ['desktop-services-mcp', conn.id, props.directory()]
        : null;
    },
    initialData: [],
    staleTime: 0,
    queryFn: async ({ request }) => {
      const rows = await readMcpServerRows(request, props.directory());
      return rows.sort((a, b) => a.name.localeCompare(b.name));
    },
  });

  const mcpServers = () => mcpQuery.data() ?? [];
  const mcpLoading = mcpQuery.isFetching;

  async function toggleMcpServer(server: ServicesMcpServer) {
    if (mcpRuntimeDisabled(server) || st.mcpBusyName()) return;
    setSt('mcpBusyName', server.name);
    const connected = server.status === 'connected';
    const dir = props.directory();
    const qs = dir ? `?directory=${encodeURIComponent(dir)}` : '';
    try {
      const lane = hostLane.capture();
      await lane.request(
        `/api/mcp/${encodeURIComponent(server.name)}/${connected ? 'disconnect' : 'connect'}${qs}`,
        'POST',
      );
      if (lane.current()) await mcpQuery.refetch(true);
    } catch {
      // User can inspect full MCP settings on failure.
    } finally {
      if (alive()) setSt('mcpBusyName', null);
    }
  }

  const dirBasename = computed(() => {
    const dir = props.directory();
    if (!dir) return '';
    const parts = dir.split(/[\\/]/).filter(Boolean);
    return parts[parts.length - 1] || dir;
  });

  const sectionHeaderStyle = () => ({
    flexDirection: 'row' as const,
    alignItems: 'center' as const,
    justifyContent: 'space-between' as const,
    gap: 8,
    paddingBottom: 6,
    borderBottomWidth: 0.5,
    borderBottomColor: desktopGlassDividerColor(),
  });

  const refreshBtnStyle = () => ({
    ...desktopIconButtonStyle('ghost', 'sm'),
  });

  const footerRowContainerStyle = () => ({
    flexDirection: 'row' as const,
    alignItems: 'center' as const,
    justifyContent: 'space-between' as const,
    gap: 8,
    paddingTop: 6,
    marginTop: 2,
    borderTopWidth: 0.5,
    borderTopColor: desktopGlassDividerColor(),
  });

  return (
    <View style={{ gap: 10 }}>
      {/* Top Segmented Tab Strip matching Electron SortableTabsStrip active-pill */}
      <View
        style={{
          flexDirection: 'row',
          backgroundColor: desktopGlassInsetFill(),
          borderRadius: 10,
          padding: 2,
          gap: 2,
        }}
      >
        {(
          [
            ['instance', t('layout.services.instance'), 'connection-local' as const],
            ['mcp', 'MCP', 'mcp' as const],
          ] as const
        ).map(([id, label, icon]) => (
          <Button
            testID={`desktop-services-tab-${id}`}
            style={{
              flex: 1,
              height: 30,
              borderRadius: 8,
              flexDirection: 'row',
              alignItems: 'center',
              justifyContent: 'center',
              gap: 6,
              ...desktopGlassSelectionStyle(activeTab() === id, 8),
              ...DESKTOP_BTN_TRANSITION,
            }}
            hoverStyle={activeTab() === id ? undefined : { backgroundColor: desktopGlassHoverFill() }}
            onPress={() => desktopState.servicesTab.set(id)}
          >
            <Icon name={icon} size={14} color={activeTab() === id ? p().foreground : detailInk()} />
            <Text
              style={{
                fontFamily: desktopInterfaceFont(), fontSize: 12.5,
                fontWeight: activeTab() === id ? '500' : '400',
                color: activeTab() === id ? p().foreground : detailInk(),
              }}
            >
              {label}
            </Text>
          </Button>
        ))}
      </View>

      {/* Instance Tab */}
      <If when={activeTab() === 'instance'}>
        <View style={{ gap: 6 }}>
          <Scroll style={{ maxHeight: 320 }}>
            <View style={{ gap: 4 }}>
              <Each of={desktopInstanceChoices()} key={c => c.id}>
                {conn => {
                  const selected = () => app.connection()?.id === conn().id;
                  const label = () => connectionLabel(conn(), t);
                  const connectionDetail = () => {
                    return conn().url;
                  };
                  const connIcon = () =>
                    desktopHostConnectionIcon({
                      isLocal:
                        conn().transport !== 'relay' &&
                        (conn().id === 'local' || isLoopbackHostUrl(conn().url)),
                      isRelay: conn().transport === 'relay',
                    });
                  return (
                    <View
                      testID={`desktop-services-row-${conn().id}`}
                      style={{
                        ...desktopGlassSelectionStyle(selected(), 10),
                        flexDirection: 'row',
                        alignItems: 'center',
                        gap: 4,
                        paddingRight: 4,
                      }}
                    >
                      <Button
                        testID={`desktop-services-switch-${conn().id}`}
                        style={{
                          flex: 1,
                          minWidth: 0,
                          paddingHorizontal: 10,
                          paddingVertical: 8,
                          borderRadius: 10,
                          flexDirection: 'row',
                          alignItems: 'center',
                          gap: 10,
                          backgroundColor: 'transparent',
                          borderWidth: 0,
                          ...DESKTOP_BTN_TRANSITION,
                        }}
                        hoverStyle={{ backgroundColor: selected() ? 'transparent' : desktopGlassHoverFill() }}
                        onPress={() => {
                          desktopState.servicesMenuOpen.set(false);
                          // Re-selecting Local must also check and recover the owned Gateway.
                          if (!selected() || conn().id === 'local') {
                            const target = conn();
                            const targetLabel = label();
                            void switchDesktopWindowConnection(target.id, owner).catch(() => {
                              desktopShowToast(
                                t('desktopHostSwitcher.toast.instanceUnreachable', { host: targetLabel }),
                                'error',
                              );
                            });
                          } else {
                            props.onRefresh?.();
                          }
                        }}
                      >
                        <Icon
                          name={connIcon()}
                          size={18}
                          color={selected() && app.online() ? p().foreground : detailInk()}
                        />
                        <View style={{ flex: 1, minWidth: 0, gap: 2 }}>
                          <Text
                            style={{
                              fontFamily: desktopInterfaceFont(), fontSize: 13,
                              fontWeight: '500',
                              color: p().foreground,
                              numberOfLines: 1,
                              textOverflow: 'ellipsis',
                            }}
                          >
                            {label()}
                          </Text>
                          <If when={!!connectionDetail()}>
                            <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 11, color: detailInk(), numberOfLines: 1, textOverflow: 'ellipsis' }}>
                              {connectionDetail()}
                            </Text>
                          </If>
                        </View>
                        <If when={selected()}>
                          <Icon name="check" size={14} color={p().primary} />
                        </If>
                      </Button>
                      <Button
                        testID={`desktop-services-open-window-${conn().id}`}
                        accessibilityLabel={t('desktopHostSwitcher.actions.openInNewWindow')}
                        style={{
                          width: 26,
                          height: 26,
                          borderRadius: 6,
                          alignItems: 'center',
                          justifyContent: 'center',
                          ...DESKTOP_BTN_TRANSITION,
                        }}
                        hoverStyle={{ backgroundColor: desktopGlassHoverFill() }}
                        onPress={() => {
                          desktopState.servicesMenuOpen.set(false);
                          openNewDesktopWindow({ connectionId: conn().id });
                        }}
                      >
                        <Icon name="external-link" size={13} color={detailInk()} />
                      </Button>
                    </View>
                  );
                }}
              </Each>
            </View>
          </Scroll>
          <View style={footerRowContainerStyle()}>
            <Button
              style={{
                ...desktopButtonStyle('ghost', 'sm'),
                paddingHorizontal: 8,
                gap: 6,
              }}
              hoverStyle={desktopButtonHoverStyle('ghost')}
              activeStyle={DESKTOP_BUTTON_ACTIVE_STYLE}
              onPress={() => desktopOpenAddConnection()}
            >
              <Icon name="add" size={14} color={detailInk()} />
              <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 12.5, fontWeight: '500', color: p().foreground }}>
                {t('desktopHostSwitcher.actions.addInstance')}
              </Text>
            </Button>
            <Button
              accessibilityLabel={t('sessions.sidebar.footer.actions.settings')}
              style={desktopIconButtonStyle('ghost', 'md')}
              hoverStyle={desktopIconButtonHoverStyle('ghost')}
              activeStyle={DESKTOP_BUTTON_ACTIVE_STYLE}
              onPress={() => {
                desktopState.servicesMenuOpen.set(false);
                desktopOpenSettings({ page: 'instances' });
              }}
            >
              <Icon name="settings-3" size={14} color={detailInk()} />
            </Button>
          </View>
        </View>
      </If>

      {/* MCP Tab */}
      <If when={activeTab() === 'mcp'}>
        <View style={{ gap: 8 }}>
          <View style={sectionHeaderStyle()}>
            <View style={{ flex: 1, minWidth: 0, flexDirection: 'row', alignItems: 'baseline', gap: 6 }}>
              <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 13, fontWeight: '600', color: p().foreground }}>{t('mcpDropdown.title')}</Text>
              <If when={!!dirBasename()}>
                <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 11, color: p().mutedForeground, numberOfLines: 1, textOverflow: 'ellipsis' }}>
                  {dirBasename()}
                </Text>
              </If>
            </View>
            <Button
              accessibilityLabel={t('mcpDropdown.actions.refreshAria')}
              style={refreshBtnStyle()}
              hoverStyle={{ backgroundColor: desktopGlassHoverFill() }}
              onPress={() => void mcpQuery.refetch(true)}
            >
              <If when={mcpLoading()} else={() => <Icon name="refresh" size={14} color={p().mutedForeground} />}>
                <DesktopSpinner size={13} color={p().mutedForeground} />
              </If>
            </Button>
          </View>

          <If when={mcpLoading() && mcpServers().length === 0}>
            <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'center', gap: 6, paddingVertical: 14 }}>
              <DesktopSpinner size={14} color={p().mutedForeground} />
              <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 12, color: p().mutedForeground }}>{t('common.loading')}</Text>
            </View>
          </If>

          <If when={mcpServers().length > 0}>
            <Scroll style={{ maxHeight: 300 }}>
              <View style={{ gap: 4 }}>
                <Each of={mcpServers()} key={s => s.name}>
                  {srv => {
                    const isConnected = () => srv().status === 'connected';
                    const isBusy = () => st.mcpBusyName() === srv().name;
                    const statusLabel = () => {
                      const key = mcpStatusKey(srv().status);
                      return srv().error || (key ? t(key) : srv().status || t('mcpDropdown.status.unknown'));
                    };
                    return (
                      <View
                        style={{
                          paddingHorizontal: 10,
                          paddingVertical: 8,
                          borderRadius: 10,
                          flexDirection: 'row',
                          alignItems: 'center',
                          gap: 8,
                          backgroundColor: desktopGlassInsetFill(),
                          borderWidth: 0,
                        }}
                      >
                        <View
                          style={{
                            width: 7,
                            height: 7,
                            borderRadius: 4,
                            backgroundColor: isConnected()
                              ? p().success
                              : srv().status === 'failed'
                                ? p().error
                                : p().mutedForeground,
                          }}
                        />
                        <View style={{ flex: 1, minWidth: 0 }}>
                          <Text
                            style={{
                              fontFamily: desktopInterfaceFont(), fontSize: 12.5,
                              fontWeight: '500',
                              color: p().foreground,
                              numberOfLines: 1,
                              textOverflow: 'ellipsis',
                            }}
                          >
                            {srv().name}
                          </Text>
                          <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 11, color: p().mutedForeground, numberOfLines: 1, textOverflow: 'ellipsis' }}>
                            {statusLabel()}
                          </Text>
                        </View>
                        <Button
                          style={desktopIconButtonStyle('ghost', 'sm')}
                          hoverStyle={desktopIconButtonHoverStyle('ghost')}
                          activeStyle={DESKTOP_BUTTON_ACTIVE_STYLE}
                          accessibilityLabel={t('chat.workStatus.mcp.toggle', { name: srv().name })}
                          disabled={mcpRuntimeDisabled(srv()) || !!st.mcpBusyName() || !!mcpQuery.error()}
                          onPress={() => { if (!isBusy()) void toggleMcpServer(srv()); }}
                        >
                          <If
                            when={isBusy()}
                            else={<Icon name={isConnected() ? 'close' : 'check'} size={16} color={p().mutedForeground} />}
                          >
                            <DesktopSpinner size={11} color={p().foreground} />
                          </If>
                        </Button>
                      </View>
                    );
                  }}
                </Each>
              </View>
            </Scroll>
          </If>

          <If when={!mcpLoading() && mcpServers().length === 0}>
            <View style={{ paddingVertical: 14, alignItems: 'center' }}>
              <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 12.5, color: p().mutedForeground }}>
                {mcpQuery.error() ? t('settings.mcp.page.toast.refreshStatusFailed') : t('mcpDropdown.empty.configureInConfig')}
              </Text>
            </View>
          </If>

          <View style={footerRowContainerStyle()}>
            <Button
              style={{
                ...desktopButtonStyle('ghost', 'sm'),
                paddingHorizontal: 8,
                gap: 6,
              }}
              hoverStyle={desktopButtonHoverStyle('ghost')}
              activeStyle={DESKTOP_BUTTON_ACTIVE_STYLE}
              onPress={() => {
                desktopState.servicesMenuOpen.set(false);
                desktopOpenSettings({ page: 'mcp' });
              }}
            >
              <Icon name="settings-3" size={14} color={p().mutedForeground} />
              <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 12.5, fontWeight: '500', color: p().foreground }}>
                {t('sessions.sidebar.footer.actions.settings')}
              </Text>
              <Icon name="arrow-right-s" size={14} color={p().mutedForeground} />
            </Button>
          </View>
        </View>
      </If>
    </View>
  );
}
