import { createAnimatedValue, effect, Image, lifecycle, reduceMotion, signal, Text, View } from 'nsh';
import { Button, Tab, Tabs } from 'nsh/base';
import { GCodeMark } from './branding';
import { buildDesktopStartupConnectingRingUri } from './desktop-illustrations';
import { Icon } from './Icon';
import { effectiveLocale, t } from './i18n';
import { loadConnections, refresh } from './state';
import { DesktopConnectionSurface } from './desktop-command-palette';
import {
  DESKTOP_BTN_TRANSITION,
  DESKTOP_GLASS_PILL_ACTIVE_STYLE,
  DESKTOP_SOLID_ACTIVE_STYLE,
  desktopGlassPillHoverStyle,
  desktopSpringTransition,
} from './desktop-motion';
import {
  DESKTOP_GEOMETRY,
  desktopGlassActiveFill,
  desktopGlassDividerColor,
  desktopGlassInsetFill,
  desktopPalette,
} from './desktop-theme';
import {
  DesktopTourEmblem,
  DesktopTourRise,
  DesktopTourStageCanvas,
  desktopTourGlassCardStyle,
  desktopTourPalette,
  desktopTourWindowSurfaceStyle,
} from './desktop-tour-stage';

export type DesktopBootPhase =
  | 'booting'
  | 'starting-local'
  | 'connecting-remote'
  | 'syncing'
  | 'remote-error'
  | 'ready'
  | 'local-error';

export type DesktopStartupBootstrapKey = 'connecting' | 'connectingRemote';

export type DesktopStartupSplashAction = Readonly<{
  testID: string;
  label: string;
  primary?: boolean;
  onPress: () => void;
}>;

/** Mirrors `packages/nsh/shared/lib/i18n/bootstrap.ts` without importing Web-only path aliases. */
const DESKTOP_STARTUP_BOOTSTRAP_MESSAGES: Readonly<
  Record<string, Readonly<Record<DesktopStartupBootstrapKey, string>>>
> = {
  en: {
    connecting: 'Connecting…',
    connectingRemote: 'Connecting to remote instance…',
  },
  fr: {
    connecting: 'Connexion…',
    connectingRemote: 'Connexion à l’instance distante…',
  },
  'zh-CN': {
    connecting: '正在连接…',
    connectingRemote: '正在连接远程实例…',
  },
  'zh-TW': {
    connecting: '正在連線…',
    connectingRemote: '正在連線至遠端執行個體…',
  },
  uk: {
    connecting: 'Підключення…',
    connectingRemote: 'Підключення до віддаленого екземпляра…',
  },
  es: {
    connecting: 'Conectando…',
    connectingRemote: 'Conectando con la instancia remota…',
  },
  'pt-BR': {
    connecting: 'Conectando…',
    connectingRemote: 'Conectando à instância remota…',
  },
  ko: {
    connecting: '연결 중…',
    connectingRemote: '원격 인스턴스에 연결 중…',
  },
  pl: {
    connecting: 'Łączenie…',
    connectingRemote: 'Łączenie ze zdalną instancją…',
  },
  ja: {
    connecting: '接続中…',
    connectingRemote: 'リモートインスタンスに接続中…',
  },
};

export function desktopStartupBootstrapMessage(
  key: DesktopStartupBootstrapKey,
  locale = effectiveLocale(),
): string {
  return (
    DESKTOP_STARTUP_BOOTSTRAP_MESSAGES[locale]?.[key] ??
    DESKTOP_STARTUP_BOOTSTRAP_MESSAGES.en[key]
  );
}

export function isDesktopSplashPhase(phase: DesktopBootPhase): boolean {
  return (
    phase === 'booting' ||
    phase === 'starting-local' ||
    phase === 'connecting-remote' ||
    phase === 'syncing' ||
    phase === 'remote-error'
  );
}

export function resolveDesktopStartupStatus(
  phase: DesktopBootPhase,
  options?: { remoteHostLabel?: string; locale?: string },
): string {
  const host = options?.remoteHostLabel?.trim() ?? '';
  switch (phase) {
    case 'booting':
      return desktopStartupBootstrapMessage('connecting', options?.locale);
    case 'starting-local':
      return `${t('settings.remoteInstances.page.phase.startingServer')}…`;
    case 'connecting-remote': {
      const base = host
        ? t('desktopHostSwitcher.startup.connectingTo', { host }).replace(/\.{3}$/, '…')
        : desktopStartupBootstrapMessage('connectingRemote', options?.locale);
      return base;
    }
    case 'syncing':
      return `${t('sessions.startupSync.title')}…`;
    case 'remote-error':
      return host
        ? t('desktopHostSwitcher.toast.instanceUnreachable', { host })
        : t('onboarding.desktopRecovery.remoteUnreachable.title');
    default:
      return '';
  }
}

function createSplashConnectingPulse(delayMs: number) {
  const opacity = createAnimatedValue(0.6);
  effect(() => {
    if (reduceMotion() || lifecycle() !== 'active') {
      opacity.set(0.6);
      return;
    }
    opacity.set(0.22);
    void opacity.keyframes([0.22, 0.95, 0.95, 0.22], {
      duration: 1600,
      delay: delayMs,
      easing: 'easeInOut',
      iterations: 'infinite',
    });
    return () => {
      void opacity.stop();
    };
  });
  return opacity;
}

export function DesktopStartupSplash(props: {
  statusText?: string;
  detailText?: string;
  actions?: readonly DesktopStartupSplashAction[];
}) {
  const p = () => desktopPalette();
  const connecting = () => !!props.statusText && !(props.actions?.length ?? 0);
  const pulse1 = createSplashConnectingPulse(0);
  const pulse2 = createSplashConnectingPulse(220);
  const pulse3 = createSplashConnectingPulse(440);
  return (
    <View
      testID="desktop-startup-splash"
      style={{
        flex: 1,
        width: '100%',
        height: '100%',
        alignItems: 'center',
        justifyContent: 'center',
        backgroundColor: p().background,
        position: 'relative',
      }}
    >
      {/* Hidden-titlebar drag strip so the window stays draggable during startup */}
      <View
        desktop={{ windowDrag: true }}
        style={{
          position: 'absolute',
          top: 0,
          left: 0,
          right: 0,
          height: DESKTOP_GEOMETRY.headerHeight,
        }}
      />

      {/* Ambient illustrated orbital connecting ring framing the steady 120px mark while connecting */}
      <If when={connecting()}>
        <View
          testID="desktop-startup-splash-connecting-ring"
          accessible={false}
          style={{
            position: 'absolute',
            left: '50%',
            top: '50%',
            marginLeft: -94,
            marginTop: -94,
            width: 188,
            height: 188,
            pointerEvents: 'none',
          }}
        >
          <Image
            accessible={false}
            src={buildDesktopStartupConnectingRingUri(p())}
            style={{ width: 188, height: 188 }}
          />
        </View>
      </If>

      {/* Electron-aligned centered 120×120 GCode portrait mark; never shifts when status changes */}
      <GCodeMark pixelSize={120} testID="desktop-startup-splash-logo" />

      {/* Single-line status caption anchored 24px below the centered 120px mark (60 + 24 = 84px) */}
      <If when={!!props.statusText || (props.actions?.length ?? 0) > 0}>
        <View
          style={{
            position: 'absolute',
            left: 0,
            right: 0,
            top: '50%',
            marginTop: 84,
            paddingHorizontal: 24,
            alignItems: 'center',
            gap: 12,
          }}
        >
          <If when={!!props.statusText}>
            <Text
              testID="desktop-startup-splash-status"
              style={{
                maxWidth: 360,
                fontSize: 13,
                lineHeight: 18,
                color: p().mutedForeground,
                textAlign: 'center',
                numberOfLines: 1,
                textOverflow: 'ellipsis',
              }}
            >
              {props.statusText ?? ''}
            </Text>
          </If>
          <If when={connecting()}>
            <View
              testID="desktop-startup-splash-pulse"
              accessible={false}
              style={{ flexDirection: 'row', alignItems: 'center', gap: 6 }}
            >
              <View style={{ width: 5, height: 5, borderRadius: 2.5, backgroundColor: p().primary ?? p().mutedForeground, opacity: pulse1 }} />
              <View style={{ width: 5, height: 5, borderRadius: 2.5, backgroundColor: p().primary ?? p().mutedForeground, opacity: pulse2 }} />
              <View style={{ width: 5, height: 5, borderRadius: 2.5, backgroundColor: p().primary ?? p().mutedForeground, opacity: pulse3 }} />
            </View>
          </If>
          <If when={!!props.detailText}>
            <Text
              testID="desktop-startup-splash-detail"
              style={{
                maxWidth: 420,
                fontSize: 12,
                lineHeight: 16,
                color: p().mutedForeground,
                opacity: 0.78,
                textAlign: 'center',
                numberOfLines: 2,
                textOverflow: 'ellipsis',
              }}
            >
              {props.detailText ?? ''}
            </Text>
          </If>
          <If when={(props.actions?.length ?? 0) > 0}>
            <View
              testID="desktop-startup-splash-actions"
              style={{
                flexDirection: 'row',
                flexWrap: 'wrap',
                alignItems: 'center',
                justifyContent: 'center',
                gap: 8,
              }}
            >
              <Each of={props.actions ?? []} key={action => action.testID}>
                {action => (
                  <Button
                    testID={action().testID}
                    style={{
                      height: 32,
                      paddingHorizontal: 14,
                      borderRadius: 8,
                      borderWidth: action().primary ? 0 : 1,
                      borderColor: p().border,
                      backgroundColor: action().primary ? p().buttonSolid : 'transparent',
                      alignItems: 'center',
                      justifyContent: 'center',
                      ...DESKTOP_BTN_TRANSITION,
                    }}
                    hoverStyle={{
                      backgroundColor: action().primary ? p().buttonSolidHover : p().hover,
                    }}
                    activeStyle={action().primary ? DESKTOP_SOLID_ACTIVE_STYLE : undefined}
                    onPress={() => action().onPress()}
                  >
                    <Text
                      style={{
                        fontSize: 12,
                        fontWeight: action().primary ? '500' : '400',
                        color: p().foreground,
                      }}
                    >
                      {action().label}
                    </Text>
                  </Button>
                )}
              </Each>
            </View>
          </If>
        </View>
      </If>
    </View>
  );
}

export function DesktopOnboardingChooser(props: {
  errorMessage?: string;
  onLocalReady: () => void;
  onRetryLocalServer: () => void;
}) {
  const activeTab = signal<'local' | 'remote'>('local');
  const tp = () => desktopTourPalette();

  return (
    <View
      testID="desktop-onboarding-chooser"
      style={{
        ...desktopTourWindowSurfaceStyle(),
        alignItems: 'center',
        justifyContent: 'center',
        padding: 24,
      }}
    >
      {/* Hidden-titlebar drag strip */}
      <View
        desktop={{ windowDrag: true }}
        style={{
          position: 'absolute',
          top: 0,
          left: 0,
          right: 0,
          height: DESKTOP_GEOMETRY.headerHeight,
          zIndex: 4,
        }}
      />

      {/* Full-Stage Aurora Glow, Optical Fiber Ribbons & Ambient Stardust */}
        <DesktopTourStageCanvas active={() => true} />
          <DesktopTourRise
            delay={40}
            style={{
              ...desktopTourGlassCardStyle({ variant: 'regular', radius: 22 }),
              width: 472,
              maxWidth: '94%',
              padding: 24,
              paddingTop: 18,
              gap: 16,
              zIndex: 2,
              overflow: 'hidden',
            }}
          >
            {/* Header with Compact Orbiting Emblem */}
            <View style={{ alignItems: 'center', gap: 14 }}>
              <DesktopTourEmblem size={60} orbit active={() => true} />
              <View style={{ alignItems: 'center', gap: 4 }}>
                <Text style={{ fontSize: 20, fontWeight: '600', color: tp().fg, textAlign: 'center', letterSpacing: -0.4 }}>
                  {t('onboarding.chooser.title')}
                </Text>
                <Text style={{ fontSize: 12.5, color: tp().fgMuted, textAlign: 'center', lineHeight: 18 }}>
                  {t('onboarding.chooser.description')}
                </Text>
              </View>
            </View>

            <Tabs
              orientation="horizontal"
              class="flex-row w-full"
              style={{
                width: '100%',
                flexDirection: 'row',
                backgroundColor: desktopGlassInsetFill(),
                borderRadius: 12,
                borderWidth: 0.5,
                borderColor: desktopGlassDividerColor(),
                padding: 3,
                gap: 3,
              }}
              indicatorClass="inset-y-[3px]"
              indicatorStyle={{
                borderRadius: 9,
                backgroundColor: desktopGlassActiveFill(),
              }}
            >
              {(
                [
                  ['local', 'onboarding.desktopRecovery.localUnavailable.useLocal'],
                  ['remote', 'onboarding.chooser.tabs.connectRemote'],
                ] as const
              ).map(([id, labelKey]) => {
                const active = () => activeTab() === id;
                return (
                  <Tab
                    testID={`desktop-onboarding-tab-${id}`}
                    selected={active()}
                    class="flex-1"
                    style={{
                      flex: 1,
                      minWidth: 0,
                      height: 32,
                      borderRadius: 9,
                      alignItems: 'center',
                      justifyContent: 'center',
                      paddingHorizontal: 12,
                      backgroundColor: 'transparent',
                      ...desktopSpringTransition(),
                    }}
                    onPress={() => activeTab.set(id)}
                  >
                    <Text
                      style={{
                        fontSize: 13,
                        fontWeight: active() ? '600' : '500',
                        color: active() ? tp().fg : tp().fgMuted,
                      }}
                    >
                      {t(labelKey)}
                    </Text>
                  </Tab>
                );
              })}
            </Tabs>

            <If when={activeTab() === 'local'}>
                  <View
                    style={{
                      ...desktopTourGlassCardStyle({ radius: 16 }),
                      padding: 16,
                      gap: 12,
                    }}
                  >
                    <Text style={{ fontSize: 14, fontWeight: '600', color: tp().fg }}>
                      {t('startup.initRecovery.title')}
                    </Text>
                    <If when={!!props.errorMessage}>
                      <Text style={{ fontSize: 12, color: tp().rose, lineHeight: 18 }}>
                        {props.errorMessage}
                      </Text>
                    </If>
                    <View style={{ flexDirection: 'row', justifyContent: 'center', gap: 8 }}>
                      <Button
                        testID="desktop-onboarding-retry-server"
                        style={{
                          height: 32,
                          paddingHorizontal: 16,
                          borderRadius: 999,
                          backgroundColor: tp().ctaBg,
                          alignItems: 'center',
                          justifyContent: 'center',
                          ...desktopSpringTransition(),
                        }}
                        hoverStyle={{ backgroundColor: tp().ctaHoverBg }}
                        activeStyle={DESKTOP_GLASS_PILL_ACTIVE_STYLE}
                        onPress={props.onRetryLocalServer}
                      >
                        <Text style={{ fontSize: 12.5, fontWeight: '600', color: tp().ctaFg }}>
                          {t('onboarding.desktopRecovery.localUnavailable.retry')}
                        </Text>
                      </Button>
                      <Button
                        style={{
                          height: 32,
                          paddingHorizontal: 16,
                          borderRadius: 999,
                          borderWidth: 0.5,
                          borderColor: desktopGlassDividerColor(),
                          backgroundColor: 'transparent',
                          alignItems: 'center',
                          justifyContent: 'center',
                          ...desktopSpringTransition(),
                        }}
                        hoverStyle={desktopGlassPillHoverStyle({ prominent: true })}
                        activeStyle={DESKTOP_GLASS_PILL_ACTIVE_STYLE}
                        onPress={() => activeTab.set('remote')}
                      >
                        <Text style={{ fontSize: 12.5, color: tp().fg }}>
                          {t('onboarding.chooser.tabs.connectRemote')}
                        </Text>
                      </Button>
                    </View>
                  </View>
            </If>

            {/* Tab 2: Connect to Remote Host */}
            <If when={activeTab() === 'remote'}>
              <DesktopConnectionSurface
                embedded
                onClose={() => {
                  void loadConnections({ forceReconnect: true }).then(() => refresh());
                  props.onLocalReady();
                }}
              />
            </If>
          </DesktopTourRise>
    </View>
  );
}
