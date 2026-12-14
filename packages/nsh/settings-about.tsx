import { cleanup, effect, lifecycle, openUrl, platform, Scroll, Text, untracked, View, type ScrollRef } from 'nsh';
import { Button } from 'nsh/base';
import { settingsPalette } from './settings-controls';
import { GCodeMark } from './branding';
import { Icon } from './Icon';
import { t } from './i18n';
import { bindRawRequest, native } from './runtime';
import { app, clearHistoryCache } from './state';
import { confirmSettingsAction, createStore, SettingsErrorToast, SettingsGroup, SettingsRow, SettingsToggleRow, SettingsValue, settingsPageContent, settingsPageLifetime, settingsPullToRefresh, type SettingsOperation } from './settings-controls';
import { SettingsTarget } from './settings-target';
import { androidNavigationHeaderTopInset } from './navigation-inset';
import { createSettingsTargetNavigation } from './settings-search-core';
import { aboutReadResponse, createSettingsAbout, type AboutDependencies, type AboutState } from './settings-about-core';
import { aboutDiagnosticsCall } from './settings-about-diagnostics';
import { createSettingsClientUpdate } from './settings-client-update';
import { AboutAction } from './settings-about-update-view';
import { NativeToast, type ToastMessage } from './error-notice';
import { runningPackage, shellInfo } from 'nsh/updater';

const githubUrl = 'https://github.com/example/gcode';
const RESOURCE_KEYS = ['client', 'host', 'diagnostics'] as const;

/** Main owns route registration. No request, event or timer is added to the root. */
export function SettingsAbout(props: { target?: string; active?: boolean; dependencies?: Omit<AboutDependencies, 'changed'> }) {
  const runningClient = props.dependencies ? null : runningPackage() ?? shellInfo();
  const pageCurrent = () => props.active !== false && lifecycle() === 'active';
  const showHost = () => platform?.desktop !== true || (props.dependencies?.hostID ?? app.connection()?.id) !== 'local';
  const lifetime = settingsPageLifetime(pageCurrent);
  let authority: object | null = null, scroll!: ScrollRef;

  const dependencies = (op: SettingsOperation | null): AboutDependencies => {
    const tok = {}; authority = tok;
    const send = bindRawRequest(op?.scope ?? null), current = () => authority === tok && op?.current() === true, deviceCurrent = () => authority === tok && pageCurrent();
    const fenced = async <T,>(guard: () => boolean, fn: () => Promise<T>): Promise<T> => { if (!guard()) throw new Error('settings_operation_stale'); const r = await fn(); if (!guard()) throw new Error('settings_operation_stale'); return r; };
    return { current, deviceCurrent, hostID: op?.scope?.hostID ?? null, read: async p => aboutReadResponse(await fenced(current, () => send(p))), call: (n, b) => aboutDiagnosticsCall((m, i) => fenced(m === 'native.diagnostics.export' ? current : deviceCurrent, () => native(m, i)), n, b) };
  };

  const navigation = createSettingsTargetNavigation(() => scroll, lifetime.current, undefined, androidNavigationHeaderTopInset);
  const controller = createSettingsAbout({ ...(props.dependencies ?? dependencies(lifetime.operation())), changed: next => setS('about', next) });
  const [s, setS] = createStore({ about: controller.state() as AboutState, toast: null as ToastMessage | null, cacheBusy: false });
  const client = createSettingsClientUpdate(pageCurrent, msg => setS('toast', msg), !!props.dependencies, true);
  const ClientDialog = client.dialog;
  cleanup(() => controller.dispose());

  let assigned = lifetime.operation(), loaded = false;
  effect(() => {
    const active = pageCurrent(), op = active && lifetime.current() ? lifetime.operation() : null;
    untracked(() => {
      if (!props.dependencies && assigned !== op) { assigned = op; loaded = false; controller.replaceLane({ ...dependencies(op), changed: next => setS('about', next) }); }
      if (!active) { loaded = false; return; }
      if (!loaded) { loaded = true; void controller.refresh(); }
    });
  });

  const unknown = () => t('settings.gcode.about.state.unknown');
  const fmtVer = (v?: { version?: string | null; build?: string | number | null } | null) => v?.version ? (v.build ? `${v.version} (${v.build})` : v.version) : null;
  const clientLabel = () => fmtVer(runningClient) ?? fmtVer(s.about().client.value) ?? unknown();
  const failedVersion = () => RESOURCE_KEYS.some(k => s.about()[k].status === 'failed'), refreshing = () => RESOURCE_KEYS.some(k => s.about()[k].refreshing);
  const hostVersion = () => s.about().host.value?.version ?? unknown();
  const openAboutLink = async (url: string) => { if (!pageCurrent()) return; try { if ((await openUrl(url)).opened || !pageCurrent()) return; } catch { if (!pageCurrent()) return; } lifetime.error.set(t('settings.view.unavailable.description')); };
  const requestCacheClear = async () => {
    if (!pageCurrent() || s.cacheBusy()) return;
    const confirmed = await confirmSettingsAction({
      title: t('settings.gcode.visual.transcriptCache.dialog.title'),
      description: t('settings.gcode.visual.transcriptCache.dialog.description'),
      confirmLabel: t('settings.gcode.visual.transcriptCache.action'),
      confirmId: 'clear',
      current: pageCurrent,
    });
    if (!confirmed || !pageCurrent()) return;
    setS('cacheBusy', true);
    try {
      await clearHistoryCache();
      if (pageCurrent()) setS('toast', { kind: 'success', title: t('filesView.editor.saved') });
    } catch {
      if (pageCurrent()) setS('toast', { kind: 'error', title: t('settings.gcode.visual.transcriptCache.toast.failed') });
    } finally {
      setS('cacheBusy', false);
    }
  };

  return <View class="flex-1"><Scroll testID="about-scroll" ref={scroll} onScroll={navigation.onScroll} class="flex-1" contentStyle={settingsPageContent()} onScrollDragEnd={settingsPullToRefresh(() => { if (props.active !== false && !refreshing()) void controller.refresh(); })}>
    <View class="items-center gap-4"><GCodeMark pixelSize={72} decorative testID="about-brand-mark" /><Text testID="about-brand-name" class="text-base font-semibold" style={{ color: settingsPalette().label }}>GCode</Text></View>
    <SettingsGroup testID="about-versions">
      <SettingsRow label={t('settings.gcode.about.field.clientVersion')} testID="about-client-version-row"><View testID="about-client-version" class="shrink min-w-0"><SettingsValue numeric>{clientLabel()}</SettingsValue></View></SettingsRow>
      <If when={showHost()}><SettingsRow label={t('settings.gcode.about.field.instanceGCodeVersion')} separated>
        <View class="flex-row items-center justify-end gap-2 min-w-0">
          <View testID="about-host-version" class="relative shrink min-w-0">
            <SettingsValue numeric>{hostVersion()}</SettingsValue>
          </View>
        </View>
      </SettingsRow></If>
      <SettingsRow separated layout="stacked"><View class="flex-row flex-wrap items-center justify-end gap-2">
        <SettingsTarget id="about.feedback" target={props.target} onReveal={navigation.reveal}><AboutAction testID="about-feedback" label={t('settings.gcode.about.actions.submitFeedback')} icon="question" onPress={() => { void openAboutLink(`${githubUrl}/issues/new`); }} /></SettingsTarget>
        <SettingsTarget id="about.check-updates" target={props.target} onReveal={navigation.reveal}><AboutAction testID={client.offer() ? 'about-client-apply' : 'about-client-check'} label={client.actionLabel()} active={pageCurrent()} icon={client.busy() ? 'loader' : client.phase() === 'ready' ? 'refresh' : client.offer() ? 'download' : 'refresh'} disabled={client.phase() === 'checking' || client.phase() === 'restarting' || !pageCurrent()} onPress={() => { void client.pressUpdate(); }} /></SettingsTarget>
      </View></SettingsRow>
      <If when={client.showUnsupported()}><SettingsRow separated layout="stacked"><Text testID="about-client-unsupported" class="text-sm" style={{ color: settingsPalette().secondaryLabel }}>{t('settings.nsh.about.clientUnsupported')}</Text></SettingsRow></If>
      <If when={client.phase() === 'ready' || client.phase() === 'restarting' || client.phase() === 'checkFailed'}><SettingsRow separated layout="stacked"><Text class="text-sm" style={{ color: settingsPalette().secondaryLabel }}>{client.status()}</Text></SettingsRow></If>
      <SettingsTarget id="about.beta-updates" target={props.target} onReveal={navigation.reveal}><SettingsToggleRow testID="about-beta-toggle" label={t('settings.gcode.about.betaUpdates.label')} description={t('settings.gcode.about.betaUpdates.description')} separated checked={client.channel() === 'beta'} disabled={!client.channel() || client.busy() || client.phase() === 'ready' || !pageCurrent()} onChange={e => { void client.changeChannel(e); }} /></SettingsTarget>
      <SettingsTarget id="about.diagnostics" target={props.target} onReveal={navigation.reveal}>
        <If when={!!s.about().diagnostics.value} else={() => <SettingsRow separated label={t('settings.gcode.about.diagnostics.label')}><SettingsValue>{unknown()}</SettingsValue></SettingsRow>}>
          <SettingsToggleRow testID="about-diagnostics-toggle" label={t('settings.gcode.about.diagnostics.label')} separated checked={s.about().diagnostics.value?.enabled === true} disabled={s.about().diagnostics.refreshing || s.about().diagnosticsBusy || s.about().exporting || !pageCurrent()} onChange={e => { void controller.setDiagnostics(e); }} />
        </If>
      </SettingsTarget>
      <If when={s.about().diagnostics.value?.enabled === true || props.target === 'about.export-diagnostics'}>
        <SettingsTarget id="about.export-diagnostics" target={props.target} onReveal={navigation.reveal}>
          <SettingsRow label={t('settings.gcode.about.diagnostics.export')} separated><AboutAction testID="about-export" label={t(s.about().exporting ? 'settings.gcode.about.diagnostics.exporting' : 'settings.gcode.about.diagnostics.export')} disabled={s.about().exporting || s.about().diagnosticsBusy || s.about().diagnostics.value?.enabled !== true || !(props.dependencies?.hostID ?? app.connection()?.id) || !pageCurrent()} onPress={() => { void controller.exportDiagnostics(); }} /></SettingsRow>
        </SettingsTarget>
      </If>
      <If when={s.about().exportOutcome === 'shared'}><SettingsRow separated layout="stacked"><Text testID="about-export-success" class="text-sm" style={{ color: settingsPalette().secondaryLabel }}>{t(s.about().exportEventCount === 0 ? 'settings.gcode.about.diagnostics.toast.empty' : 'settings.gcode.about.diagnostics.toast.exported')}</Text></SettingsRow></If>
      <SettingsTarget id="about.clear-cache" target={props.target} onReveal={navigation.reveal}>
        <SettingsRow separated label={t('settings.gcode.visual.transcriptCache.label')}>
          <AboutAction testID="about-clear-cache" label={t('settings.gcode.visual.transcriptCache.action')} disabled={s.cacheBusy() || !pageCurrent()} onPress={() => { void requestCacheClear(); }} />
        </SettingsRow>
      </SettingsTarget>
    </SettingsGroup>
    <View class="items-center gap-3">
      <Button class={platform?.desktop === true ? 'h-8 px-2.5 rounded-md flex-row items-center justify-center gap-1.5' : 'min-h-9 flex-row items-center justify-center gap-1.5'} hoverStyle={{ backgroundColor: settingsPalette().rowHover }} onPress={() => { void openAboutLink(githubUrl); }}><Icon name="github-fill" size={20} color={settingsPalette().label} /><Text style={{ color: settingsPalette().secondaryLabel }}>GitHub</Text></Button>
      <Text class="text-sm text-center" style={{ color: settingsPalette().secondaryLabel }}>{t('aboutDialog.footerNote')}</Text>
    </View>
  </Scroll>
    <SettingsErrorToast testID={s.about().exportOutcome === 'failed' ? 'about-export-error' : 'about-error'} title={s.about().exportOutcome === 'failed' ? t('settings.gcode.about.diagnostics.toast.failed') : s.about().diagnosticsFailed ? t('settings.nsh.about.preferenceFailed') : lifetime.error() || (failedVersion() ? t('settings.nsh.about.versionFailed') : null)} />
    <ClientDialog />
    <NativeToast testID="about-toast" message={s.toast()} active={pageCurrent()} />
  </View>;
}
