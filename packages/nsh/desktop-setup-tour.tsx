import { shake } from 'radashi';
import {
  Canvas,
  cleanup,
  Clipboard,
  computed,
  effect,
  Image,
  lifecycle,
  openUrl,
  platform,
  Scroll,
  Storage,
  Text,
  untracked,
  View,
} from 'nsh';
import { hasMacGlass } from './glass-surface';
import { Button, Switch, Tab, Tabs } from 'nsh/base';
import {
  buildPairingConnectionPayload,
  encodePairingConnectionPayload,
  type PairingEndpointCandidate,
} from './shared/lib/connectionPayload';
import { parseSpeechSettings, type SpeechSettings } from './settings-voice-schema';
import type { I18nKey } from './shared/lib/i18n/messages/en';
import doubaoIcon from './assets/model-icons/doubao.svg';
import { assistantQRMatrix } from './assistants-qr';
import { GCodeWordmark } from './branding';
import { Icon } from './Icon';
import { t } from './i18n';
import { createScopeLane, createStore } from './kit';
import { record, text } from './model';
import { DesktopNavPageProvider } from './navigation-page';
import { SettingsBasics } from './settings-basics';
import {
  SettingsCompactPaneProvider,
  SettingsGroup,
  SettingsRow,
  SettingsSelect,
  SettingsTextInput,
} from './settings-controls';
import { SettingsProviders } from './settings-providers';
import { scopedSettingsPath, settingsObject, settingsRows } from './settings-protocol';
import { setupTourASRResources, createSetupTourDoubao } from './setup-tour-voice';
import { app } from './state';
import {
  DESKTOP_GLASS_PILL_ACTIVE_STYLE,
  DesktopConfirmPop,
  DesktopSpinner,
  DesktopSpringRefreshIcon,
  desktopGlassPillHoverStyle,
  desktopSpringTransition,
} from './desktop-motion';
import {
  useDesktopWindowActions,
} from './desktop-state';
import {
  desktopGlassActiveFill,
  desktopGlassDividerColor,
  desktopGlassInsetFill,
} from './desktop-theme';
import { titleBarRightInset } from './desktop-titlebar';
import {
  createDesktopTourStageFx,
  DesktopTourCapabilitiesTheater,
  DesktopTourConnectTopology,
  DesktopTourEmblem,
  DesktopTourGhostCta,
  DesktopTourPrimaryCta,
  DesktopTourRise,
  DesktopTourStageCanvas,
  desktopTourGlassCapsuleStyle,
  desktopTourGlassCardHoverStyle,
  desktopTourGlassCardStyle,
  desktopTourPalette,
  desktopTourWindowSurfaceStyle,
} from './desktop-tour-stage';

export type DesktopSetupTourStep = 0 | 1 | 2 | 3 | 4;
type TourSubPage = 'tour' | 'providers' | 'voice' | 'asr' | 'pair';
type DesktopToolId = 'ego-lite' | 'cue';
type DesktopToolStatus = 'installed' | 'missing' | 'unknown';
type TourIconName = Parameters<typeof Icon>[0]['name'];

const SETUP_TOUR_STORAGE_KEY = 'gcode.nsh.desktop.setupTour.v2';
const READY_SUGGESTIONS = [
  {
    id: 'project',
    label: 'tour.readyProjectLabel' as I18nKey,
    desc: 'tour.readyProjectDesc' as I18nKey,
    prompt: 'tour.readyProjectPrompt' as I18nKey,
    icon: 'folder-open' as TourIconName,
    accent: '#38bdf8',
  },
  {
    id: 'tools',
    label: 'tour.readyToolsLabel' as I18nKey,
    desc: 'tour.readyToolsDesc' as I18nKey,
    prompt: 'tour.readyToolsPrompt' as I18nKey,
    icon: 'download' as TourIconName,
    accent: '#34d399',
  },
  {
    id: 'customize',
    label: 'tour.readyCustomizeLabel' as I18nKey,
    desc: 'tour.readyCustomizeDesc' as I18nKey,
    prompt: 'tour.readyCustomizePrompt' as I18nKey,
    icon: 'palette' as TourIconName,
    accent: '#c084fc',
  },
  {
    id: 'recruit',
    label: 'tour.readyRecruitLabel' as I18nKey,
    desc: 'tour.readyRecruitDesc' as I18nKey,
    prompt: 'tour.readyRecruitPrompt' as I18nKey,
    icon: 'robot-2' as TourIconName,
    accent: '#f472b6',
  },
] as const;

const EGO_LITE_URL = 'https://lite.ego.app/';
const CUE_URL = 'https://usecue.dev/';
const VOLCENGINE_SPEECH_CONSOLE_URL = 'https://console.volcengine.com/speech/new';
const RELAY_DOCS_URL = 'https://github.com/example/gcode/tree/main/packages/relay-native';
const RELEASES_URL = 'https://github.com/example/gcode/releases';

export type DesktopSetupTourRecord = Readonly<{
  step: DesktopSetupTourStep;
  dismissed: boolean;
}>;

type TourStorageLike = {
  getItem: (key: string) => Promise<string | null>;
  setItem: (key: string, value: string) => Promise<unknown>;
};

const VALID_STEPS = new Set<number>([0, 1, 2, 3, 4]);

export async function readDesktopSetupTourProgress(
  hostKey: string,
  storage: TourStorageLike = Storage,
): Promise<DesktopSetupTourRecord> {
  if (!hostKey) return { step: 0, dismissed: false };
  try {
    const raw = await storage.getItem(SETUP_TOUR_STORAGE_KEY);
    if (!raw) return { step: 0, dismissed: false };
    const parsed = JSON.parse(raw) as Record<string, unknown>;
    const entry = parsed?.[hostKey];
    if (!entry || typeof entry !== 'object') return { step: 0, dismissed: false };
    const rec = entry as { step?: unknown; dismissed?: unknown };
    const step = typeof rec.step === 'number' && VALID_STEPS.has(rec.step)
      ? (rec.step as DesktopSetupTourStep)
      : 0;
    return { step, dismissed: rec.dismissed === true };
  } catch {
    return { step: 0, dismissed: false };
  }
}

export async function saveDesktopSetupTourProgress(
  hostKey: string,
  next: DesktopSetupTourRecord,
  storage: TourStorageLike = Storage,
): Promise<void> {
  if (!hostKey) return;
  try {
    const raw = await storage.getItem(SETUP_TOUR_STORAGE_KEY);
    const parsed = raw ? (JSON.parse(raw) as Record<string, unknown>) : {};
    const table = parsed && typeof parsed === 'object' ? { ...parsed } : {};
    table[hostKey] = { step: next.step, dismissed: next.dismissed };
    await storage.setItem(SETUP_TOUR_STORAGE_KEY, JSON.stringify(table));
  } catch {
    // Non-fatal persistence failure.
  }
}

/** Matches Electron SetupTourHost eligibility: fresh empty workspace & not yet dismissed on this Host. */
export function shouldAutoOpenDesktopSetupTour(input: {
  connected: boolean;
  projectsLoaded: boolean;
  projectCount: number;
  dismissed: boolean;
}): boolean {
  return input.connected && input.projectsLoaded && input.projectCount === 0 && !input.dismissed;
}

// ============================================================================
// Top Luminous Progress Thread & Liquid Glass Stage Navigation
// ============================================================================

function DesktopTourStageHeader(props: {
  firstRun?: boolean;
  activeStep: () => DesktopSetupTourStep;
  disabled: () => boolean;
  onSelectStep: (step: DesktopSetupTourStep) => void;
}) {
  const tp = () => desktopTourPalette();
  const mac = platform.os === 'macos';
  const stages: ReadonlyArray<{ step: DesktopSetupTourStep; labelKey: I18nKey }> = [
    { step: 0, labelKey: 'tour.welcome' },
    { step: 1, labelKey: 'tour.models' },
    { step: 2, labelKey: 'tour.capabilitiesHeading' },
    { step: 3, labelKey: 'tour.connect' },
    { step: 4, labelKey: 'tour.ready' },
  ];

  return (
    <View
      testID="desktop-tour-stage-header"
      desktop={{ windowDrag: true }}
      style={{
        position: 'relative',
        zIndex: 10,
        height: 52,
        flexDirection: 'row',
        alignItems: 'center',
        justifyContent: 'space-between',
        paddingLeft: mac ? 78 : 16,
        paddingRight: mac ? 78 : 16,
        gap: 10,
      }}
    >
      <View style={{ flex: 1 }} />
      <View desktop={{ windowDrag: false }}>
        <Tabs
          orientation="horizontal"
          style={{
            ...desktopTourGlassCapsuleStyle({ variant: 'regular' }),
            flexDirection: 'row',
            alignItems: 'center',
            padding: 3,
            gap: 2,
          }}
          indicatorClass="inset-y-[3px]"
          indicatorStyle={{
            borderRadius: 999,
            backgroundColor: tp().ctaBg,
            ...(platform.os !== 'android'
              ? {
                  boxShadow: tp().dark
                    ? '0 2px 10px rgba(255, 255, 255, 0.16)'
                    : '0 2px 10px rgba(15, 23, 42, 0.16)',
                }
              : {}),
          }}
        >
          {stages.map(item => {
            const active = () => props.activeStep() === item.step;
            const completed = () => item.step < props.activeStep();
            return (
              <Tab
                testID={`desktop-tour-step-tab-${item.step}`}
                selected={active()}
                disabled={props.disabled()}
                style={{
                  height: 26,
                  paddingHorizontal: 11,
                  borderRadius: 999,
                  flexDirection: 'row',
                  alignItems: 'center',
                  justifyContent: 'center',
                  gap: 4,
                  backgroundColor: 'transparent',
                  ...desktopSpringTransition(),
                }}
                onPress={() => props.onSelectStep(item.step)}
              >
                <If when={completed() && !active()}>
                  <Icon name="check" size={11} color={tp().emerald} />
                </If>
                <Text
                  style={{
                    fontSize: 11.5,
                    fontWeight: active() ? '600' : '500',
                    color: active() ? tp().ctaFg : completed() ? tp().fg : tp().fgMuted,
                  }}
                >
                  {t(item.labelKey)}
                </Text>
              </Tab>
            );
          })}
        </Tabs>
      </View>
      <View style={{ flex: 1, minWidth: titleBarRightInset(props.firstRun ? undefined : 1) }} />
    </View>
  );
}

// ============================================================================
// Inline Pairing v2 QR Glass Panel (Act 3 sub-view)
// ============================================================================

function DesktopTourQrCanvas(props: { value: string; size?: number }) {
  const size = props.size ?? 164;
  const matrix = computed(() => {
    try {
      return assistantQRMatrix(props.value);
    } catch {
      return null;
    }
  });

  return (
    <Canvas
      testID="desktop-tour-qr-canvas"
      accessible
      accessibilityLabel={t('settings.remoteInstances.clientAuth.qrAlt')}
      style={{ width: size, height: size, borderRadius: 12 }}
      draw={(cx, { width: w, height: h }) => {
        const grid = matrix();
        cx.clearRect(0, 0, w, h);
        cx.fillStyle = '#FFFFFF';
        cx.beginPath();
        cx.roundRect(0, 0, w, h, 12);
        cx.fill();
        if (!grid) return;
        const pad = 12;
        const cell = (Math.min(w, h) - pad * 2) / grid.length;
        cx.fillStyle = '#090D16';
        for (let r = 0; r < grid.length; r++) {
          const row = grid[r]!;
          for (let c = 0; c < row.length; c++) {
            if (!row[c]) continue;
            cx.fillRect(
              pad + c * cell,
              pad + r * cell,
              Math.ceil(cell * 1.03),
              Math.ceil(cell * 1.03),
            );
          }
        }
      }}
    />
  );
}

function DesktopTourPairingPanel(props: {
  active: () => boolean;
  pairedDevice: () => string | null;
  onPaired: (deviceName: string) => void;
}) {
  const tp = () => desktopTourPalette();
  const scopeLane = createScopeLane({ active: props.active });
  const [st, setSt] = createStore({
    loading: true,
    error: '',
    includeRelay: true,
    relayAvailable: false,
    pairingCode: '',
    pairingId: '',
    fingerprint: '',
    copied: false,
    refreshNonce: 0,
  });

  let flightId = 0;
  let pollTimer: ReturnType<typeof setInterval> | undefined;
  let copyTimer: ReturnType<typeof setTimeout> | undefined;

  const stopPolling = () => {
    if (pollTimer !== undefined) {
      clearInterval(pollTimer);
      pollTimer = undefined;
    }
  };
  cleanup(() => {
    stopPolling();
    if (copyTimer !== undefined) clearTimeout(copyTimer);
  });

  effect(() => {
    const isActive = props.active();
    const lane = scopeLane.lane();
    const wantRelay = st.includeRelay();
    const _nonce = st.refreshNonce();
    stopPolling();
    if (!isActive || !lane) return;

    const myFlight = ++flightId;
    setSt({ loading: true, error: '', pairingCode: '', pairingId: '', fingerprint: '' });

    void (async () => {
      try {
        const transports = settingsObject(await lane.request('/api/client-auth/pairing/transports'));
        if (flightId !== myFlight || !lane.current()) return;

        const relayAvail = transports.relayAvailable === true;
        const effectiveRelay = wantRelay && relayAvail;
        const lan = text(transports.lan).trim() || undefined;
        const local = text(transports.local).trim() || undefined;
        const relayUrl = text(transports.relayUrl).trim() || undefined;
        const label = text(transports.serverName).trim() || undefined;

        const serverUrl = effectiveRelay ? lan : (lan ?? local);
        const includeDirect = effectiveRelay ? Boolean(lan) : true;

        const created = settingsObject(
          await lane.request('/api/client-auth/pairing/sessions', 'POST', shake({
            label,
            allowedClientKinds: ['mobile', 'desktop'],
            serverUrl: serverUrl || undefined,
            includeRelay: effectiveRelay,
            includeDirect,
            ...(effectiveRelay && relayUrl ? { relayUrl } : {}),
          })),
        );
        if (flightId !== myFlight || !lane.current()) return;

        const pairing = record(created.pairing);
        const server = record(created.server);
        const pairingId = text(pairing.id);
        const secret = text(pairing.secret);
        if (!pairingId || !secret) throw new Error(t('tour.pairUnavailable'));

        const candidates = Array.isArray(server.candidates)
          ? (server.candidates as PairingEndpointCandidate[])
          : [];
        const payload = buildPairingConnectionPayload({
          pairingId,
          secret,
          label: label || text(server.label) || undefined,
          fingerprint: text(pairing.fingerprint) || undefined,
          expiresAt: text(pairing.expiresAt) || undefined,
          candidates,
        });
        const encoded = encodePairingConnectionPayload(payload);

        setSt({
          loading: false,
          relayAvailable: relayAvail,
          pairingId,
          pairingCode: encoded,
          fingerprint: text(pairing.fingerprint).trim(),
        });

        // Poll connected clients every 2.5s for redemption confirmation
        pollTimer = setInterval(() => {
          if (flightId !== myFlight || !lane.current() || lifecycle() !== 'active') return;
          void lane
            .request('/api/client-auth/clients')
            .then(raw => {
              if (flightId !== myFlight || !lane.current()) return;
              const obj = settingsObject(raw);
              const clients = settingsRows(obj.clients ?? raw);
              const matched = clients.find(c => text(c.pairingId) === pairingId && !c.revokedAt);
              if (matched) {
                stopPolling();
                const name =
                  text(matched.deviceName).trim() ||
                  text(matched.label).trim() ||
                  text(matched.devicePlatform).trim() ||
                  text(matched.id) ||
                  'Mobile';
                props.onPaired(name);
              }
            })
            .catch(() => {});
        }, 2500);
      } catch (err) {
        if (flightId !== myFlight || !lane.current()) return;
        setSt({
          loading: false,
          error: err instanceof Error ? err.message : t('tour.pairUnavailable'),
        });
      }
    })();
  });

  async function handleCopyCode() {
    const code = st.pairingCode();
    if (!code) return;
    await Clipboard.writeText(code).catch(() => {});
    setSt('copied', true);
    if (copyTimer !== undefined) clearTimeout(copyTimer);
    copyTimer = setTimeout(() => setSt('copied', false), 2000);
  }

  return (
    <View
      testID="desktop-tour-pairing-panel"
      style={{
        ...desktopTourGlassCardStyle({ radius: 20, accent: props.pairedDevice() ? 'emerald' : 'cyan' }),
        padding: 18,
        gap: 14,
      }}
    >
      <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', gap: 12 }}>
        <View style={{ flex: 1, minWidth: 0, gap: 3 }}>
          <Text style={{ fontSize: 15, fontWeight: '600', color: tp().fg }}>
            {t('tour.pairDialogTitle')}
          </Text>
          <Text style={{ fontSize: 12, color: tp().fgMuted }}>
            {t('tour.pairDialogSubtitle')}
          </Text>
        </View>
        <If when={Boolean(props.pairedDevice())}>
          <View
            style={{
              flexDirection: 'row',
              alignItems: 'center',
              gap: 6,
              paddingHorizontal: 10,
              paddingVertical: 4,
              borderRadius: 999,
              backgroundColor: tp().dark ? 'rgba(52, 211, 153, 0.16)' : 'rgba(16, 185, 129, 0.12)',
              borderWidth: 0.5,
              borderColor: tp().dark ? 'rgba(52, 211, 153, 0.36)' : 'rgba(5, 150, 105, 0.28)',
            }}
          >
            <View style={{ width: 6, height: 6, borderRadius: 3, backgroundColor: tp().emerald }} />
            <Text style={{ fontSize: 11.5, fontWeight: '600', color: tp().emerald }}>
              {props.pairedDevice() ?? ''}
            </Text>
          </View>
        </If>
      </View>

      <View style={{ flexDirection: 'row', alignItems: 'center', gap: 18 }}>
        {/* QR Code Glass Frame */}
        <View
          style={{
            ...desktopTourGlassCardStyle({ variant: 'clear', radius: 16 }),
            width: 174,
            height: 174,
            padding: 6,
            alignItems: 'center',
            justifyContent: 'center',
            flexShrink: 0,
          }}
        >
          <If when={st.loading()}>
            <DesktopSpinner size={24} color={tp().cyan} />
          </If>
          <If when={!st.loading() && Boolean(st.error())}>
            <View style={{ alignItems: 'center', gap: 8, padding: 10 }}>
              <Icon name="scan-2" size={20} color={tp().fgMuted} />
              <Text style={{ fontSize: 11, color: tp().fgMuted, textAlign: 'center' }}>
                {st.error()}
              </Text>
              <DesktopTourGhostCta
                label={t('chat.questionDelegate.retry')}
                icon="refresh"
                bordered
                onPress={() => setSt('refreshNonce', st.refreshNonce() + 1)}
              />
            </View>
          </If>
          <If when={!st.loading() && !st.error() && Boolean(st.pairingCode())}>
            <DesktopTourQrCanvas value={st.pairingCode()} size={162} />
          </If>
        </View>

        {/* Controls & Metadata */}
        <View style={{ flex: 1, minWidth: 0, gap: 12 }}>
          <If when={st.relayAvailable()}>
            <View
              style={{
                flexDirection: 'row',
                alignItems: 'center',
                justifyContent: 'space-between',
                gap: 10,
                paddingHorizontal: 12,
                paddingVertical: 9,
                borderRadius: 12,
                backgroundColor: desktopGlassInsetFill(),
              }}
            >
              <Text style={{ fontSize: 12.5, fontWeight: '500', color: tp().fg, flex: 1 }}>
                {t('tour.pairRelayToggle')}
              </Text>
              <Switch
                checked={st.includeRelay()}
                onChange={e => setSt('includeRelay', e.checked)}
              />
            </View>
          </If>

          <If when={Boolean(st.fingerprint())}>
            <View style={{ gap: 3 }}>
              <Text style={{ fontSize: 11, color: tp().fgSubtle }}>{t('tour.pairFingerprint')}</Text>
              <Text
                style={{
                  fontSize: 12,
                  fontWeight: '600',
                  color: tp().fg,
                  fontFamily: 'monospace',
                }}
              >
                {st.fingerprint()}
              </Text>
            </View>
          </If>

          <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: 8 }}>
            <If when={Boolean(st.pairingCode())}>
              <Button
                style={{
                  ...desktopTourGlassCapsuleStyle({ variant: 'clear' }),
                  height: 32,
                  paddingHorizontal: 12,
                  flexDirection: 'row',
                  alignItems: 'center',
                  gap: 6,
                  ...desktopSpringTransition(),
                }}
                hoverStyle={
                  hasMacGlass()
                    ? { glassTintColor: tp().glassTintHover }
                    : desktopGlassPillHoverStyle({ prominent: true })
                }
                activeStyle={DESKTOP_GLASS_PILL_ACTIVE_STYLE}
                onPress={() => { void handleCopyCode(); }}
              >
                <DesktopConfirmPop active={() => st.copied()}>
                  <Icon
                    name={st.copied() ? 'check' : 'file-copy'}
                    size={13}
                    color={st.copied() ? tp().emerald : tp().fgMuted}
                  />
                </DesktopConfirmPop>
                <Text style={{ fontSize: 12, fontWeight: '500', color: tp().fg }}>
                  {st.copied()
                    ? t('onboarding.common.status.copiedToClipboard')
                    : t('mobile.connect.link.label')}
                </Text>
              </Button>
            </If>

            <DesktopTourGhostCta
              label={t('tour.pairDownloadApp')}
              icon="external-link"
              bordered
              onPress={() => { void openUrl(RELEASES_URL).catch(() => {}); }}
            />
          </View>
        </View>
      </View>
    </View>
  );
}

// ============================================================================
// Inline Volcengine Doubao Voice Sub-Form (Act 2 sub-view)
// ============================================================================

function DesktopTourDoubaoForm(props: {
  active: () => boolean;
  onSaved: () => void;
}) {
  const tp = () => desktopTourPalette();
  const scopeLane = createScopeLane({ active: props.active });
  const [ui, setUi] = createStore({
    data: {} as Record<string, unknown>,
    ready: false,
    busy: false,
    error: '',
  });

  const initialLane = scopeLane.lane();
  const voice = createSetupTourDoubao({
    send: initialLane?.request ?? (async () => { throw new Error('host_operation_stale'); }),
    current: scopeLane.current,
    active: () => props.active() && lifecycle() === 'active' && scopeLane.current(),
    changed: state => setUi({ data: state.data, ready: state.ready }),
  });

  effect(() => {
    const lane = scopeLane.lane();
    if (!props.active() || !lane) return;
    void voice.load().catch(() => {
      if (lane.current()) setUi('error', t('settings.voice.volcengine.loadFailed'));
    });
  });

  const val = (key: string) => (typeof ui.data()[key] === 'string' ? (ui.data()[key] as string) : '');

  async function handleSave() {
    if (ui.busy()) return;
    setUi({ busy: true, error: '' });
    try {
      await voice.save();
      props.onSaved();
    } catch (err) {
      setUi('error', err instanceof Error ? err.message : t('tour.operationFailed'));
    } finally {
      setUi('busy', false);
    }
  }

  return (
    <View style={{ gap: 12 }}>
      <If when={!ui.ready() && !ui.error()}>
        <View style={{ alignItems: 'center', paddingVertical: 28 }}>
          <DesktopSpinner size={20} color={tp().cyan} />
        </View>
      </If>
      <If when={ui.ready()}>
        <SettingsGroup label={t('settings.voice.volcengine.name')} description={t('settings.voice.volcengine.asrContextHelp')}>
          <SettingsRow label={t('settings.voice.page.field.apiKey')} description={voice.configured() ? t('tour.saved') : undefined}>
            <SettingsTextInput
              accessibilityLabel={t('settings.voice.page.field.apiKey')}
              value={val('apiKey')}
              masked
              autoCapitalize="none"
              autoCorrect={false}
              disabled={ui.busy()}
              onChange={next => voice.update('apiKey', next)}
            />
          </SettingsRow>
          <SettingsRow label={t('settings.voice.volcengine.asrResource')} separated>
            <SettingsSelect
              label={t('settings.voice.volcengine.asrResource')}
              value={val('asrResourceId')}
              disabled={ui.busy()}
              searchable
              items={[...setupTourASRResources]}
              onChange={next => voice.update('asrResourceId', next)}
            />
          </SettingsRow>
        </SettingsGroup>
        <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', gap: 12 }}>
          <Text style={{ fontSize: 11.5, color: tp().fgMuted, flex: 1 }}>
            {t('tour.voiceQuota')}
          </Text>
          <DesktopTourPrimaryCta
            testID="desktop-tour-voice-save"
            label={t('settings.common.actions.saveChanges')}
            busy={ui.busy()}
            onPress={() => { void handleSave(); }}
          />
        </View>
      </If>
      <If when={Boolean(ui.error())}>
        <Text style={{ fontSize: 12, color: tp().rose }}>{ui.error()}</Text>
      </If>
    </View>
  );
}

// ============================================================================
// Main 5-Act Liquid Glass Desktop Setup Tour
// ============================================================================

export function DesktopSetupTour(props?: {
  open?: () => boolean;
  firstRun?: boolean;
  initialStep?: DesktopSetupTourStep;
  onClose?: () => void;
  onStartChat?: (initialPrompt?: string) => void;
}) {
  const { desktopCurrentDirectory, desktopOpenNewSession, desktopState } = useDesktopWindowActions();
  const isOpen = () => props?.open?.() ?? true;
  const tp = () => desktopTourPalette();
  const stage = createDesktopTourStageFx();
  const scopeLane = createScopeLane({ active: isOpen });

  const [tour, setTour] = createStore({
    step: (props?.initialStep ?? 0) as DesktopSetupTourStep,
    page: 'tour' as TourSubPage,
    directConnected: false,
    awake: false,
    desktopTools: { 'ego-lite': 'unknown', cue: 'unknown' } as Record<DesktopToolId, DesktopToolStatus>,
    toolsLoading: false,
    speech: null as SpeechSettings | null,
    voiceSaved: false,
    pairedDevice: null as string | null,
    busy: false,
    error: '',
    createProvider: false,
  });

  const hostKey = computed(() => {
    const conn = app.connection();
    return conn ? `${conn.id}:${conn.url}` : 'local';
  });

  const directory = computed(() => desktopCurrentDirectory(app.projects()));

  // Hydrate saved step when tour opens (unless explicit initialStep override was passed)
  let wasOpen = false;
  effect(() => {
    const openNow = isOpen();
    if (openNow && !wasOpen) {
      wasOpen = true;
      const key = untracked(hostKey);
      if (props?.initialStep !== undefined) {
        setTour({ step: props.initialStep, page: 'tour', error: '', awake: false });
        if (props.initialStep === 4) stage.fx.confetti();
      } else {
        void readDesktopSetupTourProgress(key).then(saved => {
          if (!untracked(isOpen)) return;
          setTour({ step: saved.step, page: 'tour', error: '', awake: false });
          if (saved.step === 4) stage.fx.confetti();
        });
      }
    } else if (!openNow) {
      wasOpen = false;
    }
  });

  // Load desktop tools & speech status when entering Act 2
  async function loadCapabilitiesStatus() {
    const lane = scopeLane.lane();
    if (!lane) return;
    setTour('toolsLoading', true);
    try {
      const [toolsRes, speechRes] = await Promise.allSettled([
        lane.request('/api/gcode/onboarding/desktop-tools'),
        lane.request('/api/voice/settings'),
      ]);
      if (!lane.current()) return;
      if (toolsRes.status === 'fulfilled') {
        const obj = settingsObject(toolsRes.value);
        const map = record(obj.tools);
        const parse = (v: unknown): DesktopToolStatus =>
          v === 'installed' || v === 'missing' || v === 'unknown' ? v : 'unknown';
        setTour('desktopTools', {
          'ego-lite': parse(map['ego-lite']),
          cue: parse(map.cue),
        });
      } else {
        setTour('desktopTools', { 'ego-lite': 'unknown', cue: 'unknown' });
      }
      if (speechRes.status === 'fulfilled') {
        setTour('speech', parseSpeechSettings(settingsObject(speechRes.value)));
      }
    } finally {
      if (lane.current()) setTour('toolsLoading', false);
    }
  }

  effect(() => {
    if (isOpen() && tour.step() === 2) {
      void loadCapabilitiesStatus();
    }
  });

  function moveStep(next: DesktopSetupTourStep) {
    setTour({
      step: next,
      page: 'tour',
      awake: false,
      error: '',
    });
    void saveDesktopSetupTourProgress(untracked(hostKey), { step: next, dismissed: false });
    stage.fx.stepPulse((next + 1) / 5);
    if (next === 4) {
      setTimeout(() => {
        if (untracked(isOpen) && untracked(tour.step) === 4) stage.fx.confetti();
      }, 140);
    }
  }

  function dismissTour() {
    const currentStep = untracked(tour.step);
    void saveDesktopSetupTourProgress(untracked(hostKey), { step: currentStep, dismissed: true });
    if (props?.onClose) props.onClose();
    else desktopState.setupTourOpen.set(false);
  }

  function finishAndStartChat(initialPrompt?: string) {
    void saveDesktopSetupTourProgress(untracked(hostKey), { step: 4, dismissed: true });
    if (props?.onStartChat) {
      props.onStartChat(initialPrompt);
      return;
    }
    desktopState.setupTourOpen.set(false);
    desktopOpenNewSession(undefined, undefined, initialPrompt);
  }

  async function verifyDirectModelsAvailable(): Promise<boolean> {
    const lane = scopeLane.lane();
    if (!lane) return false;
    const dir = untracked(directory);
    const data = settingsObject(
      await lane.request(scopedSettingsPath('/api/config/catalog/providers', dir)),
    );
    const providers = settingsRows(data.providers);
    return data.schemaVersion === 1 && !data.partial && providers.some(
      pr => pr.models && typeof pr.models === 'object' && !Array.isArray(pr.models) && Object.keys(pr.models).length > 0,
    );
  }

  async function handleProceed() {
    if (tour.busy()) return;
    const step = tour.step();
    setTour({ busy: true, error: '' });
    try {
      if (step === 1) {
        const hasModels = await verifyDirectModelsAvailable();
        if (!hasModels) {
          setTour('error', t('tour.noModels'));
          return;
        }
        setTour({ directConnected: true, awake: true, page: 'tour' });
        stage.fx.burst(0.5, 0.36, 56);
        return;
      }

      if (step === 2) {
        moveStep(3);
      }
    } catch {
      setTour('error', t('tour.operationFailed'));
    } finally {
      setTour('busy', false);
    }
  }

  const isVoiceConfigured = () => Boolean(tour.speech()?.configured || tour.voiceSaved());
  const isVoiceSubPage = () => tour.page() === 'voice' || tour.page() === 'asr';

  const summaryItems = computed(() => {
    const items: Array<{ id: string; label: string }> = [];
    if (tour.directConnected()) items.push({ id: 'models', label: t('tour.models') });
    if (isVoiceConfigured()) items.push({ id: 'voice', label: t('tour.summaryVoice') });
    if (tour.pairedDevice()) items.push({ id: 'paired', label: t('tour.summaryPaired') });
    return items;
  });

  const openProviderCatalog = () => setTour({ awake: false, page: 'providers', createProvider: false, error: '' });
  const providerConnected = () => {
    setTour({ directConnected: true, awake: true, page: 'tour', createProvider: false });
    stage.fx.burst(0.5, 0.36, 56);
  };

  const welcomeTitleParts = () => t('tour.welcomeTitle').split('GCode');

  return (
    <View testID="desktop-setup-tour-shell" style={desktopTourWindowSurfaceStyle()}>
        {/* Behind-Glass GPU/2D Particle, Aurora & Flowing Silk Ribbon Engine */}
        <DesktopTourStageCanvas
          active={isOpen}
          showRibbons={() => tour.page() === 'tour'}
          bindFx={stage.bind}
        />

        {/* Floating Liquid Glass Stage Pill in Native Hidden Titlebar */}
        <DesktopTourStageHeader
          firstRun={props?.firstRun}
          activeStep={() => tour.step()}
          disabled={() => tour.busy()}
          onSelectStep={moveStep}
        />

        {/* Main Scrollable Stage Viewport */}
        <Scroll
          style={{ flex: 1, minHeight: 0, zIndex: 4 }}
          contentStyle={{
            paddingHorizontal: 26,
            paddingTop: 6,
            paddingBottom: 14,
            flexGrow: 1,
          }}
        >
          {/* Embedded Sub-View: All Providers Catalog */}
          <If when={tour.page() === 'providers'}>
            <View style={{ gap: 12, flex: 1 }}>
              <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', gap: 10 }}>
                <Text style={{ fontSize: 15, fontWeight: '600', color: tp().fg }}>
                  {t('tour.modelsHeading')}
                </Text>
              </View>
              <View style={{ ...desktopTourGlassCardStyle({ radius: 16 }), padding: 12, flex: 1 }}>
                <DesktopNavPageProvider suppressBack>
                  <SettingsCompactPaneProvider value={true}>
                    <Each of={[tour.createProvider()]} key={create => String(create)}>{create =>
                      <SettingsProviders
                        page="providers"
                        create={create()}
                        directory={directory()}
                        active={isOpen() && tour.page() === 'providers'}
                        onBack={() => setTour('createProvider', false)}
                        onOpen={route => setTour('createProvider', !!route.create)}
                        onSetupConnected={providerConnected}
                        onConnect={() => {}}
                      />
                    }</Each>
                  </SettingsCompactPaneProvider>
                </DesktopNavPageProvider>
              </View>
            </View>
          </If>

          <If when={isVoiceSubPage()}>
            <View style={{ gap: 14 }}>
              <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', gap: 10 }}>
                <Tabs
                  orientation="horizontal"
                  style={{
                    flexDirection: 'row',
                    backgroundColor: desktopGlassInsetFill(),
                    borderRadius: 999,
                    padding: 3,
                    gap: 3,
                  }}
                  indicatorClass="inset-y-[3px]"
                  indicatorStyle={{ borderRadius: 999, backgroundColor: desktopGlassActiveFill() }}
                >
                  {(
                    [
                      ['voice', 'settings.voice.volcengine.name'],
                      ['asr', 'settings.voice.page.section.speechRecognition'],
                    ] as ReadonlyArray<readonly ['voice' | 'asr', I18nKey]>
                  ).map(([id, labelKey]) => (
                    <Tab
                      selected={tour.page() === id}
                      style={{
                        height: 28,
                        paddingHorizontal: 12,
                        borderRadius: 999,
                        alignItems: 'center',
                        justifyContent: 'center',
                        backgroundColor: 'transparent',
                        ...desktopSpringTransition(),
                      }}
                      onPress={() => setTour('page', id)}
                    >
                      <Text
                        style={{
                          fontSize: 12,
                          fontWeight: tour.page() === id ? '600' : '500',
                          color: tour.page() === id ? tp().fg : tp().fgMuted,
                        }}
                      >
                        {t(labelKey)}
                      </Text>
                    </Tab>
                  ))}
                </Tabs>
                <Button
                  style={{ paddingVertical: 4 }}
                  onPress={() => {
                    void openUrl(
                      VOLCENGINE_SPEECH_CONSOLE_URL,
                    ).catch(() => {});
                  }}
                >
                  <Text style={{ fontSize: 12, color: tp().cyan }}>
                    {t('tour.voiceConsole')} ↗
                  </Text>
                </Button>
              </View>

              <View style={{ ...desktopTourGlassCardStyle({ radius: 18 }), padding: 16 }}>
                <If when={tour.page() === 'voice'}>
                  <DesktopTourDoubaoForm
                    active={() => isOpen() && tour.page() === 'voice'}
                    onSaved={() => {
                      setTour({ voiceSaved: true, page: 'tour' });
                      stage.fx.burst(0.5, 0.42, 34, true);
                    }}
                  />
                </If>
                <If when={tour.page() === 'asr'}>
                  <DesktopNavPageProvider suppressBack>
                    <SettingsCompactPaneProvider value={true}>
                      <SettingsBasics
                        page="voice"
                        target="voice.sttProvider"
                        active={isOpen() && (tour.page() === 'asr')}
                        onBack={() => setTour('page', 'tour')}
                        onOpen={() => {}}
                        onConnect={() => {}}
                      />
                    </SettingsCompactPaneProvider>
                  </DesktopNavPageProvider>
                </If>
              </View>
            </View>
          </If>

          {/* Primary 5-Act Tour Views */}
          <If when={tour.page() === 'tour' || tour.page() === 'pair'}>
            {/* ============ ACT 0: WELCOME ============ */}
            <If when={tour.step() === 0}>
              <View
                testID="desktop-tour-act-welcome"
                style={{
                  flex: 1,
                  alignItems: 'center',
                  justifyContent: 'center',
                  gap: 16,
                  paddingBottom: 18,
                }}
              >
                <DesktopTourEmblem size={92} orbit assemble active={() => isOpen() && tour.step() === 0} />

                <DesktopTourRise delay={860} style={{ alignItems: 'center', gap: 8 }}>
                  <View
                    style={{
                      flexDirection: 'row',
                      alignItems: 'center',
                      justifyContent: 'center',
                      flexWrap: 'wrap',
                      gap: 8,
                    }}
                  >
                    {welcomeTitleParts().map((part, idx) => (
                      <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
                        <If when={idx > 0}>
                          <GCodeWordmark pixelWidth={68} />
                        </If>
                        <If when={Boolean(part.trim())}>
                          <Text
                            style={{
                              fontSize: 27,
                              fontWeight: '600',
                              color: tp().fg,
                              letterSpacing: -0.5,
                            }}
                          >
                            {part.trim()}
                          </Text>
                        </If>
                      </View>
                    ))}
                  </View>

                  <Text
                    style={{
                      fontSize: 13.5,
                      lineHeight: 21,
                      color: tp().fgMuted,
                      textAlign: 'center',
                      maxWidth: 390,
                    }}
                  >
                    {t('tour.models')} · {t('tour.capabilitiesHeading')} · {t('tour.connectHeading')}
                  </Text>
                </DesktopTourRise>

                <DesktopTourRise
                  delay={1080}
                  style={{
                    flexDirection: 'row',
                    alignItems: 'center',
                    justifyContent: 'center',
                    gap: 10,
                    marginTop: 6,
                  }}
                >
                  <DesktopTourPrimaryCta
                    testID="desktop-tour-start-setup"
                    label={t('tour.startSetup')}
                    trailingIcon="arrow-right"
                    large
                    onPress={() => moveStep(1)}
                  />
                  <DesktopTourGhostCta
                    testID="desktop-tour-skip-guide"
                    label={t('tour.skipGuide')}
                    bordered
                    onPress={dismissTour}
                  />
                </DesktopTourRise>
              </View>
            </If>

            {/* ============ ACT 1: MODELS ============ */}
            <If when={tour.step() === 1}>
              <If
                when={tour.awake()}
                else={
                  <View
                    testID="desktop-tour-act-models"
                    style={{
                      gap: 12,
                      flex: 1, justifyContent: 'center', paddingBottom: 10,
                    }}
                  >
                    <DesktopTourRise delay={0} style={{ gap: 3 }}>
                      <Text style={{ fontSize: 19, fontWeight: '600', color: tp().fg, letterSpacing: -0.35 }}>
                        {t('tour.modelsHeading')}
                      </Text>
                    </DesktopTourRise>
                    <DesktopTourRise delay={150} style={{ gap: 7, marginTop: 2 }}>
                        <Button
                          testID="desktop-tour-provider-catalog"
                          onPress={openProviderCatalog}
                        >
                          <Text style={{ fontSize: 11.5, color: tp().cyan }}>
                            {t('settings.page.providers.title')} →
                          </Text>
                        </Button>
                    </DesktopTourRise>
                  </View>
                }
              >
                {/* Act 1 Awake Celebration State */}
                <View
                  testID="desktop-tour-awake"
                  style={{ flex: 1, alignItems: 'center', justifyContent: 'center', gap: 16, paddingBottom: 16 }}
                >
                  <DesktopTourEmblem size={90} orbit pulse active={() => isOpen() && tour.awake()} />
                  <DesktopTourRise delay={120} style={{ alignItems: 'center', gap: 6 }}>
                    <Text style={{ fontSize: 22, fontWeight: '600', color: tp().fg, textAlign: 'center', letterSpacing: -0.4 }}>
                      {t('tour.awakeTitle')}
                    </Text>
                    <Text style={{ fontSize: 13, color: tp().fgMuted, textAlign: 'center', maxWidth: 380 }}>
                      {t('tour.credentialsLocalNote')}
                    </Text>
                  </DesktopTourRise>
                  <DesktopTourRise delay={220} style={{ flexDirection: 'row', alignItems: 'center', gap: 10 }}>
                    <DesktopTourGhostCta
                      label={t('tour.addAnotherProvider')}
                      bordered
                      onPress={openProviderCatalog}
                    />
                    <DesktopTourPrimaryCta
                      testID="desktop-tour-awake-next"
                      label={t('tour.nextStep')}
                      trailingIcon="arrow-right"
                      onPress={() => moveStep(2)}
                    />
                  </DesktopTourRise>
                </View>
              </If>
            </If>

            {/* ============ ACT 2: PLUGINS & CAPABILITIES ============ */}
            <If when={tour.step() === 2}>
              <View testID="desktop-tour-act-capabilities" style={{ gap: 10 }}>
                <DesktopTourRise delay={0} style={{ gap: 3 }}>
                  <Text style={{ fontSize: 19, fontWeight: '600', color: tp().fg, letterSpacing: -0.35 }}>
                    {t('tour.capabilitiesHeading')}
                  </Text>
                </DesktopTourRise>

                {/* Live Capabilities Theater */}
                <DesktopTourRise delay={40}>
                  <DesktopTourCapabilitiesTheater active={() => isOpen() && tour.step() === 2 && tour.page() === 'tour'} />
                </DesktopTourRise>

                {/* Local Capabilities 3-Column Liquid Glass Bento: Ego Lite, Cue, Voice */}
                <DesktopTourRise delay={130} style={{ gap: 6 }}>
                  <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between' }}>
                    <Text style={{ fontSize: 11.5, fontWeight: '600', color: tp().fgMuted }}>
                      {t('tour.capabilitiesHeading')}
                    </Text>
                    <Button
                      style={{ flexDirection: 'row', alignItems: 'center', gap: 4, paddingHorizontal: 7, paddingVertical: 2, borderRadius: 999 }}
                      hoverStyle={desktopGlassPillHoverStyle()}
                      onPress={() => { void loadCapabilitiesStatus(); }}
                    >
                      <DesktopSpringRefreshIcon spinning={() => tour.toolsLoading()} size={11} color={tp().fgMuted} />
                      <Text style={{ fontSize: 11, color: tp().fgMuted }}>{t('tour.toolRedetect')}</Text>
                    </Button>
                  </View>

                  <View style={{ flexDirection: 'row', gap: 9 }}>
                    {(
                      [
                        { id: 'ego-lite' as const, name: 'Ego Lite', icon: 'compass-3' as TourIconName, desc: 'tour.egoLiteDesc' as I18nKey, url: EGO_LITE_URL, accent: '#38bdf8' },
                        { id: 'cue' as const, name: 'Cue', icon: 'computer' as TourIconName, desc: 'tour.cueDesc' as I18nKey, url: CUE_URL, accent: '#c084fc' },
                      ] as const
                    ).map(tool => {
                      const status = () => tour.desktopTools()[tool.id];
                      const badgeText = () =>
                        status() === 'installed'
                          ? t('tour.saved')
                          : status() === 'missing'
                            ? t('tour.toolInstallGuide')
                            : t('tour.toolUnknown');
                      const badgeColor = () =>
                        status() === 'installed' ? tp().emerald : tp().fgSubtle;
                      return (
                        <View
                          style={{
                            ...desktopTourGlassCardStyle({
                              variant: 'clear',
                              radius: 15,
                              accent: status() === 'installed' ? 'emerald' : 'none',
                            }),
                            flex: 1,
                            minWidth: 0,
                            paddingHorizontal: 11,
                            paddingVertical: 10,
                            gap: 6,
                            justifyContent: 'space-between',
                          }}
                        >
                          <View style={{ gap: 4 }}>
                            <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', gap: 4 }}>
                              <View style={{ flexDirection: 'row', alignItems: 'center', gap: 6, minWidth: 0 }}>
                                <Icon name={tool.icon} size={13.5} color={tool.accent} />
                                <Text style={{ fontSize: 12.5, fontWeight: '600', color: tp().fg, numberOfLines: 1 }}>
                                  {tool.name}
                                </Text>
                              </View>
                              <Text style={{ fontSize: 10, fontWeight: '500', color: badgeColor(), flexShrink: 0 }}>
                                {badgeText()}
                              </Text>
                            </View>
                            <Text style={{ fontSize: 11, lineHeight: 15, color: tp().fgMuted, numberOfLines: 2, textOverflow: 'ellipsis' }}>
                              {t(tool.desc)}
                            </Text>
                          </View>
                          <Button style={{ alignSelf: 'flex-start' }} onPress={() => { void openUrl(tool.url).catch(() => {}); }}>
                            <Text style={{ fontSize: 10.5, color: tp().cyan }}>{t('tour.toolWebsite')} ↗</Text>
                          </Button>
                        </View>
                      );
                    })}

                    {/* Voice Card */}
                    <View
                      style={{
                        ...desktopTourGlassCardStyle({
                          variant: 'clear',
                          radius: 15,
                          accent: isVoiceConfigured() ? 'emerald' : 'none',
                        }),
                        flex: 1,
                        minWidth: 0,
                        paddingHorizontal: 11,
                        paddingVertical: 10,
                        gap: 6,
                        justifyContent: 'space-between',
                      }}
                    >
                      <View style={{ gap: 4 }}>
                        <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', gap: 4 }}>
                          <View style={{ flexDirection: 'row', alignItems: 'center', gap: 6, minWidth: 0 }}>
                            <Image src={doubaoIcon} accessible={false} style={{ width: 13.5, height: 13.5, objectFit: 'contain' }} />
                            <Text style={{ fontSize: 12.5, fontWeight: '600', color: tp().fg, numberOfLines: 1 }}>
                              {t('tour.voiceCardTitle')}
                            </Text>
                          </View>
                          <If when={isVoiceConfigured()}>
                            <Text style={{ fontSize: 10, fontWeight: '600', color: tp().emerald, flexShrink: 0 }}>
                              {t('tour.saved')}
                            </Text>
                          </If>
                        </View>
                        <Text style={{ fontSize: 11, lineHeight: 15, color: tp().fgMuted, numberOfLines: 2, textOverflow: 'ellipsis' }}>
                          {t('tour.voiceCardDesc')}
                        </Text>
                      </View>
                      <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', gap: 6 }}>
                        <Button onPress={() => { void openUrl(VOLCENGINE_SPEECH_CONSOLE_URL).catch(() => {}); }}>
                          <Text style={{ fontSize: 10.5, color: tp().cyan }}>{t('tour.voiceConsole')} ↗</Text>
                        </Button>
                        <Button
                          testID="desktop-tour-open-voice"
                          style={{
                            ...desktopTourGlassCapsuleStyle({ variant: 'clear' }),
                            paddingHorizontal: 8,
                            paddingVertical: 3,
                            ...desktopSpringTransition(),
                          }}
                          hoverStyle={
                            hasMacGlass()
                              ? { glassTintColor: tp().glassTintHover }
                              : desktopGlassPillHoverStyle({ prominent: true })
                          }
                          activeStyle={DESKTOP_GLASS_PILL_ACTIVE_STYLE}
                          onPress={() => setTour('page', 'voice')}
                        >
                          <Text style={{ fontSize: 10.5, fontWeight: '600', color: tp().fg }}>
                            {t('tour.voiceCardCta')}
                          </Text>
                        </Button>
                      </View>
                    </View>
                  </View>
                </DesktopTourRise>
              </View>
            </If>

            {/* ============ ACT 3: CONNECT ANYWHERE ============ */}
            <If when={tour.step() === 3}>
              <View
                testID="desktop-tour-act-connect"
                style={{
                  gap: 12,
                  ...(tour.page() === 'pair' ? {} : { flex: 1, justifyContent: 'center', paddingBottom: 10 }),
                }}
              >
                <DesktopTourRise delay={0} style={{ gap: 3 }}>
                  <Text style={{ fontSize: 19, fontWeight: '600', color: tp().fg, letterSpacing: -0.35 }}>
                    {t(tour.pairedDevice() ? 'tour.connectHeadingLinked' : 'tour.connectHeading')}
                  </Text>
                  <Text style={{ fontSize: 12.5, lineHeight: 18, color: tp().fgMuted }}>
                    {tour.pairedDevice() ? t('tour.connectSubtitleLinked') : t('tour.pairDialogSubtitle')}
                  </Text>
                </DesktopTourRise>

                <If
                  when={tour.page() === 'pair'}
                  else={
                    <>
                      <DesktopTourRise delay={50}>
                        <DesktopTourConnectTopology
                          active={() => isOpen() && tour.step() === 3 && tour.page() === 'tour'}
                          pairedDevice={() => tour.pairedDevice()}
                          onOpenPairing={() => setTour('page', 'pair')}
                        />
                      </DesktopTourRise>

                      {/* Unified 3-Column Liquid Glass Security Strip (replaces 3 boxed tiles) */}
                      <DesktopTourRise
                        delay={110}
                        style={{
                          ...desktopTourGlassCardStyle({ variant: 'regular', radius: 16 }),
                          backgroundColor: tp().connectPanel,
                          backgroundImage: tp().cardSheen,
                          flexDirection: 'row',
                          alignItems: 'stretch',
                          paddingVertical: 11,
                          paddingHorizontal: 4,
                        }}
                      >
                        {(
                          [
                            { icon: 'shield-check' as TourIconName, title: 'tour.connectPillarE2eeTitle' as I18nKey, desc: 'tour.connectPillarE2eeDesc' as I18nKey, color: tp().emerald },
                            { icon: 'lock' as TourIconName, title: 'tour.connectPillarNoAccountTitle' as I18nKey, desc: 'tour.connectPillarNoAccountDesc' as I18nKey, color: tp().cyan },
                            { icon: 'refresh' as TourIconName, title: 'tour.connectPillarSyncTitle' as I18nKey, desc: 'tour.connectPillarSyncDesc' as I18nKey, color: tp().indigo },
                          ] as const
                        ).map((pillar, idx) => (
                          <View
                            style={{
                              flex: 1,
                              minWidth: 0,
                              paddingHorizontal: 12,
                              gap: 4,
                              ...(idx > 0
                                ? {
                                    borderLeftWidth: 0.5,
                                    borderLeftColor: desktopGlassDividerColor(),
                                  }
                                : {}),
                            }}
                          >
                            <View style={{ flexDirection: 'row', alignItems: 'center', gap: 5 }}>
                              <Icon name={pillar.icon} size={13} color={pillar.color} />
                              <Text style={{ fontSize: 12, fontWeight: '600', color: tp().fg, numberOfLines: 1 }}>
                                {t(pillar.title)}
                              </Text>
                            </View>
                            <Text style={{ fontSize: 11, lineHeight: 15.5, color: tp().fgMuted }}>
                              {t(pillar.desc)}
                            </Text>
                          </View>
                        ))}
                      </DesktopTourRise>
                    </>
                  }
                >
                  <DesktopTourPairingPanel
                    active={() => isOpen() && tour.step() === 3 && tour.page() === 'pair'}
                    pairedDevice={() => tour.pairedDevice()}
                    onPaired={name => {
                      setTour({ pairedDevice: name, page: 'tour' });
                      stage.fx.burst(0.5, 0.42, 48, true);
                    }}
                  />
                </If>
              </View>
            </If>

            {/* ============ ACT 4: READY ============ */}
            <If when={tour.step() === 4}>
              <View
                testID="desktop-tour-act-ready"
                style={{ flex: 1, alignItems: 'center', justifyContent: 'center', gap: 12, paddingVertical: 4 }}
              >
                <DesktopTourEmblem size={74} orbit active={() => isOpen() && tour.step() === 4} />

                <DesktopTourRise delay={70} style={{ alignItems: 'center', gap: 4 }}>
                  <Text style={{ fontSize: 23, fontWeight: '600', color: tp().fg, letterSpacing: -0.45 }}>
                    {t('tour.readyHeading')}
                  </Text>
                  <Text style={{ fontSize: 12.5, color: tp().fgMuted, textAlign: 'center', maxWidth: 400 }}>
                    {t('tour.readySubtitle')}
                  </Text>
                </DesktopTourRise>

                {/* Honest Summary Liquid Glass Pills */}
                <If when={summaryItems().length > 0}>
                  <DesktopTourRise
                    delay={120}
                    style={{ flexDirection: 'row', flexWrap: 'wrap', justifyContent: 'center', gap: 6 }}
                  >
                    {summaryItems().map(item => (
                      <View
                        style={{
                          ...desktopTourGlassCapsuleStyle({ variant: 'clear', tint: tp().glassTintEmerald }),
                          flexDirection: 'row',
                          alignItems: 'center',
                          gap: 4,
                          paddingHorizontal: 10,
                          paddingVertical: 3.5,
                        }}
                      >
                        <Icon name="check" size={11} color={tp().emerald} />
                        <Text style={{ fontSize: 11.5, fontWeight: '600', color: tp().fg }}>
                          {item.label}
                        </Text>
                      </View>
                    ))}
                  </DesktopTourRise>
                </If>

                {/* 2×2 Liquid Glass Starter Suggestions */}
                <DesktopTourRise delay={170} style={{ width: '100%', maxWidth: 590, gap: 7, marginTop: 2 }}>
                  <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between' }}>
                    <Text style={{ fontSize: 11.5, fontWeight: '600', color: tp().fgMuted }}>
                      {t('tour.readySuggestions')}
                    </Text>
                    <Text style={{ fontSize: 11, color: tp().fgSubtle }}>
                      {t('tour.readySuggestionsHint')}
                    </Text>
                  </View>

                  <View style={{ gap: 8 }}>
                    {[0, 2].map(rowStart => (
                      <View style={{ flexDirection: 'row', gap: 8 }}>
                        {READY_SUGGESTIONS.slice(rowStart, rowStart + 2).map(sug => (
                          <Button
                            testID={`desktop-tour-ready-suggestion-${sug.id}`}
                            style={{
                              ...desktopTourGlassCardStyle({ variant: 'clear', radius: 14 }),
                              flex: 1,
                              minWidth: 0,
                              paddingHorizontal: 11,
                              paddingVertical: 9.5,
                              flexDirection: 'row',
                              alignItems: 'center',
                              gap: 9,
                              ...desktopSpringTransition(),
                            }}
                            hoverStyle={desktopTourGlassCardHoverStyle(false)}
                            activeStyle={{ transform: [{ scale: 0.98 }] }}
                            onPress={() => finishAndStartChat(t(sug.prompt))}
                          >
                            <View
                              style={{
                                width: 28,
                                height: 28,
                                borderRadius: 9,
                                backgroundColor: desktopGlassInsetFill(),
                                alignItems: 'center',
                                justifyContent: 'center',
                                flexShrink: 0,
                              }}
                            >
                              <Icon name={sug.icon} size={14} color={sug.accent} />
                            </View>
                            <View style={{ flex: 1, minWidth: 0, gap: 1.5 }}>
                              <Text style={{ fontSize: 12, fontWeight: '600', color: tp().fg, numberOfLines: 1, textOverflow: 'ellipsis' }}>
                                {t(sug.label)}
                              </Text>
                              <Text style={{ fontSize: 10.5, color: tp().fgMuted, numberOfLines: 1, textOverflow: 'ellipsis' }}>
                                {t(sug.desc)}
                              </Text>
                            </View>
                            <Icon name="arrow-right-s" size={14} color={tp().fgSubtle} />
                          </Button>
                        ))}
                      </View>
                    ))}
                  </View>
                </DesktopTourRise>

                <DesktopTourRise delay={230} style={{ marginTop: 4 }}>
                  <DesktopTourPrimaryCta
                    testID="desktop-tour-ready-start-chat"
                    label={t('tour.readyStartChat')}
                    icon="chat-new"
                    large
                    onPress={() => finishAndStartChat()}
                  />
                </DesktopTourRise>
              </View>
            </If>
          </If>

          {/* Error Banner */}
          <If when={Boolean(tour.error())}>
            <View
              style={{
                marginTop: 12,
                paddingHorizontal: 13,
                paddingVertical: 9,
                borderRadius: 12,
                backgroundColor: tp().dark ? 'rgba(251, 113, 133, 0.14)' : 'rgba(225, 29, 72, 0.08)',
                borderWidth: 0.5,
                borderColor: tp().dark ? 'rgba(251, 113, 133, 0.34)' : 'rgba(225, 29, 72, 0.24)',
              }}
            >
              <Text style={{ fontSize: 12, color: tp().rose }}>{tour.error()}</Text>
            </View>
          </If>
        </Scroll>

        {/* Open Floating Bottom Action Bar (no heavy hairline cut across the glass stage) */}
        <If when={tour.step() > 0 || tour.page() !== 'tour'}>
          <View
            style={{
              position: 'relative',
              zIndex: 10,
              flexDirection: 'row',
              alignItems: 'center',
              justifyContent: 'space-between',
              paddingHorizontal: 26,
              paddingTop: 8,
              paddingBottom: 16,
              gap: 12,
            }}
          >
            {/* Left: Native Liquid Glass Back Pill + Subtle Trust/Docs Note */}
            <View style={{ flexDirection: 'row', alignItems: 'center', gap: 10, flex: 1, minWidth: 0 }}>
              <DesktopTourGhostCta
                testID="desktop-tour-back"
                label={t('onboarding.common.actions.back')}
                icon="arrow-left-s"
                bordered
                disabled={tour.busy()}
                onPress={() => {
                  if (tour.page() === 'providers' && tour.createProvider()) {
                    setTour('createProvider', false);
                  } else if (tour.page() !== 'tour') {
                    setTour({ page: 'tour', error: '' });
                  } else if (tour.step() > 0) {
                    moveStep((tour.step() - 1) as DesktopSetupTourStep);
                  }
                }}
              />
              <If when={tour.step() === 1 && tour.page() === 'tour' && !tour.awake()}>
                <View style={{ flexDirection: 'row', alignItems: 'center', gap: 5, flex: 1, minWidth: 0 }}>
                  <Icon name="shield-check" size={12.5} color={tp().fgSubtle} />
                  <Text style={{ fontSize: 11, color: tp().fgSubtle, numberOfLines: 1, textOverflow: 'ellipsis' }}>
                    {t('tour.credentialsLocalNote')}
                  </Text>
                </View>
              </If>
              <If when={tour.step() === 2 && tour.page() === 'tour'}>
                <View style={{ flexDirection: 'row', alignItems: 'center', gap: 5, flex: 1, minWidth: 0 }}>
                  <Icon name="check" size={12.5} color={tp().fgSubtle} />
                  <Text style={{ fontSize: 11, color: tp().fgSubtle, numberOfLines: 1, textOverflow: 'ellipsis' }}>
                    {t('tour.capabilitiesFooterNote')}
                  </Text>
                </View>
              </If>
              <If when={tour.step() === 3}>
                <Button onPress={() => { void openUrl(RELAY_DOCS_URL).catch(() => {}); }}>
                  <Text style={{ fontSize: 11, color: tp().cyan }}>
                    {t('tour.connectRelayDocs')} ↗
                  </Text>
                </Button>
              </If>
            </View>

            {/* Right: Crisp Primary / Skip Action (zero duplicate skip buttons) */}
            <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8, flexShrink: 0 }}>
              <If when={!(tour.step() === 3 && tour.page() === 'tour' && !tour.pairedDevice())}>
                <DesktopTourGhostCta
                  testID="desktop-tour-later"
                  label={t('tour.later')}
                  disabled={tour.busy()}
                  onPress={dismissTour}
                />
              </If>

              <If when={tour.step() === 3 && tour.page() === 'tour'}>
                <If when={!tour.pairedDevice()}>
                  <DesktopTourGhostCta
                    testID="desktop-tour-connect-skip"
                    label={t('tour.connectSkip')}
                    onPress={() => moveStep(4)}
                  />
                </If>
                <DesktopTourPrimaryCta
                  testID="desktop-tour-connect-primary"
                  label={t(tour.pairedDevice() ? 'tour.nextStep' : 'tour.connectPairButton')}
                  trailingIcon={tour.pairedDevice() ? 'arrow-right' : undefined}
                  onPress={() => {
                    if (tour.pairedDevice()) moveStep(4);
                    else setTour('page', 'pair');
                  }}
                />
              </If>

              <If
                when={
                  (tour.step() === 1 && tour.page() === 'tour' && !tour.awake()) ||
                  (tour.step() === 2 && tour.page() === 'tour')
                }
              >
                <DesktopTourPrimaryCta
                  testID="desktop-tour-continue"
                  label={t(tour.step() === 1 ? 'tour.nextStep' : 'tour.continue')}
                  busy={tour.busy()}
                  onPress={() => { void handleProceed(); }}
                />
              </If>
            </View>
          </View>
        </If>
    </View>
  );
}
