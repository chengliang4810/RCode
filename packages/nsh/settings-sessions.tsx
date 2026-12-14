import { cleanup, effect, lifecycle, locale, Text, untracked, View, type ViewRef } from 'nsh';
import { Button } from 'nsh/base';
import { showNativeConfirm } from './confirm-dialog';
import { language, t } from './i18n';
import type { I18nKey } from './shared/lib/i18n/messages/en';
import { NativeToast, type ToastMessage } from './error-notice';
import { nativeAppearance, nativeChatTextStyle } from './appearance';
import { native } from './runtime';
import { createStore, SettingsField, SettingsGroup, SettingsRow, SettingsSelect, settingsAction, type SettingsOperation } from './settings-controls';
import { createSettingsSessions, type NativePasskeyRegistration, type SessionsState } from './settings-sessions-core';
import { SettingsTarget } from './settings-target';
import { passkeyManagementLabels } from './settings-passkey-native';

export function SettingsSessions(props: { operation: () => SettingsOperation | null; active: () => boolean; target?: string; onReveal?: (node: ViewRef) => void; passkeys?: NativePasskeyRegistration }) {
  const [s, setS] = createStore({ snapshot: { browsers: null, passkeys: null, enabled: null, registering: false } as SessionsState, busy: '', failure: null as ToastMessage | null, passkeysFailed: false });
  const fail = (key: I18nKey) => setS('failure', { kind: 'error', title: t(key) });
  let viewGeneration = 0, busyFlight: object | null = null;
  const current = () => props.active() && lifecycle() === 'active' && props.operation()?.current() === true;
  const timestamp = (v: number | null) => {
    if (!v || !Number.isFinite(v)) return t('settings.gcode.passkeys.time.neverUsed');
    const pref = nativeAppearance.current()?.timeFormatPreference;
    return new Intl.DateTimeFormat(language() === 'system' ? locale() : language(), { dateStyle: 'medium', timeStyle: 'short', hour12: pref === '12h' ? true : pref === '24h' ? false : undefined }).format(v);
  };
  const bridge: NativePasskeyRegistration = props.passkeys ?? {
    authorizeManagement: async () => { await native('passkey.authorizeManagement', { expectedHost: props.operation()?.scope, labels: passkeyManagementLabels(t) }); },
    register: async input => { const r = await native('passkey.register', { ...input, expectedHost: props.operation()?.scope }); if (!r || typeof r !== 'object' || Array.isArray(r)) throw new Error('passkey-response-invalid'); return r as Record<string, unknown>; },
    cancel: async ceremonyID => { await native('passkey.cancel', { ceremonyID }); },
    authReset: async () => { await native('passkey.authReset', { expectedHost: props.operation()?.scope }); },
  };
  const owner = createSettingsSessions({ current, capture: props.operation, native: bridge, send: (p, m, b) => { const op = props.operation(); return op?.current() ? op.request(p, m, b) : Promise.reject(new Error('settings_operation_stale')); }, changed: val => setS('snapshot', val) });

  async function run(resource: string, work: () => Promise<unknown>, failed: I18nKey) {
    if (!current() || s.busy()) return;
    const ticket = viewGeneration, flight = {}; busyFlight = flight;
    setS({ busy: resource, failure: null });
    try { await work(); } catch { if (busyFlight === flight && ticket === viewGeneration && current()) fail(failed); }
    finally { if (busyFlight === flight && ticket === viewGeneration) { busyFlight = null; setS('busy', ''); } }
  }
  async function cancelRegistration() {
    const ticket = viewGeneration; busyFlight = null; setS('busy', '');
    try { await owner.cancel(); } catch { if (ticket === viewGeneration && current()) fail('settings.gcode.passkeys.toast.addFailed'); }
  }
  async function load() {
    const ticket = viewGeneration;
    // A failed browser catalog simply keeps its picker hidden; only passkey reads report a toast.
    await Promise.allSettled(([['browser', owner.browsers, null], ['passkeys', owner.passkeys, 'settings.gcode.passkeys.toast.loadFailed']] as const).map(async ([res, read, failed]) => {
      try { await read(); if (res === 'passkeys' && ticket === viewGeneration && current()) setS('passkeysFailed', false); }
      catch { if (ticket !== viewGeneration || !current()) return; if (res === 'passkeys') setS('passkeysFailed', true); if (failed) fail(failed); }
    }));
  }
  // The passkey row is the only path to the management authorization a 401 read requires.
  const reloadPasskeys = () => { void run('passkeys', async () => { await owner.retryPasskeys(); setS('passkeysFailed', false); }, 'settings.gcode.passkeys.toast.loadFailed'); };
  effect(() => { const active = current(), op = props.operation(); untracked(() => { const ticket = ++viewGeneration; busyFlight = null; setS('busy', ''); void owner.invalidate().then(() => { if (ticket === viewGeneration && active && op) void load(); }, () => { if (ticket === viewGeneration && active) { setS('passkeysFailed', true); fail('settings.gcode.passkeys.toast.loadFailed'); } }); }); });
  cleanup(() => { viewGeneration++; void owner.invalidate().catch(() => {}); });

  return <View class="gap-5">
    <If when={!!s.snapshot().browsers?.providers.length}><SettingsTarget id="sessions.browser-provider" target={props.target} onReveal={props.onReveal}><SettingsField label={t('settings.gcode.browserProvider.label')} description={t('settings.gcode.browserProvider.info')} descriptionPlacement="outside">
      <SettingsSelect testID="settings-sessions-browser" label={t('settings.gcode.browserProvider.aria')} value={s.snapshot().browsers?.selectedId ?? ''} items={[{ value: '', title: t('settings.gcode.browserProvider.placeholder'), disabled: true }, ...(s.snapshot().browsers?.providers ?? []).map(r => ({ value: r.id, title: r.name }))]} searchable disabled={!!s.busy()} onChange={id => { void run('browser', () => owner.selectBrowser(id), 'settings.gcode.browserProvider.toast.selectFailed'); }} />
    </SettingsField></SettingsTarget></If>
    <SettingsTarget id="sessions.passkeys" target={props.target} onReveal={props.onReveal}><SettingsGroup label={t('settings.gcode.passkeys.title')} description={s.snapshot().enabled === false ? t('settings.gcode.passkeys.state.uiPasswordRequired') : undefined}>
      <SettingsRow layout="stacked" label={t('settings.gcode.passkeys.field.currentDevice')}><View class="flex-row flex-wrap justify-end gap-2">
        <Button testID="settings-sessions-passkey-add" class={settingsAction} disabled={s.snapshot().enabled !== true || (!!s.busy() && !s.snapshot().registering)} onPress={() => { if (s.snapshot().registering) void cancelRegistration(); else void run('passkeys', owner.register, 'settings.gcode.passkeys.toast.addFailed'); }}><Text class="text-sm font-medium text-foreground">{t(s.snapshot().registering ? 'settings.gcode.passkeys.actions.cancelSetup' : 'settings.gcode.passkeys.actions.add')}</Text></Button>
        <Button testID="settings-sessions-auth-reset" class={settingsAction} disabled={!!s.busy() || s.snapshot().enabled === null} onPress={() => { void run('passkeys', async () => { const res = await showNativeConfirm({ title: t('settings.gcode.passkeys.actions.signOutEverywhere'), actions: [{ id: 'cancel', role: 'cancel', label: t('settings.common.actions.cancel') }, { id: 'reset', role: 'destructive', label: t('settings.gcode.passkeys.actions.signOutEverywhere') }] }); if (res.action === 'reset' && current()) await owner.resetAuth(); }, 'settings.gcode.passkeys.toast.clearAuthFailed'); }}><Text class="text-sm font-medium text-foreground">{t('settings.gcode.passkeys.actions.signOutEverywhere')}</Text></Button>
      </View></SettingsRow>
      <If when={s.passkeysFailed()}><SettingsRow testID="settings-sessions-passkeys-reload" separated label={t('settings.gcode.passkeys.toast.loadFailed')} accessibilityLabel={t('settings.gcode.passkeys.toast.loadFailed')} labelDisabled={!!s.busy()} onLabelPress={reloadPasskeys} /></If>
      <If when={!s.passkeysFailed() && s.snapshot().passkeys?.length === 0}><SettingsRow separated description={t('settings.gcode.passkeys.state.noneSaved')} /></If>
      <Each of={s.snapshot().passkeys ?? []}>{row => <SettingsRow separated label={row().label} description={row().lastUsedAt ? t('settings.gcode.passkeys.item.lastUsed', { time: timestamp(row().lastUsedAt) }) : t('settings.gcode.passkeys.item.added', { time: timestamp(row().createdAt) })}>
        <Button testID={`settings-sessions-passkey-delete-${row().id}`} class={settingsAction} disabled={!!s.busy()} onPress={() => { void run('passkeys', () => owner.removePasskey(row().id), 'settings.gcode.passkeys.toast.removeFailed'); }}><Text class="text-sm font-medium text-foreground">{t('settings.common.actions.delete')}</Text></Button>
      </SettingsRow>}</Each>
    </SettingsGroup></SettingsTarget>
    <NativeToast testID="settings-sessions-feedback" message={s.failure()} />
  </View>;
}
