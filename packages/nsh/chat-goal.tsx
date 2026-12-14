import { cleanup, computed, createMotion, effect, lifecycle, keyboardFrame, platform, reduceMotion, safeArea, signal, Scroll, Text, View, type ViewStyle } from 'nsh';
import { colorScheme, token } from './appearance-colors';
import { Button, Input } from 'nsh/base';
import { navigationIconActionClass } from './navigation-actions';
import { NativeSheet as Sheet } from './native-sheet';
import { sessionGoalStatusLabelKey } from './shared/lib/sessionGoalPresentation';
import type { I18nKey } from './shared/lib/i18n/messages/en';
import { Icon } from './Icon';
import { t } from './i18n';
import { formatGoalDuration, goalElapsedMs, createGoalController, SESSION_GOAL_OBJECTIVE_CHAR_LIMIT, type GoalController, type GoalScope, type GoalState, type GoalTransport, type NativeGoal } from './chat-goal-model';
import { nativeAppearance, nativeChatTextStyle } from './appearance';
import {
  desktopColorWithAlpha,
  desktopGlassActiveFill,
  desktopGlassDividerColor,
  desktopGlassHoverFill,
  desktopGlassInsetFill,
  desktopGlassModalStyle,
  desktopPalette,
} from './desktop-theme';
import { NativeToast, type ToastMessage } from './error-notice';

const action = 'min-h-11 px-3 flex-row items-center justify-center gap-2 rounded-xl bg-secondary active:bg-accent disabled:opacity-40';
const desktopBtnTransition = {
  transitionProperty: 'background-color, border-color, color, opacity, transform',
  transitionDuration: '150ms' as const,
  transitionTimingFunction: 'ease-out',
} as const;
const isReduced = () => typeof reduceMotion === 'function' && reduceMotion();
const desktopSpringBtnTransition = (stiffness = 560, damping = 44): ViewStyle =>
  isReduced()
    ? { transitionProperty: 'background-color, border-color, color, opacity', transitionDuration: '100ms', transitionTimingFunction: 'ease-out' }
    : { transitionProperty: 'background-color, border-color, color, opacity, transform, box-shadow', transitionTimingFunction: `spring(${stiffness}, ${damping})` };
const desktopPillHover = (bg?: string, border?: string): ViewStyle => {
  const dark = colorScheme() === 'dark';
  return {
    backgroundColor: bg ?? desktopGlassActiveFill(),
    borderColor: border ?? (dark ? 'rgba(255, 255, 255, 0.20)' : 'rgba(15, 23, 42, 0.12)'),
    boxShadow: dark
      ? '0 2px 10px rgba(0, 0, 0, 0.22)'
      : '0 2px 8px rgba(15, 23, 42, 0.07)',
  };
};
const desktopCloseHover = (): ViewStyle => ({
  backgroundColor: desktopGlassHoverFill(),
});
const desktopPressActive: ViewStyle = { transform: [{ scale: 0.97 }] };
const desktopCloseActive: ViewStyle = { transform: [{ scale: 0.95 }] };
const desktopActionLabel = { fontSize: 12, lineHeight: 14, fontWeight: '500' } as const;
const statusLabel = (status: 'active' | 'paused' | 'complete') => t(sessionGoalStatusLabelKey[status] as I18nKey);

// Keep the second tick local to this label, outside the composer and its stores.
function GoalElapsed(props: { goal: NativeGoal | null; visible: boolean; detail?: boolean }) {
  const elapsed = signal(0);
  effect(() => {
    const goal = props.goal;
    if (!goal) return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const running = goal.status === 'active' && props.visible && lifecycle() === 'active';
    const refresh = () => {
      const ms = goalElapsedMs(goal, Date.now());
      elapsed.set(ms);
      if (running) timer = setTimeout(refresh, 1000 - ms % 1000);
    };
    refresh();
    return () => { if (timer !== undefined) clearTimeout(timer); };
  });
  const label = () => {
    return formatGoalDuration(elapsed(), [
      t('chat.goal.clock.day'), t('chat.goal.clock.hour'), t('chat.goal.clock.minute'), t('chat.goal.clock.second'),
    ]);
  };
  return <Text testID={props.detail ? 'chat-goal-panel-elapsed' : 'chat-goal-elapsed'} class="text-muted-foreground"
    style={{ width: props.detail ? 132 : 104, flexShrink: 0,
      fontSize: props.detail ? 12 : 11, lineHeight: 16, numberOfLines: 1, fontVariant: ['tabular-nums'],
      textAlign: 'right', ...(platform?.desktop ? { color: desktopPalette().mutedForeground } : {}) }}>{label()}</Text>;
}

function desktopGoalToneColor(status: 'active' | 'paused' | 'complete' | undefined): string {
  const p = desktopPalette();
  if (status === 'complete') return p.success;
  if (status === 'active') return p.info;
  return p.mutedForeground;
}

/** Parent forwards existing events/reconnect and cancels on hide/Host replacement. */
export function createNativeGoalOwner(scope: GoalScope, transport: GoalTransport, current: () => boolean) {
  const revision = signal(0); let serial = 0;
  const controller = createGoalController(scope, transport, current, () => revision.set(++serial));
  cleanup(controller.cancel);
  return { controller, state: computed(() => { revision(); return controller.state(); }) };
}
export type NativeGoalOwner = { state: () => GoalState; controller: Pick<GoalController, 'scope' | 'refresh' | 'setArmed' | 'captureArm' | 'toggle' | 'clear' | 'edit'> };

export function NativeGoalChip(props: { owner: NativeGoalOwner; enabled: boolean; draftOpen?: boolean }) {
  const state = props.owner.state;
  if (platform?.desktop === true) {
    const p = () => desktopPalette();
    const tone = () => state().goal?.status === 'complete' ? p().success : p().info;
    return <If when={props.enabled && (!!props.owner.controller.scope.sessionID || props.draftOpen === true) && (state().armed || !!state().goal)}>
      <View
        testID="chat-goal-chip"
        style={{
          height: 26,
          borderRadius: 999,
          borderWidth: 0.5,
          borderColor: desktopColorWithAlpha(tone(), p().dark ? 0.28 : 0.22),
          backgroundColor: desktopColorWithAlpha(tone(), p().dark ? 0.14 : 0.10),
          paddingLeft: 8,
          paddingRight: 3,
          flexDirection: 'row',
          alignItems: 'center',
          gap: 5,
          flexShrink: 0,
        }}
      >
        <Icon name="target" size={13} color={tone()} />
        <Text style={{ fontSize: 12, lineHeight: 14, fontWeight: '500', color: tone() }}>{t('chat.goal.chip.label')}</Text>
        <Button
          testID="chat-goal-remove"
          class="disabled:opacity-40"
          style={{
            width: 20,
            height: 20,
            borderRadius: 999,
            alignItems: 'center',
            justifyContent: 'center',
            ...desktopSpringBtnTransition(),
          }}
          hoverStyle={desktopCloseHover()}
          activeStyle={desktopCloseActive}
          disabled={state().busy}
          accessibilityLabel={t(state().armed ? 'chat.goal.button.disarmAria' : 'chat.goal.action.clear')}
          onPress={() => { if (state().armed) props.owner.controller.setArmed(false); else void props.owner.controller.clear(); }}
        >
          <Icon name="close" size={11} color={tone()} />
        </Button>
      </View>
    </If>;
  }
  return <If when={props.enabled && (!!props.owner.controller.scope.sessionID || props.draftOpen === true) && (state().armed || !!state().goal)}>
    <View testID="chat-goal-chip" class="flex-row items-center gap-1 rounded-full bg-secondary pl-2 pr-1">
      <Icon name="target" size={16} /><Text class={state().goal?.status === 'complete' ? 'text-xs text-success' : 'text-xs text-foreground'}>{t('chat.goal.chip.label')}</Text>
      <Button testID="chat-goal-remove" class="min-h-7 min-w-7 items-center justify-center rounded-full active:bg-accent disabled:opacity-40" disabled={state().busy} accessibilityLabel={t(state().armed ? 'chat.goal.button.disarmAria' : 'chat.goal.action.clear')} onPress={() => { if (state().armed) props.owner.controller.setArmed(false); else void props.owner.controller.clear(); }}><Icon name="close" size={12} /></Button>
    </View>
  </If>;
}

/** Tiny typing leaf: no history traversal, requests, subscriptions or formatting of catalogs. */
export const NativeGoalObjectiveCounter = (props: { armed: boolean; length: number }) => {
  if (platform?.desktop === true) {
    const p = () => desktopPalette();
    return (
      <If when={props.armed && props.length > 0}>
        <Text
          testID="chat-goal-counter"
          accessibilityLabel={t('chat.goal.counter.aria')}
          style={{
            fontSize: 11.5,
            lineHeight: 14,
            fontVariant: ['tabular-nums'],
            color: props.length > SESSION_GOAL_OBJECTIVE_CHAR_LIMIT ? p().error : p().mutedForeground,
          }}
        >
          {props.length}/{SESSION_GOAL_OBJECTIVE_CHAR_LIMIT}
        </Text>
      </If>
    );
  }
  return (
    <If when={props.armed && props.length > 0}><Text testID="chat-goal-counter" accessibilityLabel={t('chat.goal.counter.aria')} class={props.length > SESSION_GOAL_OBJECTIVE_CHAR_LIMIT ? 'text-xs text-destructive' : 'text-xs text-muted-foreground'}>{props.length}/{SESSION_GOAL_OBJECTIVE_CHAR_LIMIT}</Text></If>
  );
};

function GoalEditor(props: { owner: NativeGoalOwner; base: NativeGoal; done: () => void }) {
  const base = props.base, draft = signal(base.objective), failed = signal(false);
  const busy = () => props.owner.state().busy;
  const invalid = () => !draft().trim() || draft().trim().length > SESSION_GOAL_OBJECTIVE_CHAR_LIMIT;
  const save = async () => {
    if (busy() || invalid()) return;
    failed.set(false);
    const result = await props.owner.controller.edit(base, draft());
    if (result === 'acknowledged') props.done();
    else if (result !== 'stale') failed.set(true);
  };
  const action = platform?.desktop ? 'h-8 px-3 rounded-lg' : 'min-h-12 px-4 rounded-xl';
  return <View class="gap-3 px-4 py-3">
    <Input testID="chat-goal-edit-text" class="text-foreground bg-secondary rounded-xl px-3 py-2" multiline autoFocus
      style={{ height: platform?.desktop ? 132 : 164, fontSize: platform?.desktop ? 14 : 17 }}
      accessibilityLabel={t('chat.goal.dialog.objectiveLabel')} value={draft()} readonly={busy()}
      onChange={e => { draft.set(e.value); failed.set(false); }} />
    <View class="flex-row gap-2">
      <Text class="flex-1 text-sm text-muted-foreground">{t('chat.goal.dialog.editHint')}</Text>
      <Text class={invalid() ? 'text-sm text-destructive' : 'text-sm text-muted-foreground'}>{draft().trim().length}/{SESSION_GOAL_OBJECTIVE_CHAR_LIMIT}</Text>
    </View>
    <If when={failed()}><Text class="text-sm text-destructive">{t('chat.goal.toast.actionFailed')}</Text></If>
    <View class="flex-row justify-end gap-2">
      <Button testID="chat-goal-edit-cancel" class={action + ' items-center justify-center bg-secondary disabled:opacity-40'} disabled={busy()} onPress={props.done}><Text class="text-foreground">{t('chat.goal.action.cancel')}</Text></Button>
      <Button testID="chat-goal-edit-save" class={action + ' items-center justify-center bg-primary disabled:opacity-40'} disabled={busy() || invalid() || draft().trim() === base.objective} onPress={() => { void save(); }}><Text class="text-primary-foreground">{t('chat.goal.action.save')}</Text></Button>
    </View>
  </View>;
}

export function DesktopGoalPanelCard(props: { owner: NativeGoalOwner; onClose: () => void; notification?: ToastMessage | null }) {
  const state = props.owner.state, goal = () => state().goal;
  const p = () => desktopPalette();
  const curve = platform?.os === 'macos' ? { borderCurve: 'continuous' as const } : {};
  const editing = signal<NativeGoal | null>(null);
  const tone = () => desktopGoalToneColor(goal()?.status);
  const pillBorder = () => colorScheme() === 'dark' ? 'rgba(255, 255, 255, 0.10)' : 'rgba(15, 23, 42, 0.06)';
  const run = async (operation: () => Promise<string>) => { if (await operation() === 'acknowledged') props.onClose(); };
  return (
    <View
      style={{
        ...desktopGlassModalStyle(20),
        ...curve,
        width: '100%',
        maxWidth: 460,
        overflow: 'hidden',
        flexDirection: 'column',
      }}
    >
      <View
        style={{
          height: 48,
          paddingHorizontal: 18,
          borderBottomWidth: 0.5,
          borderBottomColor: desktopGlassDividerColor(),
          flexDirection: 'row',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: 10,
          flexShrink: 0,
        }}
      >
        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8, flex: 1, minWidth: 0 }}>
          <View
            style={{
              width: 24,
              height: 24,
              borderRadius: 7,
              backgroundColor: goal()?.status === 'paused' ? desktopGlassInsetFill() : desktopColorWithAlpha(tone(), p().dark ? 0.16 : 0.12),
              alignItems: 'center',
              justifyContent: 'center',
              flexShrink: 0,
            }}
          >
            <Icon name="target" size={13} color={tone()} />
          </View>
          <Text style={{ fontSize: 14, fontWeight: '600', color: p().foreground, numberOfLines: 1 }}>
            {t('chat.goal.dialog.titleManage')}
          </Text>
        </View>
        <Button
          testID="chat-goal-panel-close"
          accessibilityLabel={t('mobile.surface.closeAria')}
          style={{
            width: 28,
            height: 28,
            borderRadius: 8,
            alignItems: 'center',
            justifyContent: 'center',
            ...desktopSpringBtnTransition(),
          }}
          hoverStyle={desktopCloseHover()}
          activeStyle={desktopCloseActive}
          onPress={props.onClose}
        >
          <Icon name="close" size={15} color={p().mutedForeground} />
        </Button>
      </View>

      <If when={!!editing() && !!goal()}><GoalEditor owner={props.owner} base={editing()!} done={() => editing.set(null)} /></If>
      <If when={!!goal() && !editing()}>
        <Scroll testID="chat-goal-panel" style={{ maxHeight: 280 }}>
          <View style={{ paddingHorizontal: 18, paddingVertical: 14, gap: 12 }}>
            <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
              <View
                style={{
                  flexDirection: 'row',
                  alignItems: 'center',
                  gap: 6,
                  height: 24,
                  paddingHorizontal: 9,
                  borderRadius: 999,
                  backgroundColor: desktopGlassInsetFill(),
                }}
              >
                <View style={{ width: 6, height: 6, borderRadius: 3, backgroundColor: tone() }} />
                <Text style={{ fontSize: 12, lineHeight: 14, fontWeight: '500', color: p().foreground }}>
                  {goal() ? statusLabel(goal()!.status) : ''}
                </Text>
                <GoalElapsed goal={goal()} visible={true} detail />
              </View>
            </View>
            <View
              selectable
              style={{
                borderRadius: 12,
                backgroundColor: desktopGlassInsetFill(),
                paddingHorizontal: 12,
                paddingVertical: 10,
              }}
            >
              <Text style={{ fontSize: 13.5, lineHeight: 21, color: p().foreground }}>{goal()?.objective}</Text>
            </View>
            <If when={!!goal()?.reason}>
              <View selectable style={{ paddingHorizontal: 2 }}>
                <Text style={{ fontSize: 12.5, lineHeight: 18, color: p().mutedForeground }}>{goal()?.reason === 'verification_failed' ? t('chat.goal.verificationFailed') : goal()?.reason}</Text>
              </View>
            </If>
          </View>
        </Scroll>

        <View
          style={{
            paddingHorizontal: 18,
            paddingVertical: 12,
            borderTopWidth: 0.5,
            borderTopColor: desktopGlassDividerColor(),
            flexDirection: 'row',
            alignItems: 'center',
            justifyContent: 'flex-end',
            gap: 8,
            flexShrink: 0,
          }}
        >
          <If when={goal()?.status !== 'complete'}>
            <Button testID="chat-goal-panel-edit" class="h-8 px-3 justify-center rounded-lg bg-secondary disabled:opacity-40" disabled={state().busy} onPress={() => editing.set(goal())}>
              <Text class="text-foreground" style={{ fontSize: 13 }}>{t('chat.goal.action.edit')}</Text>
            </Button>
            <Button
              testID="chat-goal-panel-toggle"
              class="disabled:opacity-40"
              style={{
                height: 30,
                paddingHorizontal: 14,
                borderRadius: 999,
                borderWidth: 0.5,
                borderColor: pillBorder(),
                backgroundColor: desktopGlassInsetFill(),
                flexDirection: 'row',
                alignItems: 'center',
                justifyContent: 'center',
                gap: 5,
                ...desktopSpringBtnTransition(),
              }}
              hoverStyle={desktopPillHover()}
              activeStyle={desktopPressActive}
              disabled={state().busy}
              onPress={() => { void run(props.owner.controller.toggle); }}
            >
              <Icon name={goal()?.status === 'active' ? 'pause' : 'play'} size={13} color={p().foreground} />
              <Text style={{ fontSize: 12.5, lineHeight: 15, fontWeight: '500', color: p().foreground }}>
                {t(goal()?.status === 'active' ? 'chat.goal.action.pause' : 'chat.goal.action.resume')}
              </Text>
            </Button>
          </If>
          <Button
            testID="chat-goal-panel-clear"
            class="disabled:opacity-40"
            style={{
              height: 30,
              paddingHorizontal: 14,
              borderRadius: 999,
              borderWidth: 0.5,
              borderColor: desktopColorWithAlpha(p().error, p().dark ? 0.28 : 0.20),
              backgroundColor: desktopColorWithAlpha(p().error, p().dark ? 0.16 : 0.10),
              flexDirection: 'row',
              alignItems: 'center',
              justifyContent: 'center',
              ...desktopSpringBtnTransition(),
            }}
            hoverStyle={desktopPillHover(
              desktopColorWithAlpha(p().error, p().dark ? 0.24 : 0.16),
              desktopColorWithAlpha(p().error, p().dark ? 0.42 : 0.30),
            )}
            activeStyle={desktopPressActive}
            disabled={state().busy}
            onPress={() => { void run(props.owner.controller.clear); }}
          >
            <Text style={{ fontSize: 12.5, lineHeight: 15, fontWeight: '500', color: p().error }}>
              {t('chat.goal.action.clear')}
            </Text>
          </Button>
        </View>
      </If>
      <NativeToast testID="chat-goal-panel-toast" message={props.notification ?? null} />
    </View>
  );
}

function GoalRowIcon(props: { status?: NativeGoal['status']; visible: boolean; color: string; size: number }) {
  const motion = createMotion({ initial: { opacity: 1 } });
  effect(() => {
    if (!props.visible || props.status !== 'active' || lifecycle() !== 'active' || isReduced()) {
      motion.stop();
      motion.opacity.set(1);
      return;
    }
    void motion.play({
      keyframes: [{ offset: 0, opacity: 1 }, { offset: .5, opacity: .6 }, { offset: 1, opacity: 1 }],
      duration: 2200, iterations: 'infinite', easing: 'easeInOut',
    });
    return () => motion.stop();
  });
  return <View style={{ opacity: motion.opacity, flexShrink: 0 }}>
    <Icon name={props.status === 'complete' ? 'check' : 'target'} size={props.size} color={props.color} />
  </View>;
}

function GoalRowStatus(props: { goal: NativeGoal | null; visible: boolean }) {
  return <View style={{ flexShrink: 0, justifyContent: 'center' }}>
    <If when={props.goal?.status === 'active'}><GoalElapsed goal={props.goal} visible={props.visible} /></If>
    <If when={!!props.goal && props.goal.status !== 'active'}>
      <Text class="text-muted-foreground" style={platform?.desktop ? { ...desktopActionLabel, color: desktopPalette().mutedForeground } : nativeChatTextStyle('meta')}>
        {props.goal ? statusLabel(props.goal.status) : ''}
      </Text>
    </If>
  </View>;
}

export function NativeGoalRow(props: { owner: NativeGoalOwner; enabled: boolean; active: boolean; open: boolean; onOpenChange: (open: boolean) => void; notification?: ToastMessage | null; renderPanel?: boolean }) {
  const state = props.owner.state, goal = () => state().goal;
  if (platform?.desktop === true) {
    const p = () => desktopPalette();
    const tone = () => desktopGoalToneColor(goal()?.status);
    const toggleBorder = () => colorScheme() === 'dark' ? 'rgba(255, 255, 255, 0.10)' : 'rgba(15, 23, 42, 0.06)';
    return <If when={props.enabled}>
      <If when={!!goal()}>
        <View
          testID="chat-goal-row"
          accessibilityLabel={t('chat.goal.row.aria')}
          style={{
            flexDirection: 'row',
            minWidth: 0,
            minHeight: 30,
            alignItems: 'center',
            gap: 8,
            paddingHorizontal: 8,
            paddingVertical: 2,
            borderRadius: 10,
            ...desktopBtnTransition,
          }}
          hoverStyle={{ backgroundColor: desktopGlassHoverFill() }}
        >
          <View
            style={{
              width: 24,
              height: 24,
              borderRadius: 7,
              backgroundColor: goal()?.status === 'paused' ? desktopGlassInsetFill() : desktopColorWithAlpha(tone(), p().dark ? 0.16 : 0.12),
              alignItems: 'center',
              justifyContent: 'center',
              flexShrink: 0,
            }}
          >
            <GoalRowIcon status={goal()?.status} visible={props.active && !props.open} size={13} color={tone()} />
          </View>
          <Button
            testID="chat-goal-details"
            accessibilityLabel={t('chat.goal.row.aria')}
            style={{
              flex: 1,
              minWidth: 0,
              height: 26,
              borderRadius: 7,
              paddingHorizontal: 4,
              flexDirection: 'row',
              alignItems: 'center',
              ...desktopBtnTransition,
            }}
            hoverStyle={{ backgroundColor: desktopGlassHoverFill() }}
            onPress={() => { if (props.active) props.onOpenChange(true); }}
          >
            <Text style={{ flex: 1, fontSize: 13, lineHeight: 18, fontWeight: '500', color: p().foreground, numberOfLines: 1, textOverflow: 'ellipsis', textAlign: 'left' }}>
              {goal()?.objective.split(/\r?\n/, 1)[0]}
            </Text>
          </Button>
          <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8, flexShrink: 0 }}>
            <GoalRowStatus goal={goal()} visible={props.active && !props.open} />
            <If when={goal()?.status !== 'complete'}>
              <Button
                testID="chat-goal-toggle"
                accessibilityLabel={t(goal()?.status === 'active' ? 'chat.goal.action.pause' : 'chat.goal.action.resume')}
                class="disabled:opacity-40"
                style={{
                  height: 26,
                  width: 26,
                  borderRadius: 999,
                  borderWidth: 0.5,
                  borderColor: toggleBorder(),
                  backgroundColor: desktopGlassInsetFill(),
                  justifyContent: 'center',
                  alignItems: 'center',
                  gap: 4,
                  flexShrink: 0,
                  ...desktopSpringBtnTransition(),
                }}
                hoverStyle={desktopPillHover()}
                activeStyle={desktopPressActive}
                disabled={state().busy || !props.active}
                onPress={() => { void props.owner.controller.toggle(); }}
              >
                <Icon name={goal()?.status === 'active' ? 'pause' : 'play'} size={12} color={p().foreground} />
              </Button>
            </If>
          </View>
        </View>
      </If>
      <If when={props.renderPanel !== false}>
        <NativeGoalPanel owner={props.owner} open={props.open} active={props.active} onClose={() => props.onOpenChange(false)} notification={props.notification} />
      </If>
    </If>;
  }
  return <If when={props.enabled}>
    <If when={!!goal()}>
      <View testID="chat-goal-row" class="flex-row items-center gap-1.5 py-0.5" accessibilityLabel={t('chat.goal.row.aria')}>
        <GoalRowIcon status={goal()?.status} visible={props.active && !props.open} size={14} color={goal()?.status === 'active' ? nativeAppearance.current()?.webTheme?.[colorScheme()].colors.status.info ?? token('foreground') : token(goal()?.status === 'complete' ? 'success' : 'muted-foreground')} />
        <Button testID="chat-goal-details" class="flex-1 min-w-0 min-h-8 flex-row items-center" accessibilityLabel={t('chat.goal.row.aria')} onPress={() => { if (props.active) props.onOpenChange(true); }}><Text class="flex-1 text-foreground" style={{ ...nativeChatTextStyle('uiLabel'), numberOfLines: 1, textAlign: 'left' }}>{goal()?.objective.split(/\r?\n/, 1)[0]}</Text></Button>
        <GoalRowStatus goal={goal()} visible={props.active && !props.open} />
        <If when={goal()?.status !== 'complete'}>
          <Button testID="chat-goal-toggle" class="size-10 items-center justify-center rounded-lg active:bg-accent disabled:opacity-40"
            accessibilityLabel={t(goal()?.status === 'active' ? 'chat.goal.action.pause' : 'chat.goal.action.resume')}
            style={{ flexShrink: 0 }} disabled={state().busy || !props.active} onPress={() => { void props.owner.controller.toggle(); }}>
            <Icon name={goal()?.status === 'active' ? 'pause' : 'play'} size={16} />
          </Button>
        </If>
      </View>
    </If>
    <If when={props.renderPanel !== false}>
      <NativeGoalPanel owner={props.owner} open={props.open} active={props.active} onClose={() => props.onOpenChange(false)} notification={props.notification} />
    </If>
  </If>;
}

export function NativeGoalPanel(props: { owner: NativeGoalOwner; open: boolean; active: boolean; onClose: () => void; notification?: ToastMessage | null }) {
  const state = props.owner.state, goal = () => state().goal;
  const editing = signal<NativeGoal | null>(null);
  const close = () => { editing.set(null); props.onClose(); };
  const run = async (operation: () => Promise<string>) => { if (await operation() === 'acknowledged') props.onClose(); };
  return <Sheet open={props.open && props.active} detents={[.98]} viewportDetents closeOnSwipe onOpenChange={e => { if (!e.open) close(); }} popupClass="bg-background rounded-t-3xl" backdropClass="bg-background/50">
    <If when={props.open && props.active}><View class="flex-1 px-5 pt-3 gap-4">
      <View class="flex-row items-center gap-2"><Text class="flex-1 text-2xl font-semibold text-foreground">{t('chat.goal.dialog.titleManage')}</Text><Button testID="chat-goal-panel-close" class={navigationIconActionClass('sheet')} accessibilityLabel={t('mobile.surface.closeAria')} onPress={close}><Icon name="close" size={18} /></Button></View>
      <If when={!!editing() && !!goal()}><Scroll class="flex-1" keyboardShouldPersistTaps="handled"><GoalEditor owner={props.owner} base={editing()!} done={() => editing.set(null)} /></Scroll></If>
      <If when={!!goal() && !editing()}>
        <Scroll testID="chat-goal-panel" class="flex-1" contentClass="gap-4 pb-2">
          <View selectable><Text class="text-foreground" style={{ fontSize: 17, lineHeight: 26 }}>{goal()?.objective}</Text></View>
          <If when={goal()?.status !== 'complete'}><Button testID="chat-goal-panel-edit" class={action} style={{ minHeight: 48, paddingHorizontal: 16 }} disabled={state().busy} onPress={() => editing.set(goal())}><Text class="text-foreground" style={{ fontSize: 17 }}>{t('chat.goal.action.edit')}</Text></Button></If>
          <If when={!!goal()?.reason}><View selectable><Text class="text-sm text-muted-foreground">{goal()?.reason === 'verification_failed' ? t('chat.goal.verificationFailed') : goal()?.reason}</Text></View></If>
        </Scroll>
        <View class="flex-row items-center justify-between"><Text class="text-sm text-muted-foreground">{goal() ? statusLabel(goal()!.status) : ''}</Text><GoalElapsed goal={goal()} visible={props.active && props.open} detail /></View>
        <View class="flex-row justify-end gap-2" style={{ paddingBottom: keyboardFrame().height > 0 ? 20 : Math.max(20, safeArea().bottom) }}>
          <If when={goal()?.status !== 'complete'}><Button testID="chat-goal-panel-toggle" class={action} style={{ minHeight: 48, paddingHorizontal: 16 }} disabled={state().busy} onPress={() => { void run(props.owner.controller.toggle); }}><Text class="text-foreground" style={{ fontSize: 17 }}>{t(goal()?.status === 'active' ? 'chat.goal.action.pause' : 'chat.goal.action.resume')}</Text></Button></If>
          <Button testID="chat-goal-panel-clear" class="px-4 flex-row items-center justify-center rounded-xl bg-destructive/10 active:bg-destructive/20 disabled:opacity-40" style={{ minHeight: 48 }} disabled={state().busy} onPress={() => { void run(props.owner.controller.clear); }}><Text class="text-destructive" style={{ fontSize: 17 }}>{t('chat.goal.action.clear')}</Text></Button>
        </View>
      </If>
      <NativeToast testID="chat-goal-panel-toast" message={props.notification ?? null} />
    </View></If>
  </Sheet>;
}
