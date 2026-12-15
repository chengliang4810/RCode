import { cleanup, effect, platform, Text, untracked, View, type ViewRef } from 'nsh';
import { Button } from 'nsh/base';
import { showNativeConfirm } from './confirm-dialog';
import { t } from './i18n';
import { Icon } from './Icon';
import { createStore, SettingsConfirmButton, SettingsErrorToast, SettingsField, SettingsGroup, SettingsRow, SettingsSelect, SettingsTextInput, SettingsToggleRow, SettingsValue, settingsAction, settingsPageLifetime } from './settings-controls';
import { SettingsTarget } from './settings-target';
import { createRetentionController, type RetentionController, type RetentionPreferences, type RetentionResult } from './settings-retention-controller';
import type { RetentionAction, RetentionRequest } from './settings-retention-core';
import { RETENTION_DEFAULT_DAYS, RETENTION_MAX_DAYS, RETENTION_MIN_DAYS } from './shared/lib/session-retention-policy';

export function createNativeRetentionOwner(options: { current: () => boolean; active: () => boolean; protectedIDs: () => ReadonlySet<string>; send?: RetentionRequest }) {
  const lifetime = settingsPageLifetime(), op = lifetime.operation();
  const controller = createRetentionController({
    send: options.send ?? op?.request ?? (async () => { throw new Error('Runtime changed'); }),
    current: options.send ? options.current : op?.current ?? (() => false),
    protectedIDs: options.protectedIDs,
    available: () => options.current() && options.active(),
  });
  lifetime.observeOperation(next => {
    if (options.send) return;
    controller.replaceLane(next);
    if (next && options.current() && options.active()) void controller.load();
  });
  cleanup(() => controller.replaceLane(null));
  return controller;
}

export function SettingsSessionRetentionSection(props: { controller: RetentionController; active: boolean; target?: string; onReveal?: (node: ViewRef) => void }) {
  const controller = props.controller;
  const [s, setS] = createStore({ snap: controller.snapshot(), dirty: false, enabled: false, days: String(RETENTION_DEFAULT_DAYS), action: 'archive' as RetentionAction, formError: false, confirming: false });
  let assigned = controller.captureLane();
  const syncDraft = () => {
    const nextLane = controller.captureLane(), next = controller.snapshot();
    if (nextLane !== assigned || !next.ready) { assigned = nextLane; setS({ confirming: false, dirty: false, formError: false }); }
    setS({ snap: next, ...(!s.dirty() ? { enabled: next.preferences.autoDeleteEnabled, days: String(next.preferences.autoDeleteAfterDays), action: next.preferences.sessionRetentionAction } : {}) });
  };
  cleanup(controller.subscribe(syncDraft)); syncDraft();
  const refresh = async () => {
    const op = controller.captureLane();
    if (!op?.current()) return;
    if (!controller.snapshot().ready || !controller.snapshot().hostSynced) await controller.load();
    if (op.current() && props.active && controller.snapshot().ready) await controller.scan();
  };
  effect(() => {
    const active = props.active;
    untracked(() => { if (!active) controller.cancel(); else void controller.load(); });
  });
  const disabled = () => !props.active || s.snap().busy || s.confirming(), controlsDisabled = () => disabled() || !s.snap().ready;
  const edit = () => { setS({ dirty: true, formError: false }); controller.cancel(); };

  async function save() {
    const op = controller.captureLane(), n = Number(s.days());
    if (!op?.current()) return;
    if (!s.days().trim() || !Number.isInteger(n) || n < RETENTION_MIN_DAYS || n > RETENTION_MAX_DAYS) { setS('formError', true); return; }
    const prefs: RetentionPreferences = { autoDeleteEnabled: s.enabled(), autoDeleteAfterDays: n, sessionRetentionAction: s.action() };
    await controller.save(prefs);
    const p = controller.snapshot().preferences;
    if (op.current() && !controller.snapshot().error && p.autoDeleteAfterDays === n && p.sessionRetentionAction === s.action() && p.autoDeleteEnabled === s.enabled()) setS('dirty', false);
  }
  async function confirmAction(selected: RetentionAction, count: number, op: NonNullable<ReturnType<RetentionController['captureLane']>>) {
    const res = await showNativeConfirm({ title: t('settings.gcode.sessionRetention.manualCleanup.title'), description: t(selected === 'archive' ? 'settings.gcode.sessionRetention.confirm.archive' : 'settings.gcode.sessionRetention.confirm.delete', { count }), actions: [{ id: 'cancel', label: t('settings.common.actions.cancel'), role: 'cancel' }, { id: 'clean', label: t(selected === 'archive' ? 'settings.gcode.sessionRetention.action.archive' : 'settings.gcode.sessionRetention.action.delete'), role: selected === 'delete' ? 'destructive' : 'default' }] });
    return res.action === 'clean' && props.active && op.current();
  }
  const withConfirm = (work: (op: NonNullable<ReturnType<RetentionController['captureLane']>>) => Promise<void>) => async () => {
    const op = controller.captureLane();
    if (!op?.current() || disabled() || s.dirty()) return;
    setS('confirming', true);
    try { await work(op); } finally { if (op.current()) setS('confirming', false); }
  };
  const run = (retry?: RetentionResult) => withConfirm(async op => {
    if (retry?.status === 'uncertain') { await controller.load(); return; }
    const plan = await controller.prepare(retry);
    if (!op.current()) return;
    if (plan && plan.count > 0 && await confirmAction(plan.action, plan.count, op)) await controller.confirm(plan);
    else controller.cancel();
  })();

  const errorText = () => { const e = s.snap().error; return e ? t(`settings.gcode.sessionRetention.error.${e}`) : ''; };
  const countText = () => s.snap().count === null ? t('settings.gcode.sessionRetention.state.unknown') : t(s.snap().preferences.sessionRetentionAction === 'archive' ? 'settings.gcode.sessionRetention.manualCleanup.eligibleArchiveNow' : 'settings.gcode.sessionRetention.manualCleanup.eligibleDeleteNow', { count: s.snap().count ?? 0 });

  return <View class="gap-5">
    <SettingsGroup label={t('settings.gcode.sessionRetention.title')} description={t('settings.gcode.sessionRetention.description.safety')} actions={<If when={s.dirty()}><SettingsConfirmButton testID="retention-save" label={t('sidebarFilesTree.menu.save')} disabled={controlsDisabled() || !s.dirty()} onPress={() => { void save(); }} /></If>}>
      <SettingsTarget id="sessions.autoDeleteEnabled" target={props.target} onReveal={props.onReveal}>
        <If when={s.snap().ready} else={() => <SettingsRow label={t('settings.gcode.sessionRetention.field.enableAutoCleanup')} />}>
          <SettingsToggleRow testID="retention-enabled" label={t('settings.gcode.sessionRetention.field.enableAutoCleanup')} accessibilityLabel={t('settings.gcode.sessionRetention.field.enableAutoCleanupAria')} checked={s.enabled()} disabled={controlsDisabled()} onChange={v => { edit(); setS('enabled', v); }} />
        </If>
      </SettingsTarget>
      <SettingsTarget id="sessions.autoDeleteAfterDays" target={props.target} onReveal={props.onReveal}><SettingsRow separated label={t('settings.gcode.sessionRetention.field.retentionPeriod')}>
        <SettingsTextInput testID="retention-days" accessibilityLabel={t('settings.gcode.sessionRetention.field.retentionPeriodAria')} value={s.snap().ready ? s.days() : ''} disabled={controlsDisabled()} keyboardType="number-pad" autoCorrect={false} inputStyle={{ fontVariant: ['tabular-nums'] }} onChange={v => { edit(); setS('days', v); }} />
        <SettingsValue>{t('settings.gcode.sessionRetention.field.days')}</SettingsValue>
        <Button testID="retention-reset" class={platform?.desktop === true ? 'size-7 shrink-0 rounded-md items-center justify-center hover:bg-accent active:bg-accent disabled:opacity-40' : 'size-9 shrink-0 rounded-lg items-center justify-center active:bg-accent disabled:opacity-40'} accessibilityLabel={t('settings.gcode.sessionRetention.actions.resetRetentionAria')} disabled={controlsDisabled() || s.days() === String(RETENTION_DEFAULT_DAYS)} onPress={() => { edit(); setS('days', String(RETENTION_DEFAULT_DAYS)); }}><Icon name="restart" size={platform?.desktop === true ? 14 : 16} /></Button>
      </SettingsRow></SettingsTarget>
      <SettingsTarget id="sessions.sessionRetentionAction" target={props.target} onReveal={props.onReveal}><SettingsRow separated label={t('settings.gcode.sessionRetention.field.whenSessionsExpire')}>
        <SettingsSelect testID="retention-action" label={t('settings.gcode.sessionRetention.field.whenSessionsExpire')} value={s.action()} items={[{ value: 'archive', title: t('settings.gcode.sessionRetention.action.archive') }, { value: 'delete', title: t('settings.gcode.sessionRetention.action.delete') }]} disabled={controlsDisabled()} onChange={v => { if (v === 'archive' || v === 'delete') { edit(); setS('action', v); } }} />
      </SettingsRow></SettingsTarget>
    </SettingsGroup>
    <If when={s.formError()}><Text class="text-sm text-destructive">{t('settings.gcode.sessionRetention.error.invalidDays')}</Text></If>
    <SettingsTarget id="sessions.retention-cleanup" target={props.target} onReveal={props.onReveal}>
      <View testID="retention-count"><SettingsField layout="stacked" label={t('settings.gcode.sessionRetention.manualCleanup.title')} description={countText()} descriptionPlacement="outside">
        <View class="flex-row flex-wrap justify-end gap-2">
          <Button testID="retention-refresh" class={settingsAction} disabled={disabled() || s.dirty()} onPress={() => { void refresh(); }}><Text class="text-sm font-medium text-foreground">{t('settings.gcode.sessionRetention.actions.scan')}</Text></Button>
          <Button testID="retention-run" class={settingsAction} disabled={controlsDisabled() || s.dirty() || !s.snap().count || !s.snap().hostSynced} onPress={() => { void run(); }}><Text class="text-sm font-medium text-foreground">{t(s.snap().busy ? 'settings.gcode.sessionRetention.actions.cleaningUp' : 'settings.gcode.sessionRetention.actions.runCleanupNow')}</Text></Button>
        </View>
      </SettingsField></View>
      <If when={s.snap().results.length > 0}><SettingsGroup><Each of={s.snap().results}>{(item, i) =>
        <SettingsRow testID={`retention-result-${item().id}`} separated={i() > 0} label={item().id} description={t(item().action === 'archive' ? 'settings.gcode.sessionRetention.action.archive' : 'settings.gcode.sessionRetention.action.delete')} footer={<Text class="text-sm text-muted-foreground">{t(`settings.gcode.sessionRetention.result.${item().status}`)}</Text>}>
          <If when={item().status === 'failed' || item().status === 'uncertain'}><Button testID={`retention-retry-${item().id}`} class={settingsAction} disabled={disabled() || s.dirty() || (item().status === 'failed' && item().action !== s.action())} onPress={() => { void run(item()); }}><Text class="text-sm font-medium text-foreground">{item().status === 'failed' ? t('settings.voice.volcengine.retry') : t('settings.gcode.sessionRetention.actions.verify')}</Text></Button></If>
        </SettingsRow>
      }</Each></SettingsGroup></If>
    </SettingsTarget>
    <SettingsErrorToast testID="retention-error" title={s.snap().error ? errorText() : null} />
  </View>;
}
