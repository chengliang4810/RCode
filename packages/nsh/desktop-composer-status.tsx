import { computed, effect, List, Text, untracked, View, windowSize, type JSX } from 'nsh';
import { Button, Popover } from 'nsh/base';
import { NativeChangesSheet } from './chat-changes';
import type { ChangesGenerationContext } from './chat-changes-generation';
import type { NativeDiffLayoutPreference } from './chat-changes-layout';
import type { ChangesSource } from './chat-changes-model';
import { workspaceChangesDirectories } from './chat-changes-owner';
import { createNativeChatStatusPopovers, NativeTaskList, NativeTaskProgress } from './chat-tasks';
import { summarizeTasks, type NativeTask } from './chat-tasks-model';
import { createDesktopComposerChanges } from './desktop-composer-status-model';
import { bindDesktopEscapeBlocker } from './desktop-abort-escape';
import { DESKTOP_BTN_TRANSITION, DESKTOP_SOLID_ACTIVE_STYLE, desktopFloatingPillHoverStyle } from './desktop-motion';
import { useDesktopWindowState, useDesktopWindowActions } from './desktop-state';
import { DESKTOP_GLASS_POPOVER_FADE_CLASS, DESKTOP_GLASS_POPOVER_TRANSITION, desktopGlassDividerColor, desktopGlassHoverFill, desktopGlassPillStyle, desktopGlassPopoverStyle, desktopPalette } from './desktop-theme';
import { NativeFileTypeIcon } from './file-type-icon';
import { Icon } from './Icon';
import { t } from './i18n';
import { createStore } from './kit';
import type { ChatTarget } from './model';
import { epoch } from './state';
import { NativeShimmerText } from './text-motion';

const FILE_ROW_HEIGHT = 28;
const FILE_LIST_MAX_HEIGHT = 320;
const STATUS_ROW_PADDING_HORIZONTAL = 8;
const STATUS_ROW_TRAY_PADDING_HORIZONTAL = 20;

type Props = {
  target: ChatTarget;
  workspaceDirectories: readonly string[];
  active: boolean;
  todos: readonly NativeTask[];
  liveWorking: boolean;
  /** The one owner of both composer popovers. */
  popovers: ReturnType<typeof createNativeChatStatusPopovers>;
  /** Whether the docked queue/goal tray is shown directly below this row. */
  trayOpen?: boolean;
  /** A mini chat window has no workbench, so diffs stay in the Changes sheet. */
  miniChat?: boolean;
  generationContext?: ChangesGenerationContext;
  diffLayoutPreference?: NativeDiffLayoutPreference | null;
  onOpenPreview?: (path: string, line?: number, directory?: string) => void;
};

/** Desktop counterpart of Web `StatusRow`: pending changes on the left, tasks on the right. */
export function DesktopComposerStatus(props: Props) {
  const scope = computed(() => ({
    directory: props.target.directory,
    directories: workspaceChangesDirectories(props.target.directory, props.workspaceDirectories),
  }));
  return (
    <Each of={[scope()]} key={s => JSON.stringify([epoch(), s.directory, s.directories])}>
      {s => <DesktopComposerStatusScope options={props} directory={s().directory} directories={s().directories} />}
    </Each>
  );
}

function pillStyle() {
  return {
    ...desktopGlassPillStyle(999),
    height: 26,
    minWidth: 0,
    paddingHorizontal: 10,
    flexDirection: 'row' as const,
    alignItems: 'center' as const,
    gap: 6,
    ...DESKTOP_BTN_TRANSITION,
  };
}

function StatusPopover(props: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  align: 'start' | 'end';
  width: number;
  trigger: JSX.Element;
  children: JSX.Element;
}) {
  return (
    <Popover
      open={props.open}
      placement="top"
      align={props.align}
      offset={6}
      margin={12}
      closeOnEscape
      closeOnPressOutside
      onOpenChange={e => props.onOpenChange(e.open)}
      popupStyle={{
        ...desktopGlassPopoverStyle(14),
        width: props.width,
        maxWidth: '90%',
        overflow: 'hidden',
        flexDirection: 'column',
        ...DESKTOP_GLASS_POPOVER_TRANSITION,
      }}
      popupStartingClass={DESKTOP_GLASS_POPOVER_FADE_CLASS}
      popupEndingClass={DESKTOP_GLASS_POPOVER_FADE_CLASS}
      trigger={props.trigger}
    >
      <If when={props.open}>{props.children}</If>
    </Popover>
  );
}

function ChangeStats(props: { insertions: number; deletions: number }) {
  return (
    <>
      <If when={props.insertions > 0}>
        <Text style={{ flexShrink: 0, fontSize: 11, fontFamily: 'monospace', color: desktopPalette().success }}>{`+${props.insertions}`}</Text>
      </If>
      <If when={props.deletions > 0}>
        <Text style={{ flexShrink: 0, fontSize: 11, fontFamily: 'monospace', color: desktopPalette().error }}>{`−${props.deletions}`}</Text>
      </If>
    </>
  );
}

function DesktopComposerStatusScope(context: { options: Props; directory: string; directories: readonly string[] }) {
  const { desktopOpenFileDiff, desktopOpenWorkingDiff, desktopState } = useDesktopWindowActions();
  const props = context.options;
  const p = () => desktopPalette();
  const popovers = props.popovers;
  const [ui, setUi] = createStore({ pickingRepository: false, sheet: null as Extract<ChangesSource, { kind: 'workspace' }> | null, width: 0 });
  const changesOpen = () => popovers.opened() === 'changes' && props.active;
  const tasksOpen = () => popovers.opened() === 'tasks' && props.active;
  const changes = createDesktopComposerChanges({
    directory: context.directory,
    workspaceDirectories: context.directories,
    current: () => props.active,
    expanded: changesOpen,
    busy: () => props.liveWorking,
    writeRevision: () => desktopState.gitStatusRevision(),
    revalidateRevision: () => desktopState.gitRevalidateRevision(),
  });
  const tasks = computed(() => summarizeTasks(props.todos, props.liveWorking));
  const activeTask = () => tasks().visible[tasks().activeIndex]?.content ?? '';
  const inset = () => props.trayOpen ? STATUS_ROW_TRAY_PADDING_HORIZONTAL : STATUS_ROW_PADDING_HORIZONTAL;
  // The composer can be a narrow split pane inside a wide window. Keep both
  // triggers mounted and move secondary text into their existing popovers.
  const compact = () => ui.width() > 0 && ui.width() - inset() * 2 < 408 && changes.summary().count > 0 && tasks().show;
  const countStyle = () => ({
    flexShrink: 0, fontSize: 11, color: p().mutedForeground,
    fontVariant: ['tabular-nums'] as ['tabular-nums'], textAlign: 'right' as const,
    minWidth: String(tasks().total).length * 14 + 5,
  });
  const fileCount = () => {
    const count = changes.summary().count;
    return t(count === 1 ? 'chat.pendingChanges.fileCountSingle' : 'chat.pendingChanges.fileCountPlural', { count });
  };
  const fileKeys = computed(() => changes.files().map(file => file.key));
  const filesByKey = computed(() => new Map(changes.files().map(file => [file.key, file])));
  const maximumTasksHeight = computed(() => Math.min(352, windowSize().height * 0.5));

  // A surface that lost its content must not reopen by itself when content returns.
  effect(() => { if (changes.summary().count === 0) untracked(() => popovers.changes(false)); });
  effect(() => { if (!tasks().show) untracked(() => popovers.tasks(false)); });
  effect(() => { if (!props.active) untracked(() => setUi('sheet', null)); });
  const currentWinState = useDesktopWindowState();
  bindDesktopEscapeBlocker(() => currentWinState.windowId, () => ui.sheet() !== null);

  // The sheet reuses these owners, so it opens on a status that can already authorize writes.
  const openSheet = (directory: string) => setUi('sheet', {
    kind: 'workspace',
    directory,
    workspaceDirectories: changes.directories,
  });
  const openFile = (key: string) => {
    const file = filesByKey().get(key);
    if (!file || !props.active) return;
    popovers.close();
    if (!props.miniChat) {
      desktopOpenFileDiff(file.directory, file.path, file.staged);
      return;
    }
    openSheet(file.directory);
    void changes.workspace.owners.get(file.directory)?.reader.select(file.path, file.staged);
  };
  const changedDirectories = computed(() => [...new Set(changes.files().map(file => file.directory))]);
  effect(() => { if (!changesOpen()) setUi('pickingRepository', false); });
  const openRepository = (directory: string) => {
    if (!props.active) return;
    const files = changes.files().filter(file => file.directory === directory);
    if (!files.length) return;
    const label = changes.labels?.get(directory);
    const title = t('chat.workStatus.compact.changes');
    popovers.close();
    desktopOpenWorkingDiff(directory, label ? `${title} · ${label}` : title, files.every(file => file.staged));
  };
  const openCommit = () => {
    if (!props.active) return;
    if (props.miniChat) {
      popovers.close();
      openSheet(context.directory);
      return;
    }
    const directories = changedDirectories();
    if (ui.pickingRepository() || directories.length > 1) setUi('pickingRepository', !ui.pickingRepository());
    else if (directories.length === 1) openRepository(directories[0]);
  };

  return (
    <>
      <If when={changes.summary().count > 0 || tasks().show}>
        <View
          testID="desktop-composer-status-row"
          onLayout={event => setUi('width', event.bounds.size.width)}
          style={{
            width: '100%',
            flexDirection: 'row',
            alignItems: 'center',
            justifyContent: 'space-between',
            gap: 8,
            paddingHorizontal: inset(),
            paddingBottom: 6,
            pointerEvents: 'box-none',
          }}
        >
          <View style={{ minWidth: 0, flexShrink: 1, maxWidth: compact() ? '52%' : '100%', flexDirection: 'row' }}>
            <If when={changes.summary().count > 0}>
              <StatusPopover
                open={changesOpen()}
                align="start"
                width={420}
                onOpenChange={open => {
                  if (!open) { popovers.changes(false); return; }
                  if (!props.active) return;
                  popovers.changes(true);
                  changes.refresh();
                }}
                trigger={
                  <View
                    testID="desktop-composer-changes"
                    role="button"
                    accessibilityLabel={`${fileCount()} ${t('chat.pendingChanges.changedInWorkspace')}`}
                    accessibilityState={{ expanded: changesOpen() }}
                    style={pillStyle()}
                    hoverStyle={desktopFloatingPillHoverStyle()}
                    activeStyle={DESKTOP_SOLID_ACTIVE_STYLE}
                  >
                    <Icon name="file-edit" size={13} color={p().mutedForeground} />
                    <Text style={{ flexShrink: 1, minWidth: 0, fontSize: 12, fontVariant: ['tabular-nums'], color: p().foreground, numberOfLines: 1 }}>{compact() ? changes.summary().count : fileCount()}</Text>
                    <If when={!compact()}><ChangeStats insertions={changes.summary().insertions} deletions={changes.summary().deletions} /></If>
                    <Icon name={changesOpen() ? 'arrow-up-s' : 'arrow-down-s'} size={13} color={p().mutedForeground} />
                  </View>
                }
              >
                <View testID="desktop-composer-changes-popover" style={{ flexDirection: 'column', padding: 6, gap: 4 }}>
                  <View style={{ flexDirection: 'row', alignItems: 'center', gap: 6, paddingLeft: 8, paddingBottom: 4, borderBottomWidth: 0.5, borderBottomColor: desktopGlassDividerColor() }}>
                    <Text style={{ flexShrink: 1, minWidth: 0, fontSize: 12, fontWeight: '600', color: p().foreground, numberOfLines: 1 }}>{fileCount()}</Text>
                    <ChangeStats insertions={changes.summary().insertions} deletions={changes.summary().deletions} />
                    <View style={{ flex: 1 }} />
                    <Button
                      testID="desktop-composer-changes-commit"
                      accessibilityLabel={t(ui.pickingRepository() ? 'header.actions.backAria' : 'gitView.commit.commit')}
                      style={{ height: 24, paddingHorizontal: 8, borderRadius: 6, flexDirection: 'row', alignItems: 'center', gap: 4, ...DESKTOP_BTN_TRANSITION }}
                      hoverStyle={{ backgroundColor: desktopGlassHoverFill() }}
                      onPress={openCommit}
                    >
                      <Icon name={ui.pickingRepository() ? 'arrow-left' : 'git-commit'} size={13} color={p().mutedForeground} />
                      <Text style={{ fontSize: 12, color: p().foreground }}>{t(ui.pickingRepository() ? 'header.actions.backAria' : 'gitView.commit.commit')}</Text>
                    </Button>
                  </View>
                  <If when={changes.failed().length > 0}>
                    <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8, paddingHorizontal: 8 }}>
                      <Text role="alert" style={{ flex: 1, minWidth: 0, fontSize: 11, color: p().mutedForeground, numberOfLines: 2 }}>
                        {changes.labels
                          ? `${changes.failed().map(directory => changes.labels?.get(directory) ?? directory).join(', ')}: ${t('gitView.toast.refreshRepositoryFailed')}`
                          : t('gitView.toast.refreshRepositoryFailed')}
                      </Text>
                      <Button
                        testID="desktop-composer-changes-retry"
                        style={{ height: 22, paddingHorizontal: 8, borderRadius: 5, justifyContent: 'center', ...DESKTOP_BTN_TRANSITION }}
                        hoverStyle={{ backgroundColor: desktopGlassHoverFill() }}
                        onPress={changes.retry}
                      >
                        <Text style={{ fontSize: 11, color: p().foreground }}>{t('common.actionRetry')}</Text>
                      </Button>
                    </View>
                  </If>
                  <If when={ui.pickingRepository()}>
                    <List
                      testID="desktop-composer-commit-repositories"
                      each={changedDirectories()}
                      keyExtractor={directory => directory}
                      style={{ height: Math.min(FILE_LIST_MAX_HEIGHT, changedDirectories().length * FILE_ROW_HEIGHT) }}
                    >
                      {directory => (
                        <Button
                          testID={`desktop-composer-commit-repo-${directory()}`}
                          tooltip={directory()}
                          style={{ height: FILE_ROW_HEIGHT, paddingHorizontal: 8, borderRadius: 6, flexDirection: 'row', alignItems: 'center', gap: 8 }}
                          hoverStyle={{ backgroundColor: desktopGlassHoverFill() }}
                          onPress={() => openRepository(directory())}
                        >
                          <Icon name="folder" size={14} color={p().mutedForeground} />
                          <Text style={{ flex: 1, minWidth: 0, fontSize: 12, color: p().foreground, numberOfLines: 1, textOverflow: 'ellipsis-middle' }}>
                            {changes.labels?.get(directory()) ?? directory()}
                          </Text>
                          <Icon name="arrow-right-s" size={14} color={p().mutedForeground} />
                        </Button>
                      )}
                    </List>
                  </If>
                  <If when={!ui.pickingRepository()}>
                  <List
                    testID="desktop-composer-changes-list"
                    each={fileKeys()}
                    keyExtractor={key => key}
                    style={{ height: Math.min(FILE_LIST_MAX_HEIGHT, fileKeys().length * FILE_ROW_HEIGHT) }}
                  >
                    {key => {
                      const file = () => filesByKey().get(key());
                      return (
                        <Button
                          testID={`desktop-composer-change-${file()?.displayPath ?? ''}`}
                          style={{ height: FILE_ROW_HEIGHT, width: '100%', paddingHorizontal: 8, borderRadius: 6, flexDirection: 'row', alignItems: 'center', gap: 8, ...DESKTOP_BTN_TRANSITION }}
                          hoverStyle={{ backgroundColor: desktopGlassHoverFill() }}
                          onPress={() => openFile(key())}
                        >
                          <NativeFileTypeIcon path={file()?.path ?? ''} size={14} />
                          <Text style={{ flex: 1, minWidth: 0, fontSize: 12, color: p().foreground, numberOfLines: 1, textOverflow: 'ellipsis-middle' }}>
                            {file()?.displayPath ?? ''}
                          </Text>
                          <ChangeStats insertions={file()?.insertions ?? 0} deletions={file()?.deletions ?? 0} />
                        </Button>
                      );
                    }}
                  </List>
                  </If>
                </View>
              </StatusPopover>
            </If>
          </View>
          <View style={{ minWidth: 0, flexShrink: 1, maxWidth: '60%', flexDirection: 'row', justifyContent: 'flex-end' }}>
            <If when={tasks().show}>
              <StatusPopover
                open={tasksOpen()}
                align="end"
                width={360}
                onOpenChange={open => { if (!open || props.active) popovers.tasks(open); }}
                trigger={
                  <View
                    testID="desktop-composer-tasks"
                    role="button"
                    accessibilityLabel={t('chat.statusRow.summary.activeLeft', { active: tasks().active, left: tasks().left })}
                    accessibilityState={{ expanded: tasksOpen() }}
                    style={pillStyle()}
                    hoverStyle={desktopFloatingPillHoverStyle()}
                    activeStyle={DESKTOP_SOLID_ACTIVE_STYLE}
                  >
                    <NativeTaskProgress completed={tasks().completed} total={tasks().total} spinning={tasks().spinning} active={props.active} size={14} color={p().foreground} />
                    <If when={!compact()}><NativeShimmerText
                      active={tasks().spinning && props.active}
                      text={activeTask() || t('chat.statusRow.tasksTitle')}
                      shimmerBaseColor={p().mutedForeground}
                      highlightColor={p().foreground}
                      style={{ flexShrink: 1, minWidth: 0, maxWidth: 240, fontSize: 12, color: p().foreground, numberOfLines: 1, textOverflow: 'ellipsis' }}
                    /></If>
                    <Text style={countStyle()}>{`${tasks().completed}/${tasks().total}`}</Text>
                    <Icon name={tasksOpen() ? 'arrow-up-s' : 'arrow-down-s'} size={13} color={p().mutedForeground} />
                  </View>
                }
              >
                <View testID="desktop-composer-tasks-popover" style={{ flexDirection: 'column', padding: 8, gap: 6 }}>
                  <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8, paddingHorizontal: 6 }}>
                    <NativeTaskProgress completed={tasks().completed} total={tasks().total} spinning={tasks().spinning} active={props.active} size={14} color={p().foreground} />
                    <Text style={{ flex: 1, minWidth: 0, fontSize: 12, fontWeight: '600', color: p().foreground }}>{t('chat.workStatus.todos.title')}</Text>
                    <Text style={countStyle()}>{`${tasks().completed}/${tasks().total}`}</Text>
                  </View>
                  <NativeTaskList summary={tasks()} maximumHeight={maximumTasksHeight()} />
                </View>
              </StatusPopover>
            </If>
          </View>
        </View>
      </If>
      <If when={ui.sheet() !== null}>
        <NativeChangesSheet
          source={ui.sheet()!}
          workspace={changes.workspace}
          open
          active={props.active}
          generationContext={props.generationContext}
          diffLayoutPreference={props.diffLayoutPreference}
          onClose={() => setUi('sheet', null)}
          onOpenPreview={props.onOpenPreview}
        />
      </If>
    </>
  );
}
