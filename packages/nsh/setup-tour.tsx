import { cleanup, computed, effect, Image, lifecycle, Scroll, Text, untracked, View, type JSX } from 'nsh';
import { Button } from 'nsh/base';
import type { I18nKey } from './shared/lib/i18n/messages/en';
import doubao from './assets/model-icons/doubao.svg';
import { t } from './i18n';
import { createStore } from './kit';
import { NavPage } from './navigation-page';
import { SettingsGroup, SettingsRow, settingsAction, settingsCanvasStyle, settingsPageContent, settingsPalette } from './settings-controls';
import { createSetupTour, setupTourSteps, type SetupTourController, type SetupTourSnapshot, type SetupTourStep } from './setup-tour-core';
import type { SetupTourLane } from './setup-tour-operation';
import { app, captureHostOperation } from './state';

export type SetupTourDetail = { kind: 'provider' } | { kind: 'voice'; section: 'asr' | 'doubao' };
const stepKeys: Record<SetupTourStep, I18nKey> = { models: 'tour.models', voice: 'tour.voice' };

/** Capture once at route/controller construction, never at press/retry time. */
export function createNativeSetupTour(input: { directory?: string; step?: SetupTourStep; onMove?: (step: SetupTourStep) => void; onClose?: () => void; operation?: ReturnType<typeof captureHostOperation> }) {
  const conn = app.connection(), hostID = conn?.id, origin = conn?.url, authorizationID = conn?.authorizationID;
  let retiredIdentity = false;
  const identityCurrent = () => { if (hostID !== app.connection()?.id || origin !== app.connection()?.url || authorizationID !== app.connection()?.authorizationID) retiredIdentity = true; return !retiredIdentity; };
  const operation = input.operation ?? captureHostOperation();
  const tour = createSetupTour({ ...input, send: operation.request, displayCurrent: identityCurrent, current: () => identityCurrent() && operation.current() });
  return {
    ...tour,
    async replaceLane(next: ReturnType<typeof captureHostOperation> | SetupTourLane) {
      if (!identityCurrent()) { tour.dispose(); return false; }
      if (!next.current()) return false;
      await tour.replaceLane({ send: 'request' in next ? next.request : next.send, current: () => identityCurrent() && next.current() });
      return tour.current();
    },
  };
}

/** Owns one native NavPage, not a NavStack or a WebView. Main keeps the controller
 * across pushed settings pages and supplies real top-route activity. */
export function NativeSetupTourPage(props: { controller: SetupTourController; active: boolean; onOpenDetail: (detail: SetupTourDetail) => void; onOpenReadmeLink: (url: string) => Promise<void> }) {
  const [ui, setUi] = createStore({ state: props.controller.snapshot() as SetupTourSnapshot });
  const selectedStep = computed(() => ui.state().step), writing = computed(() => ui.state().busy);
  const unsubscribe = props.controller.subscribe(value => setUi('state', value));
  cleanup(() => { unsubscribe(); props.controller.activate(false); });
  const active = () => props.active && lifecycle() === 'active' && props.controller.current(), blocked = () => !active() || ui.state().busy;
  effect(() => { const visible = active(); selectedStep(); const busy = writing(); untracked(() => { props.controller.activate(visible); if (visible && !busy) void props.controller.refresh(); }); });
  const detail = (value: SetupTourDetail) => { if (!blocked()) { props.onOpenDetail(value); } };
  const voiceGroup = (label: string, description: string, testID: string, cta: string, section: 'asr' | 'doubao', rowContent: JSX.Element, opts?: { rowDescription?: string; extraDisabled?: boolean }) => (
    <SettingsGroup label={label} description={description}>
      <SettingsRow layout="stacked" description={opts?.rowDescription}>{rowContent}</SettingsRow>
      <SettingsRow separated><Button testID={testID} class={settingsAction} disabled={blocked() || !!opts?.extraDisabled} onPress={() => detail({ kind: 'voice', section })}><Text class="text-foreground">{cta}</Text></Button></SettingsRow>
    </SettingsGroup>
  );

  return <NavPage testID="setup-tour-page" title={t('tour.title')} headerBackTitle="" overlayContent class="flex-1" style={settingsCanvasStyle()} fadeColor={settingsPalette().canvas} popOnBack={!ui.state().busy} onDismiss={() => props.controller.dismissNavigation()}>
    <Scroll class="flex-1" contentStyle={settingsPageContent()}>
      <Text class="text-sm text-muted-foreground">{t('tour.models')} · {t('tour.voice')}</Text>
      <View class="flex-row flex-wrap gap-2"><Each of={setupTourSteps}>{step => <Button testID={`setup-tour-step-${step()}`} class={settingsAction + ' selected:bg-accent'} selected={ui.state().step === step()} disabled={blocked()} accessibilityLabel={t(stepKeys[step()])} onPress={() => props.controller.move(step())}><Text class="text-foreground">{setupTourSteps.indexOf(step()) + 1} · {t(stepKeys[step()])}</Text></Button>}</Each></View>
      <If when={!!ui.state().error}><View class="gap-2">
        <Text testID="setup-tour-error" class="text-sm text-destructive">{t(ui.state().error ?? 'tour.operationFailed')}</Text>
        <Button testID="setup-tour-retry" class={settingsAction} disabled={blocked()} onPress={() => { if (ui.state().step === 'models') void props.controller.proceed(); else void props.controller.refresh(); }}><Text class="text-foreground">{t('contextPanel.preview.actions.retry')}</Text></Button>
      </View></If>
      <If when={ui.state().step === 'models'}>
        <SettingsGroup label={t('tour.models')}>
          <SettingsRow separated>
            <Button testID="setup-tour-other-provider" class={settingsAction} disabled={blocked()} onPress={() => detail({ kind: 'provider' })}><Text class="text-foreground">{t('settings.providers.custom.title')}</Text></Button>
          </SettingsRow>
        </SettingsGroup>
      </If>
      <If when={ui.state().step === 'voice'}>
        <Text class="text-base text-foreground">{t('tour.voiceHeading')}</Text><Text class="text-sm text-muted-foreground">{t('tour.voiceIntro')}</Text>
        {voiceGroup(t('settings.voice.page.section.speechRecognition'), t('tour.dictationDescription'), 'setup-tour-asr', t('tour.configureInput'), 'asr', <View class="flex-row flex-wrap items-center gap-2"><Image src={doubao} style={{ width: 20, height: 20 }} /><Text class="text-sm text-foreground">{t('settings.voice.volcengine.name')}</Text><Text class="text-sm text-muted-foreground">{t('settings.voice.page.provider.local')} · {t('settings.voice.page.provider.server')}</Text></View>)}
        {voiceGroup(t('settings.voice.volcengine.name'), t('tour.voiceQuota'), 'setup-tour-doubao', t('tour.configureVoice'), 'doubao', <View class="flex-row items-center gap-2"><Image src={doubao} style={{ width: 28, height: 28 }} /><Text class="text-xs text-muted-foreground">{t('tour.recommended')}</Text></View>, { rowDescription: t('tour.voiceAllowance'), extraDisabled: !ui.state().speech })}
      </If>
    </Scroll>
    <View class="flex-row flex-wrap justify-end gap-2 p-4" style={{ glassEffect: 'regular' }}>
      <Button testID="setup-tour-later" class={settingsAction} disabled={blocked()} onPress={() => props.controller.later()}><Text class="text-foreground">{t('tour.later')}</Text></Button>
      <Button testID="setup-tour-continue" class={settingsAction} disabled={blocked()} onPress={() => { void props.controller.proceed(); }}><Text class="text-foreground">{t(ui.state().step === 'voice' ? 'tour.finish' : 'tour.continue')}</Text></Button>
    </View>
  </NavPage>;
}
