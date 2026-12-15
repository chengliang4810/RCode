import { Scroll, View } from 'nsh';
import { showNativeConfirm } from './confirm-dialog';
import { BotEditor } from './features';
import { assistantRequest, assistantScheduledTasks, assistantURL, clearAssistantHistory } from './assistants-core';
import { t } from './i18n';
import { record, text, type Row } from './model';
import { createMutation, createQuery, createQueryClient, createScopeLane } from './kit';
import { scheduleSummary, scheduledStatusLabel } from './schedules-state';
import { SettingsFeedback, SettingsGroup, SettingsRow } from './settings-controls';

export type AssistantDetailsProps = {
  panelTab?: 'info' | 'tasks';
  registerCancel?: (cancel: ((afterLeave: () => void) => Promise<void>) | undefined) => void;
  bot: Row; onDone: () => void; onOpenTask?: (item: Row) => void; active?: boolean;
  /** The owning integration supplies localized copy; history wipe is not Bot deletion. */
  historyActions?: { clearLabel: string; confirmDescription: string; clearedLabel: string };
  onHistoryCleared?: (assistantID: string, generation: number) => void;
};

/** Saved Bot settings uses the same draft/revision owner as creation. No synthetic contact messages or guessed routes. */
export function AssistantDetails(props: AssistantDetailsProps) {
  const lane = createScopeLane({ active: () => props.active !== false });
  // A reset has no operation receipt: a later GET alone cannot prove this reset.
  let historyPending = false;
  const tasksQuery = createQuery<{ tasks: Row[]; incomplete: boolean }>({
    lane, client: createQueryClient(), staleTime: 0, initialData: { tasks: [], incomplete: false },
    key: () => ['assistant-tasks', text(props.bot.id)],
    invalidateOn: { events: ['gcode:scheduled-tasks-changed', 'gcode:scheduled-task-ran', 'reconnected'] },
    queryFn: async ctx => assistantScheduledTasks(await assistantRequest(ctx, assistantURL(text(props.bot.id), '/scheduled-tasks')), ctx.previous?.tasks),
  });
  lane.onRetire(() => tasksQuery.invalidate());

  const clearMut = createMutation<void, string>({
    lane, successNotice: msg => msg,
    mutationFn: async (_input, ctx) => {
      const copy = props.historyActions;
      if (!copy) return '';
      if (historyPending) { await assistantRequest(ctx, assistantURL(text(props.bot.id), '/contact/messages?limit=1')); throw new Error(t('assistants.state.unavailable')); }
      const ans = await showNativeConfirm({ title: copy.clearLabel, description: copy.confirmDescription, actions: [{ id: 'cancel', label: t('settings.common.actions.cancel'), role: 'cancel' }, { id: 'clear', label: copy.clearLabel, role: 'destructive' }] });
      if (!ctx.current() || ans.action !== 'clear') return '';
      const res = await clearAssistantHistory({ current: ctx.current, request: (p, m, b) => { if (m === 'POST') historyPending = true; return ctx.request(p, m, b); } }, props.bot);
      if (!ctx.current()) return '';
      historyPending = false; props.onHistoryCleared?.(text(props.bot.id), Number(res.generation));
      return copy.clearedLabel;
    },
  });

  const clearHistory = async () => { if (props.historyActions) await clearMut.mutateAsync(undefined); };
  const clearing = clearMut.isPending, historyError = clearMut.error, historyNotice = clearMut.notice;
  const tasks = () => tasksQuery.data()?.tasks ?? [], loading = tasksQuery.isFetching, incomplete = () => !!tasksQuery.error() || tasksQuery.data()?.incomplete === true;
  const taskStatus = (task: Row) => task.enabled === false ? t('sessions.scheduledTasks.dialog.taskToggle.paused') : scheduledStatusLabel(record(task.state).lastStatus);

  const taskList = () => (
    <SettingsGroup testID="assistant-automation" label={t('assistants.settings.scheduledTasks.title')}>
      <Each of={tasks()}>{(entry, idx) => (
        <SettingsRow
          label={text(record(entry().task).name)}
          separated={idx() > 0}
          description={`${scheduleSummary(record(entry().task), true, true)} · ${taskStatus(record(entry().task))}`}
          labelDisabled={!props.onOpenTask || !lane.current()}
          accessibilityLabel={t('assistants.settings.scheduledTasks.open', { name: text(record(entry().task).name) })}
          onLabelPress={() => { if (lane.current()) props.onOpenTask?.(entry()); }}
        />
      )}</Each>
      <If when={incomplete()}><SettingsRow testID="assistant-tasks-error" description={t('sessions.scheduledTasks.dialog.toast.loadFailed')} /></If>
      <If when={!loading() && !incomplete() && !tasks().length}><SettingsRow testID="assistant-automation-empty" description={t('assistants.settings.scheduledTasks.empty')} /></If>
    </SettingsGroup>
  );
  const editor = () => <BotEditor registerCancel={props.registerCancel} bot={props.bot} active={props.active !== false && lane.displayCurrent()} onDone={props.onDone}
    footerActions={props.historyActions ? [{ id: 'clear-history', testID: 'assistant-clear-history', label: props.historyActions.clearLabel, tone: 'destructive', disabled: clearing() || !lane.current(), onPress: () => { void clearHistory(); } }] : undefined}
    overlay={<SettingsFeedback testID="assistant-history-feedback" state={{ error: historyError, notice: historyNotice }} />}>
    {props.panelTab === undefined ? taskList() : null}
  </BotEditor>;
  return props.panelTab === undefined ? editor() : <>
    <View style={{ flex: 1, minHeight: 0, display: props.panelTab === 'info' ? 'flex' : 'none' }}>{editor()}</View>
    <If when={props.panelTab === 'tasks'}>
      <Scroll testID="assistant-panel-tasks" class="flex-1" contentStyle={{ padding: 12 }}>{taskList()}</Scroll>
    </If>
  </>;
}
