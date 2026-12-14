import { emitDesktopShortcutCommand } from './desktop-shortcuts';
import { nativeAppearance } from './appearance';
import { desktopWindowAcceptsKeys } from './desktop-window-keyboard';
import { cleanup, Clipboard, computed, effect, Image, keymap, platform, Scroll, Storage, Text, untracked, View, windowSize, type ViewRef } from 'nsh';
import { Button, Popover } from 'nsh/base';
import { isAvailable as isDesktopAvailable, titleBar, windowState } from 'nsh/desktop';
import { windowsCaption } from './windows-caption';
import {
  DEFAULT_OPEN_IN_APP_ID,
  OPEN_IN_ALWAYS_AVAILABLE_APP_IDS,
  OPEN_IN_APPS,
  type OpenInApp,
} from './shared/lib/openInApps';
import { formatContextTokens } from './shared/mobile/chat/mobileContextUsage';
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
import { connectionLabel, record, text, type Connection } from './model';
import { native } from './runtime';
import { app } from './state';
import {
  desktopInstanceChoices,
  openNewDesktopWindow,
  switchDesktopWindowConnection,
} from './desktop-window-manager';
import {
  desktopState,
  desktopWorkStatusFits,
  useDesktopWindowState,
  type DesktopContextUsage,
  useDesktopWindowActions,
} from './desktop-state';
import { bindDesktopEscapeBlocker } from './desktop-abort-escape';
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
  DESKTOP_GLASS_POPOVER_TRANSITION,
  desktopGlassPopoverStyle,
  desktopGlassSelectionStyle,
  desktopGlassToolbarCapsuleActiveStyle,
  desktopGlassToolbarCapsuleStyle,
  desktopIconButtonHoverStyle,
  desktopIconButtonStyle,
  desktopPalette,
  desktopStageOpaqueColor,
} from './desktop-theme';
import { NativeShimmerText } from './text-motion';
import { createSessionTitleGeneratingSignal } from './session-title-generation';
import { clamp } from 'radashi';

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

const FINDER_DEFAULT_ICON_DATA_URL =
  'data:image/png;base64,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';

const TERMINAL_DEFAULT_ICON_DATA_URL =
  'data:image/png;base64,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';

type DesktopOpenInAppOption = OpenInApp & {
  iconDataUrl?: string;
  fallbackIconDataUrl?: string;
};

type InstalledAppWire = {
  name?: string;
  appName?: string;
  label?: string;
  iconDataUrl?: string;
};

const OPEN_IN_APP_STORAGE_KEY = 'openInAppId';

const glassPopoverTransition = (_origin: 'top left' | 'top right') => DESKTOP_GLASS_POPOVER_TRANSITION;

const glassMenuRowStyle = () => ({
  height: 30,
  paddingHorizontal: 8,
  borderRadius: 8,
  flexDirection: 'row' as const,
  alignItems: 'center' as const,
  gap: 8,
  ...DESKTOP_BTN_TRANSITION,
});

function GlassDivider(props: { marginVertical?: number; marginBottom?: number }) {
  return (
    <View
      style={{
        height: 0.5,
        backgroundColor: desktopGlassDividerColor(),
        ...(props.marginBottom !== undefined
          ? { marginBottom: props.marginBottom }
          : { marginVertical: props.marginVertical ?? 4 }),
        marginHorizontal: 6,
      }}
    />
  );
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

function platformOpenInApp(item: OpenInApp): OpenInApp {
  return isWindows() && item.id === 'finder'
    ? { ...item, label: 'Explorer', appName: 'File Explorer' }
    : item;
}

function fallbackAppIconFor(appEntry: OpenInApp): string | undefined {
  if (appEntry.id === 'finder' && !isWindows()) return FINDER_DEFAULT_ICON_DATA_URL;
  if (appEntry.id === 'terminal' && appEntry.label === 'Terminal') return TERMINAL_DEFAULT_ICON_DATA_URL;
  return undefined;
}

function defaultOpenInApps(): DesktopOpenInAppOption[] {
  return OPEN_IN_APPS.filter(item => OPEN_IN_ALWAYS_AVAILABLE_APP_IDS.has(item.id)).map(item => {
    const plat = platformOpenInApp(item);
    return { ...plat, fallbackIconDataUrl: fallbackAppIconFor(plat) };
  });
}

function mergeInstalledApps(installed: readonly InstalledAppWire[]): DesktopOpenInAppOption[] {
  const byName = new Map<string, InstalledAppWire>();
  for (const item of installed) if (item.name) byName.set(item.name, item);
  const merged = OPEN_IN_APPS.filter(
    item => byName.has(item.appName) || OPEN_IN_ALWAYS_AVAILABLE_APP_IDS.has(item.id),
  ).map(item => {
    const plat = platformOpenInApp(item);
    const hit = byName.get(item.appName) ?? byName.get(plat.appName);
    const resolved: OpenInApp =
      item.id === 'terminal' && hit?.appName && hit.label
        ? { ...plat, appName: hit.appName, label: hit.label }
        : plat;
    return { ...resolved, iconDataUrl: hit?.iconDataUrl || undefined, fallbackIconDataUrl: fallbackAppIconFor(resolved) };
  });
  return merged.length > 0 ? merged : defaultOpenInApps();
}

const [openInState, setOpenInState] = createStore({
  apps: defaultOpenInApps() as DesktopOpenInAppOption[],
  selectedId: DEFAULT_OPEN_IN_APP_ID as string,
  cacheStale: false,
  scanning: false,
});
let openInInitialized = false;
let openInScanFlight: Promise<void> | undefined;

async function refreshInstalledOpenInApps(force = false): Promise<void> {
  if (openInScanFlight && !force) return openInScanFlight;
  setOpenInState('scanning', true);
  const work = (async () => {
    try {
      const res = (await native('desktop.getInstalledApps', {
        apps: OPEN_IN_APPS.map(item => item.appName),
        force,
      })) as { apps?: InstalledAppWire[]; isCacheStale?: boolean } | null;
      if (res && Array.isArray(res.apps) && res.apps.length > 0) {
        setOpenInState({ apps: mergeInstalledApps(res.apps), cacheStale: Boolean(res.isCacheStale) });
      }
    } catch {
      // Keep always-available defaults (Finder/Explorer + Terminal) when native scan is unavailable.
    } finally {
      setOpenInState('scanning', false);
    }
  })();
  openInScanFlight = work;
  try {
    await work;
  } finally {
    if (openInScanFlight === work) openInScanFlight = undefined;
  }
}

function ensureOpenInAppsInitialized() {
  if (openInInitialized) return;
  openInInitialized = true;
  void Storage.getItem(OPEN_IN_APP_STORAGE_KEY)
    .then(stored => {
      if (stored && OPEN_IN_APPS.some(item => item.id === stored)) setOpenInState('selectedId', stored);
    })
    .catch(() => {});
  void refreshInstalledOpenInApps(false);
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

function DesktopOpenInAppIcon(props: { app: DesktopOpenInAppOption }) {
  const p = () => desktopPalette();
  const [st, setSt] = createStore({ failed: false });
  effect(() => {
    props.app.iconDataUrl;
    props.app.fallbackIconDataUrl;
    untracked(() => setSt('failed', false));
  });
  const src = () => props.app.iconDataUrl || props.app.fallbackIconDataUrl;
  const initial = () => props.app.label.trim().slice(0, 1).toUpperCase() || '?';

  return (
    <If
      when={!!src() && !st.failed()}
      else={() => (
        <View
          style={{
            width: 16,
            height: 16,
            borderRadius: 4,
            backgroundColor: p().muted,
            alignItems: 'center',
            justifyContent: 'center',
          }}
        >
          <Text style={{ fontSize: 9, fontWeight: '600', color: p().mutedForeground }}>{initial()}</Text>
        </View>
      )}
    >
      <Image src={src()!} fadeDuration={0} onError={() => setSt('failed', true)} style={{ width: 16, height: 16, borderRadius: 3 }} />
    </If>
  );
}

function DesktopOpenInAppButton(props: { directory: () => string }) {
  const p = () => desktopPalette();
  const [st, setSt] = createStore({ menuOpen: false, activeIndex: 0 });
  const menuRowRefs = new Map<number, ViewRef>();
  ensureOpenInAppsInitialized();

  const apps = openInState.apps;
  const selectedApp = computed<DesktopOpenInAppOption | null>(() => {
    const listItems = apps();
    const id = openInState.selectedId();
    return listItems.find(item => item.id === id) ?? listItems.find(item => item.id === DEFAULT_OPEN_IN_APP_ID) ?? listItems[0] ?? null;
  });

  const openIn = (item: DesktopOpenInAppOption) => {
    const dir = props.directory();
    if (!dir) return;
    const launch = () => native('desktop.openInApp', { path: dir, app: item.appName, appId: item.id }).catch(() => {});
    if (item.id === 'finder') {
      void native('desktop.revealInFolder', { path: dir }).catch(() => void launch());
      return;
    }
    void launch();
  };

  const selectAndOpen = (item: DesktopOpenInAppOption) => {
    setSt('menuOpen', false);
    setOpenInState('selectedId', item.id);
    void Storage.setItem(OPEN_IN_APP_STORAGE_KEY, item.id).catch(() => {});
    openIn(item);
  };

  const copyPath = () => {
    setSt('menuOpen', false);
    const dir = props.directory();
    if (dir) void Clipboard.writeText(dir).catch(() => {});
  };

  const menuItemCount = computed(() => 1 + apps().length + (openInState.cacheStale() ? 1 : 0));

  effect(() => {
    if (!st.menuOpen()) return;
    if (!desktopWindowAcceptsKeys()) return;
    const step = (delta: number) => {
      const len = menuItemCount();
      if (len > 0) setSt('activeIndex', prev => (prev + delta + len) % len);
    };
    const confirm = () => {
      const idx = st.activeIndex();
      if (idx === 0) {
        copyPath();
        return;
      }
      const listItems = apps();
      if (idx >= 1 && idx <= listItems.length) {
        selectAndOpen(listItems[idx - 1]!);
        return;
      }
      if (openInState.cacheStale() && idx === listItems.length + 1) {
        setSt('menuOpen', false);
        void refreshInstalledOpenInApps(true);
      }
    };
    cleanup(keymap.bind({ up: () => step(-1), down: () => step(1) }, { when: 'always', repeat: true, overFocused: true }));
    cleanup(keymap.bind({ enter: confirm, escape: () => setSt('menuOpen', false) }, { when: 'always', overFocused: true }));
  });

  const openInWin = useDesktopWindowState();
  bindDesktopEscapeBlocker(() => openInWin.windowId, () => st.menuOpen());

  effect(() => {
    if (!st.menuOpen()) return;
    const idx = st.activeIndex();
    untracked(() => {
      menuRowRefs.get(idx)?.reveal({ vertical: 'nearest', animated: false });
    });
  });

  return (
    <View
      testID="desktop-header-open-in-app"
      style={{
        width: 44,
        height: 28,
        paddingHorizontal: 3,
        ...desktopGlassSelectionStyle(st.menuOpen(), 14),
        borderWidth: 0,
        flexDirection: 'row',
        alignItems: 'center',
        justifyContent: 'center',
        ...DESKTOP_BTN_TRANSITION,
      }}
      hoverStyle={st.menuOpen() ? undefined : { backgroundColor: desktopGlassHoverFill() }}
    >
      <Button
        testID="desktop-header-open-in-app-launch"
        accessibilityLabel={
          selectedApp() ? t('openInApp.actions.openInAria', { app: selectedApp()!.label }) : t('openInApp.actions.copyPath')
        }
        style={{ width: 28, height: 26, alignItems: 'center', justifyContent: 'center', opacity: openInState.scanning() ? 0.65 : 1 }}
        onPress={() => {
          const item = selectedApp();
          if (item) openIn(item);
          else copyPath();
        }}
      >
        <If when={!!selectedApp()} else={() => <Icon name="file-copy" size={16} color={p().foreground} />}>
          <DesktopOpenInAppIcon app={selectedApp()!} />
        </If>
      </Button>

      <Popover
        open={st.menuOpen()}
        placement="bottom"
        align="end"
        offset={4}
        margin={8}
        closeOnEscape
        closeOnPressOutside
        onOpenChange={e => {
          if (e.open) {
            const listItems = apps();
            const selIdx = listItems.findIndex(item => item.id === selectedApp()?.id);
            setSt({ menuOpen: true, activeIndex: selIdx >= 0 ? selIdx + 1 : 0 });
          } else {
            setSt('menuOpen', false);
          }
        }}
        popupStyle={{ ...desktopGlassPopoverStyle(14), width: 224, maxHeight: 360, padding: 6, ...glassPopoverTransition('top right') }}
        popupStartingClass={DESKTOP_GLASS_POPOVER_FADE_CLASS}
        popupEndingClass={DESKTOP_GLASS_POPOVER_FADE_CLASS}
        trigger={
          <View
            testID="desktop-header-open-in-app-chevron"
            role="button"
            accessibilityLabel={t('openInApp.actions.chooseAppAria')}
            style={{ width: 12, height: 26, alignItems: 'center', justifyContent: 'center' }}
          >
            <Icon name="arrow-down-s" size={10} color={p().mutedForeground} />
          </View>
        }
      >
        <Scroll style={{ maxHeight: 344 }}>
          <View testID="desktop-header-open-in-app-menu" style={{ gap: 1 }}>
            <Button
              ref={node => {
                if (node) menuRowRefs.set(0, node);
                else menuRowRefs.delete(0);
              }}
              testID="desktop-open-in-app-copy-path"
              style={{
                ...glassMenuRowStyle(),
                ...desktopGlassSelectionStyle(st.activeIndex() === 0, 8),
              }}
              hoverStyle={st.activeIndex() === 0 ? undefined : { backgroundColor: desktopGlassHoverFill() }}
              onMouseEnter={() => setSt('activeIndex', 0)}
              onPress={copyPath}
            >
              <Icon name="file-copy" size={15} color={p().mutedForeground} />
              <Text style={{ flex: 1, fontSize: 13, color: p().foreground }}>{t('openInApp.actions.copyPath')}</Text>
            </Button>

            <GlassDivider />

            <Each of={apps()} key={item => item.id}>
              {(item, idx) => {
                const rowIndex = () => idx() + 1;
                const focused = () => st.activeIndex() === rowIndex();
                return (
                  <Button
                    ref={node => {
                      const i = rowIndex();
                      if (node) menuRowRefs.set(i, node);
                      else menuRowRefs.delete(i);
                    }}
                    testID={`desktop-open-in-app-${item().id}`}
                    style={{
                      ...glassMenuRowStyle(),
                      ...desktopGlassSelectionStyle(focused(), 8),
                    }}
                    hoverStyle={focused() ? undefined : { backgroundColor: desktopGlassHoverFill() }}
                    onMouseEnter={() => setSt('activeIndex', rowIndex())}
                    onPress={() => selectAndOpen(item())}
                  >
                    <DesktopOpenInAppIcon app={item()} />
                    <Text style={{ flex: 1, fontSize: 13, color: p().foreground, numberOfLines: 1, textOverflow: 'ellipsis' }}>
                      {item().label}
                    </Text>
                    <If when={selectedApp()?.id === item().id}>
                      <Icon name="check" size={14} color={p().primary} />
                    </If>
                  </Button>
                );
              }}
            </Each>

            <If when={openInState.cacheStale()}>
              <GlassDivider />
              <Button
                ref={node => {
                  const i = apps().length + 1;
                  if (node) menuRowRefs.set(i, node);
                  else menuRowRefs.delete(i);
                }}
                style={{
                  ...glassMenuRowStyle(),
                  ...desktopGlassSelectionStyle(st.activeIndex() === apps().length + 1, 8),
                }}
                hoverStyle={
                  st.activeIndex() === apps().length + 1 ? undefined : { backgroundColor: desktopGlassHoverFill() }
                }
                onMouseEnter={() => setSt('activeIndex', apps().length + 1)}
                onPress={() => {
                  setSt('menuOpen', false);
                  void refreshInstalledOpenInApps(true);
                }}
              >
                <Icon name="refresh" size={15} color={p().mutedForeground} />
                <Text style={{ flex: 1, fontSize: 13, color: p().foreground }}>{t('openInApp.actions.refreshApps')}</Text>
              </Button>
            </If>
          </View>
        </Scroll>
      </Popover>
    </View>
  );
}

export function DesktopHeader(props: {
  sessionTitle?: string;
  contextUsage?: DesktopContextUsage | null;
  onRefresh?: () => void;
}) {
  const {
    desktopCurrentDirectory,
    desktopState,
    owner,
    desktopToggleContextUsageTab,
    desktopToggleWorkStatus,
  } = useDesktopWindowActions();
  const p = () => desktopPalette();
  const [header, setHeader] = createStore({
    contextHover: false,
  });

  const leftSpacerWidth = () => (desktopState.sidebarOpen() ? 0 : desktopLeftControlsClearance());
  const activeChat = () => desktopState.activeChat();
  const activeConnection = () => app.connection();
  const activeDir = () => desktopCurrentDirectory(app.projects());

  const activeSession = computed(() => {
    const chat = activeChat();
    return chat?.kind === 'session' ? (app.sessions().find(item => item.id === chat.id) ?? null) : null;
  });

  const headerTitleGenerating = createSessionTitleGeneratingSignal(() => activeSession()?.metadata);

  const headerTitle = computed(() => {
    if (desktopState.newSessionDraftOpen() && !activeChat()) return '';
    if (props.sessionTitle && props.sessionTitle.trim()) return props.sessionTitle;
    const chat = activeChat();
    if (chat?.title) return chat.title;
    return app.projects().find(item => item.path === activeDir())?.name ?? 'GCode';
  });

  const headerSessionIdentityKey = computed(() => {
    const chat = activeChat();
    if (desktopState.newSessionDraftOpen() && !chat) return 'draft';
    if (!chat) return 'none';
    return `${chat.kind}:${chat.id}:${chat.directory}`;
  });
  const headerTitleMotion = createDesktopSessionTitleMotion(headerSessionIdentityKey);

  const isLocalHost = computed(() => {
    const conn = activeConnection();
    if (!conn) return true;
    return conn.transport !== 'relay' && (conn.id === 'local' || isLoopbackHostUrl(conn.url));
  });

  const appearance = nativeAppearance.desktop?.();
  const terminalSelected = () => appearance?.preferences().terminalPlacement === 'bottom'
    ? desktopState.bottomTerminalOpen()
    : desktopState.contextPanelOpen() && desktopState.contextTabs().some(
        tab => tab.kind === 'terminal' && tab.id === desktopState.activeContextTabId(),
      );

  const isContextTabActive = computed(() => {
    const chat = activeChat();
    return chat?.kind === 'session' && desktopState.contextPanelOpen() && desktopState.activeContextTabId() === `context:${chat.id}`;
  });

  const toggleContextUsageTab = () => {
    const chat = activeChat();
    if (chat?.kind === 'session') desktopToggleContextUsageTab(chat.id, chat.directory, t('contextPanel.mode.context'));
  };

  const workStatusFits = computed(() => desktopWorkStatusFits(windowSize().width));
  const workStatusSelected = computed(
    () => (desktopState.workStatusPanelEnabled() && workStatusFits()) || desktopState.workStatusOverlayOpen(),
  );

  const toolbarInk = () => isMac() && !p().dark ? p().foreground : p().mutedForeground;
  const iconBtnStyle = (pressed = false) => ({
    width: 28,
    height: 28,
    ...desktopGlassSelectionStyle(pressed, 14),
    alignItems: 'center' as const,
    justifyContent: 'center' as const,
    ...DESKTOP_BTN_TRANSITION,
  });

  const showContextUsage = computed(
    () => activeChat()?.kind === 'session' && props.contextUsage != null,
  );

  // Subtle ContextUsageDisplay ring: 18x18 viewBox, strokeWidth 2, visible track & muted arc matching Electron
  const contextRingSrc = computed(() => {
    const usage = props.contextUsage;
    const progressPct = !usage || usage.pending ? 0 : clamp(usage.percentage, 0, 100);
    const size = 18, strokeWidth = 2, r = (size - strokeWidth) / 2, c = 2 * Math.PI * r;
    const offset = c * (1 - progressPct / 100);
    const track = p().dark ? 'rgba(255, 255, 255, 0.20)' : 'rgba(0, 0, 0, 0.16)';
    const stroke = p().dark ? '#A0A0A0' : toolbarInk();
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 ${size} ${size}"><circle cx="${size / 2}" cy="${size / 2}" r="${r}" fill="none" stroke="${track}" stroke-width="${strokeWidth}"/><circle cx="${size / 2}" cy="${size / 2}" r="${r}" fill="none" stroke="${stroke}" stroke-width="${strokeWidth}" stroke-linecap="round" stroke-dasharray="${c.toFixed(2)}" stroke-dashoffset="${offset.toFixed(2)}" transform="rotate(-90 ${size / 2} ${size / 2})"/></svg>`;
    return `data:image/svg+xml,${encodeURIComponent(svg)}`;
  });

  const contextPercentText = computed(() => {
    const usage = props.contextUsage;
    if (!usage) return '';
    return usage.pending ? t('contextUsage.pending') : `${Math.min(usage.percentage, 999).toFixed(1)}%`;
  });

  const contextUsedLimitText = computed(() => {
    const usage = props.contextUsage;
    if (!usage) return '';
    const used = usage.pending ? '—' : formatContextTokens(usage.totalTokens);
    return `${used} / ${formatContextTokens(usage.contextLimit)}`;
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
        zIndex: 20,
        height: DESKTOP_GEOMETRY.headerHeight,
        flexShrink: 0,
        flexDirection: 'row',
        alignItems: 'center',
        backgroundColor: 'transparent',
        paddingLeft: 10,
        paddingRight: isWindows() && !desktopState.contextPanelOpen() ? titleBarRightInset() + 42 : 12,
      }}
    >
      {/* Soft top edge fade so scrolled messages glide beneath the floating Liquid Glass pills */}
      <View
        accessible={false}
        accessibilityElementsHidden
        style={{
          position: 'absolute',
          top: 0,
          left: 0,
          right: 0,
          height: p().dark ? 62 : 56,
          pointerEvents: 'none',
          backgroundImage: p().dark
            ? `linear-gradient(to bottom, ${desktopColorWithAlpha(p().background, 0.98)} 0%, ${desktopColorWithAlpha(p().background, 0.94)} 14%, ${desktopColorWithAlpha(p().background, 0.56)} 58%, ${desktopColorWithAlpha(p().background, 0)} 100%)`
            : `linear-gradient(to bottom, ${desktopColorWithAlpha(desktopStageOpaqueColor(), 0.92)} 0%, ${desktopColorWithAlpha(desktopStageOpaqueColor(), 0.68)} 34%, ${desktopColorWithAlpha(desktopStageOpaqueColor(), 0.24)} 74%, ${desktopColorWithAlpha(desktopStageOpaqueColor(), 0)} 100%)`,
        }}
      />
      <View desktop={{ windowDrag: false }} style={{ width: leftSpacerWidth(), flexShrink: 0 }} />

      <View
        desktop={{ windowDrag: true }}
        style={{ flex: 1, minWidth: 0, overflow: 'visible', flexDirection: 'row', alignItems: 'center', gap: 6 }}
      >
        <If when={headerTitle() !== ''}>
          <View testID="desktop-session-title" style={{ ...headerTitleMotion.style, flexShrink: 1, minWidth: 0 }}>
            <NativeShimmerText
              active={headerTitleGenerating()}
              text={headerTitle()}
              shimmerBaseColor={p().mutedForeground}
              highlightColor={p().foreground}
              style={{
                fontSize: 13.5,
                fontWeight: '500',
                color: p().foreground,
                flexShrink: 1,
                minWidth: 0,
                numberOfLines: 1,
                textOverflow: 'ellipsis',
              }}
            />
          </View>
        </If>
      </View>

      <View
        desktop={{ windowDrag: false }}
        style={{ flexDirection: 'row', alignItems: 'center', gap: 6, flexShrink: 0, paddingLeft: 8 }}
      >
        <View
          style={{
            ...desktopGlassToolbarCapsuleStyle(999),
            height: 34,
            paddingHorizontal: 5,
            flexDirection: 'row',
            alignItems: 'center',
            gap: 2,
          }}
        >
        {/* 2. Subtle Context Usage Ring (reveals % + used / limit on hover or when open) */}
        <If when={showContextUsage()}>
          <Button
            testID="desktop-header-context-usage"
            accessibilityLabel={t('contextUsage.aria.label')}
            onMouseEnter={() => setHeader('contextHover', true)}
            onMouseLeave={() => setHeader('contextHover', false)}
            style={{
              height: 28,
              paddingHorizontal: 7,
              ...desktopGlassSelectionStyle(isContextTabActive(), 14),
              flexDirection: 'row',
              alignItems: 'center',
              gap: 5,
              ...DESKTOP_BTN_TRANSITION,
            }}
            hoverStyle={isContextTabActive() ? undefined : { backgroundColor: desktopGlassHoverFill() }}
            activeStyle={desktopGlassToolbarCapsuleActiveStyle()}
            onPress={toggleContextUsageTab}
          >
            <Image src={contextRingSrc()} fadeDuration={0} style={{ width: 16, height: 16 }} />
            <If when={header.contextHover() || isContextTabActive()}>
              <View style={{ flexDirection: 'row', alignItems: 'center', gap: 6 }}>
                <Text style={{ fontSize: 11.5, fontWeight: '500', color: p().foreground }}>
                  {contextPercentText()}
                </Text>
                <Text style={{ fontSize: 11.5, color: p().mutedForeground }}>
                  {contextUsedLimitText()}
                </Text>
              </View>
            </If>
          </Button>
        </If>

        {/* 3. WorkStatusToggle (settings-2) */}
        <If when={activeChat()?.kind === 'session'}>
          <Button
            testID="desktop-header-work-status-toggle"
            accessibilityLabel={t('header.workStatusPanel.toggleAria')}
            style={{ ...iconBtnStyle(workStatusSelected()), ...desktopSpringTransition(), opacity: workStatusSelected() ? 1 : 0.65 }}
            hoverStyle={workStatusSelected() ? undefined : desktopIconSpringHoverStyle(desktopGlassHoverFill())}
            activeStyle={desktopGlassToolbarCapsuleActiveStyle()}
            onPress={() => desktopToggleWorkStatus(workStatusFits())}
          >
            <Icon name="settings-2" size={16} color={workStatusSelected() ? p().foreground : toolbarInk()} />
          </Button>
        </If>

        {/* 4. OpenInAppButton (48x28 bordered split pill with real app icons) */}
        <If when={isLocalHost() && !!activeDir()}>
          <DesktopOpenInAppButton directory={activeDir} />
        </If>

        <If when={!!activeChat()}>
          <DesktopInstancePicker shortcutOnly onRefresh={props.onRefresh} />
        </If>
        <Button
          testID="desktop-header-terminal-button"
          accessibilityLabel={t('header.actions.toggleTerminalPanel')}
          style={iconBtnStyle(terminalSelected())}
          hoverStyle={desktopIconSpringHoverStyle(desktopGlassHoverFill())}
          activeStyle={desktopGlassToolbarCapsuleActiveStyle()}
          onPress={() => emitDesktopShortcutCommand('toggle-terminal', owner.windowId)}
        >
          <Icon name="terminal-box" size={16} color={terminalSelected() ? p().foreground : toolbarInk()} />
        </Button>
        {!isWindows() && <DesktopRightPanelButton />}
        </View>

      </View>
    </View>
  );
}

export function DesktopRightPanelButton() {
  const { desktopState, desktopToggleContextPanel } = useDesktopWindowActions();
  const p = () => desktopPalette();
  return (
    <Button
      testID="desktop-header-right-panel-button"
      accessibilityLabel={t('contextPanel.actions.togglePanel')}
      desktop={{ windowDrag: false }}
      style={{
        ...(isWindows() ? {
          position: 'absolute' as const,
          top: (DESKTOP_GEOMETRY.headerHeight - 28) / 2,
          right: titleBarRightInset() + 8,
          zIndex: 30,
        } : {}),
        width: 28,
        height: 28,
        alignItems: 'center',
        justifyContent: 'center',
        ...desktopGlassSelectionStyle(desktopState.contextPanelOpen(), 14),
      }}
      hoverStyle={desktopIconSpringHoverStyle(desktopGlassHoverFill())}
      activeStyle={desktopGlassToolbarCapsuleActiveStyle()}
      onPress={desktopToggleContextPanel}
    >
      <Icon name="layout-right" size={16} color={desktopState.contextPanelOpen() ? p().foreground : p().mutedForeground} />
    </Button>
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
          <Text style={{ fontSize: 12, fontWeight: '500', color: p().mutedForeground, maxWidth: 120, numberOfLines: 1, textOverflow: 'ellipsis' }}>{label()}</Text>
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
      const dir = props.directory();
      const qs = dir ? `?directory=${encodeURIComponent(dir)}` : '';
      const [statusRaw, configRaw] = await Promise.all([
        request(`/api/mcp/status${qs}`).catch(() => null),
        request(`/api/config/mcp${qs}`).catch(() => null),
      ]);
      const statusMap = record(statusRaw);
      const configMap = record(record(configRaw).mcp ?? configRaw);
      const names = new Set<string>([...Object.keys(statusMap), ...Object.keys(configMap)]);
      return Array.from(names)
        .sort((a, b) => a.localeCompare(b))
        .map(name => {
          const entry = record(statusMap[name]);
          const err = text(entry.error);
          return { name, status: text(entry.status) || 'disconnected', error: err || undefined };
        });
    },
  });

  const mcpServers = () => mcpQuery.data() ?? [];
  const mcpLoading = mcpQuery.isFetching;

  async function toggleMcpServer(server: ServicesMcpServer) {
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
                fontSize: 12.5,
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
                              fontSize: 13,
                              fontWeight: '500',
                              color: p().foreground,
                              numberOfLines: 1,
                              textOverflow: 'ellipsis',
                            }}
                          >
                            {label()}
                          </Text>
                          <If when={!!connectionDetail()}>
                            <Text style={{ fontSize: 11, color: detailInk(), numberOfLines: 1, textOverflow: 'ellipsis' }}>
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
              <Text style={{ fontSize: 12.5, fontWeight: '500', color: p().foreground }}>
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
              <Text style={{ fontSize: 13, fontWeight: '600', color: p().foreground }}>{t('mcpDropdown.title')}</Text>
              <If when={!!dirBasename()}>
                <Text style={{ fontSize: 11, color: p().mutedForeground, numberOfLines: 1, textOverflow: 'ellipsis' }}>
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
              <Text style={{ fontSize: 12, color: p().mutedForeground }}>{t('common.loading')}</Text>
            </View>
          </If>

          <If when={mcpServers().length > 0}>
            <Scroll style={{ maxHeight: 300 }}>
              <View style={{ gap: 4 }}>
                <Each of={mcpServers()} key={s => s.name}>
                  {srv => {
                    const isConnected = () => srv().status === 'connected';
                    const isBusy = () => st.mcpBusyName() === srv().name;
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
                              fontSize: 12.5,
                              fontWeight: '500',
                              color: p().foreground,
                              numberOfLines: 1,
                              textOverflow: 'ellipsis',
                            }}
                          >
                            {srv().name}
                          </Text>
                          <Text style={{ fontSize: 11, color: p().mutedForeground, numberOfLines: 1, textOverflow: 'ellipsis' }}>
                            {srv().error || srv().status}
                          </Text>
                        </View>
                        <Button
                          style={desktopIconButtonStyle('ghost', 'sm')}
                          hoverStyle={desktopIconButtonHoverStyle('ghost')}
                          activeStyle={DESKTOP_BUTTON_ACTIVE_STYLE}
                          onPress={() => { if (!isBusy()) void toggleMcpServer(srv()); }}
                        >
                          <If
                            when={isBusy()}
                            else={<Text style={{ fontSize: 12, color: p().mutedForeground }}>{isConnected() ? '×' : '✓'}</Text>}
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
              <Text style={{ fontSize: 12.5, color: p().mutedForeground }}>
                {t('mcpDropdown.empty.configureInConfig')}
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
              <Text style={{ fontSize: 12.5, fontWeight: '500', color: p().foreground }}>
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
