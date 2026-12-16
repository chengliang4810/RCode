import { createDesktopContextMenu, type DesktopContextMenuItem } from './desktop-context-menu';
import { desktopWindowAcceptsKeys } from './desktop-window-keyboard';
import { batch, cleanup, computed, effect, Image, keymap, lifecycle, openUrl, platform, Scroll, signal, Text, untracked, View, WebView, windowSize, type ScrollRef, type Bounds, type JSX, type Point, type ViewRef } from 'nsh';
import { token } from './appearance-colors';
import {
  Button,
  DiffView,
  Editor,
  Input,
  Popover,
  ResizablePanel,
  ResizablePanelGroup,
  type DiffHunk,
  type DiffViewRef,
  type EditorDecoration,
  type EditorPosition,
  type EditorRef,
} from 'nsh/base';
import { getLanguageFromExtension, isImageFile } from './shared/lib/toolHelpers';
import { DesktopContextUsagePane } from './desktop-context-usage';
import {
  computeDesktopTurnSourceKey,
  findMatchingDiffFile,
  hasUsableDiffBody,
  isCompleteTurnSource,
  isEmptyDiffContent,
  matchesDiffFilePath,
  relativeDiffPath,
} from './desktop-diff-core';
import { desktopDrop } from './desktop-drop';
import { TerminalSlot } from './desktop-terminal-layer';
import { DesktopFilesTreePane } from './desktop-files-tree';
import { nativeAgentPaletteTokens, nativeAppearance, nativeChatTextStyle } from './appearance';
import { nativeDiffLayout } from './chat-changes-layout';
import {
  changeGroups,
  changesSnapshot,
  HistoricalDiffUnavailable,
  nativeChangeLocation,
  nativeSourceHunks,
  sameChangesSnapshot,
  type ChangesSnapshot,
  type HistoricalChange,
} from './chat-changes-model';
import { showNativeConfirm } from './confirm-dialog';
import { deviceAppearance } from './device-appearance';
import { NativeFileTypeIcon } from './file-type-icon';
import { Icon } from './Icon';
import { t } from './i18n';
import {
  createActive,
  createInterval,
  createMutation,
  createQuery,
  createRuntimeEvent,
  createScopeLane,
  createStore,
  queryClient,
  type ScopeLaneRequest,
} from './kit';
import { NativeMessageText } from './message-text';
import { id as generateId, nameOf, record, text, unwrap } from './model';
import { NativeContentImage } from './native-image-preview';
import { createChangesOwner, matchGitRelevantRuntimeEvent } from './chat-changes-owner';
import { NativeWorkspaceChanges, type WorkspaceDiffControls } from './chat-changes-workspace';
import { resolveResourceLink } from './resources';
import { type ResourceContent } from './resources-model';
import {
  classifyDesktopFilePreviewKind,
  desktopFileWriteErrorKey,
  isDesktopLocalMachineConnection,
  loadDesktopFileContent,
  saveDesktopFileContent,
  saveDesktopFileDownload,
  type DesktopLoadedFile,
} from './desktop-file-preview';
import { editorText, encodeEditorText, editorCopyText } from './desktop-editor-text';
import { bindResourceRead } from './resources-request';
import { native, query, sessionPath } from './runtime';
import { app } from './state';
import { createLazyComponent } from './lazy-component';
import type { DesktopChatProps } from './desktop-chat';
import {
  mapBrowserProxyUrlToDisplay,
  mapDisplayUrlToProxyUrl,
  normalizeDesktopBrowserUrl,
  parseLoopbackHttpUrl,
} from './desktop-browser-url';
import {
  desktopChatSessionScopeKey,
  registerDesktopLifecycleHooks,
  useDesktopWindowState,
  type DesktopBrowserContextTab,
  type DesktopContextTab,
  type DesktopDiffContextTab,
  type DesktopDiffScope,
  useDesktopWindowActions,
} from './desktop-state';
import {
  DESKTOP_RETAINED_WORKBENCH_INACTIVE_MAX,
  EMPTY_DESKTOP_RETAINED_WORKBENCH_TAB_POOL,
  evictDesktopRetainedWorkbenchTab,
  reconcileDesktopRetainedWorkbenchTabs,
  type DesktopRetainedWorkbenchTabPoolState,
} from './desktop-workbench-pool';
import {
  DESKTOP_BTN_TRANSITION,
  DESKTOP_CLOSE_ACTIVE_STYLE,
  DESKTOP_ICON_SPRING_ACTIVE_STYLE,
  DESKTOP_SOLID_ACTIVE_STYLE,
  DESKTOP_SPLIT_HANDLE_CLASS,
  DESKTOP_SPLIT_THUMB_CLASS,
  DesktopSpinner,
  DesktopSpringRefreshIcon,
  desktopCloseButtonHoverStyle,
  desktopIconSpringHoverStyle,
  desktopSpringTransition,
} from './desktop-motion';
import {
  DESKTOP_GEOMETRY,
  desktopColorWithAlpha,
  desktopElevatedPaneStyle,
  desktopGlassDividerColor,
  desktopGlassHoverFill,
  desktopGlassInsetFill,
  desktopGlassPopoverStyle,
  desktopGlassToolbarCapsuleStyle,
  desktopPalette,
  desktopInterfaceFont,
} from './desktop-theme';
import { DesktopFilePreviewError, DesktopGitCleanEmpty } from './desktop-illustrations';
import { desktopLeftControlsClearance, rightPanelControlsInset } from './desktop-titlebar';
import {
  DesktopBtwTabContent,
  desktopCanOpenBtw,
  desktopOpenBtw,
} from './desktop-btw';
import {
  anchorBoundsFromEditorRange,
  createDesktopDiffSelectionController,
  createDesktopTextSelectionController,
  DESKTOP_SELECTION_CLEAR_DELAY_MS,
  DESKTOP_SELECTION_MENU_RELEASE_DELAY_MS,
  DesktopSelectionActionMenu,
  desktopAddConversationQuote,
  dismissDesktopSelection,
  formatCodeSelectionQuote,
  isPointInsideMeasuredRect,
  normalizeEditorSelectionRange,
  registerDesktopSelection,
  unregisterDesktopSelection,
} from './desktop-selection';

function desktopEditorFontSize(): number {
  const local = nativeAppearance.desktop?.()?.preferences().editorFontSize;
  if (typeof local === 'number') return local;
  const dev = deviceAppearance();
  if (dev && typeof dev.editorFontSize === 'number' && Number.isFinite(dev.editorFontSize) && dev.editorFontSize > 0) {
    return dev.editorFontSize;
  }
  const codePct = nativeAppearance.current()?.codeFontSize;
  if (typeof codePct === 'number' && Number.isFinite(codePct) && codePct > 0) {
    return Math.max(9, Math.min(32, Math.round((13 * codePct) / 100)));
  }
  return 13;
}

function desktopDiffFontSize(): number {
  const codePct = nativeAppearance.current()?.codeFontSize ?? deviceAppearance()?.codeFontSize;
  if (typeof codePct === 'number' && Number.isFinite(codePct) && codePct > 0) {
    return Math.max(9, Math.min(32, Math.round((12 * codePct) / 100)));
  }
  const dev = deviceAppearance();
  if (dev && typeof dev.editorFontSize === 'number' && Number.isFinite(dev.editorFontSize) && dev.editorFontSize > 0) {
    return dev.editorFontSize;
  }
  return 12;
}

function preferredDiffLayout(): 'unified' | 'split' {
  return nativeDiffLayout(nativeAppearance.current()?.diffLayoutPreference, windowSize().width, false);
}

function basename(filePath: string): string {
  const norm = filePath.replace(/\\/g, '/').replace(/\/+$/, '');
  const idx = norm.lastIndexOf('/');
  return idx >= 0 ? norm.slice(idx + 1) : norm;
}

function guessLanguage(filePath: string): string | undefined {
  const name = basename(filePath);
  if (!name) return undefined;
  return getLanguageFromExtension(name) ?? undefined;
}

function desktopConnKey(): string {
  const conn = app.connection();
  return conn ? `${conn.id}:${conn.url}:${conn.authorizationID ?? ''}` : 'none';
}

function WorkbenchIconButton(props: {
  testID?: string;
  accessibilityLabel: string;
  size?: number;
  radius?: number;
  selected?: boolean;
  glass?: boolean;
  disabled?: boolean;
  opacity?: number;
  backgroundColor?: string;
  activeBackground?: string;
  onPress: () => void;
  children?: JSX.Element;
}) {
  const p = () => desktopPalette();
  const dim = () => props.size ?? 24;
  return (
    <Button
      testID={props.testID}
      disabled={props.disabled}
      accessibilityLabel={props.accessibilityLabel}
      style={{
        width: dim(),
        height: dim(),
        borderRadius: props.radius ?? 6,
        backgroundColor: props.selected ? p().selection : (props.backgroundColor ?? 'transparent'),
        alignItems: 'center',
        justifyContent: 'center',
        ...(props.opacity !== undefined ? { opacity: props.opacity } : {}),
        ...desktopSpringTransition(),
      }}
      hoverStyle={desktopIconSpringHoverStyle(props.selected ? p().selection : props.glass ? desktopGlassHoverFill() : p().hover)}
      activeStyle={props.activeBackground ? { backgroundColor: props.activeBackground, ...DESKTOP_ICON_SPRING_ACTIVE_STYLE } : DESKTOP_ICON_SPRING_ACTIVE_STYLE}
      onPress={props.onPress}
    >
      {props.children}
    </Button>
  );
}

function WorkbenchCenterState(props: { text?: string; spinner?: boolean; padding?: number; fontSize?: number }) {
  const p = () => desktopPalette();
  return (
    <View
      style={{
        flex: 1,
        alignItems: 'center',
        justifyContent: 'center',
        ...(props.padding !== undefined ? { padding: props.padding } : {}),
      }}
    >
      <If when={props.spinner === true}>
        <DesktopSpinner name="loader-4" size={16} color={p().mutedForeground} spinning />
      </If>
      <If when={!!props.text}>
        <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: props.fontSize ?? 13, color: p().mutedForeground }}>{props.text}</Text>
      </If>
    </View>
  );
}

function DiffStatBadges(props: { insertions: number; deletions: number }) {
  return (
    <If when={props.insertions > 0 || props.deletions > 0}>
      <View style={{ flexDirection: 'row', alignItems: 'center', gap: 4, flexShrink: 0 }}>
        <If when={props.insertions > 0}>
          <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 11, color: String(token('success')) }}>+{props.insertions}</Text>
        </If>
        <If when={props.deletions > 0}>
          <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 11, color: String(token('destructive')) }}>-{props.deletions}</Text>
        </If>
      </View>
    </If>
  );
}

const DESKTOP_GIT_LOCAL_POLL_MS = 5_000;
const DESKTOP_GIT_REMOTE_POLL_MS = 10_000;

function desktopGitPollIntervalMs(): number {
  return isDesktopLocalMachineConnection(app.connection())
    ? DESKTOP_GIT_LOCAL_POLL_MS
    : DESKTOP_GIT_REMOTE_POLL_MS;
}

export function DesktopGitDirectoryChanges(props: {
  workingTab?: () => DesktopDiffContextTab;
  directory: string;
  visible?: () => boolean;
}) {
  const { desktopBumpGitStatus, desktopOpenFileDiff, desktopState } = useDesktopWindowActions();
  const alive = createActive(undefined, false);
  const isVisible = () => (props.visible ? props.visible() : true);
  const desktopWindow = useDesktopWindowState();
  const isForegroundFocused = () =>
    alive() && isVisible() && desktopWindow.windowFocused() && lifecycle() === 'active';
  const owner = createChangesOwner(
    { kind: 'workspace', directory: props.directory },
    alive,
  );

  // Track external gitStatusRevision bumps vs. self-initiated bumps so we never
  // double-refetch our own reader, and defer hidden refreshes until visible again.
  let lastSeenGitRev = untracked(desktopState.gitStatusRevision);
  let lastSeenRevalidateRev = untracked(desktopState.gitRevalidateRevision);
  let wasVisible = untracked(isVisible);
  let pendingExternalRefresh = false;
  let pendingSilentRevalidate = false;
  const externalRefreshRev = signal(0);

  const bumpSiblingGitStatus = () => {
    desktopBumpGitStatus();
    lastSeenGitRev = untracked(desktopState.gitStatusRevision);
  };

  const revalidateSilently = () => {
    const reader = owner.reader;
    if (!reader.current() || reader.state().loading) return;
    void reader.refresh({ silent: true }).then(changed => {
      if (changed && untracked(alive)) {
        bumpSiblingGitStatus();
      }
    });
  };

  effect(() => {
    const rev = desktopState.gitStatusRevision();
    const visibleNow = isVisible();
    const revealed = !wasVisible && visibleNow;
    wasVisible = visibleNow;
    if (rev !== lastSeenGitRev) {
      lastSeenGitRev = rev;
      pendingExternalRefresh = true;
    }
    if (!visibleNow) return;
    if (pendingExternalRefresh) {
      pendingExternalRefresh = false;
      pendingSilentRevalidate = false;
      untracked(() => externalRefreshRev.set(externalRefreshRev() + 1));
      return;
    }
    if (revealed || pendingSilentRevalidate) {
      pendingSilentRevalidate = false;
      untracked(revalidateSilently);
    }
  });

  effect(() => {
    const rev = desktopState.gitRevalidateRevision();
    if (rev === lastSeenRevalidateRev) return;
    lastSeenRevalidateRev = rev;
    if (untracked(isVisible)) {
      untracked(revalidateSilently);
    } else {
      pendingSilentRevalidate = true;
    }
  });

  createRuntimeEvent(
    {
      key: 'global',
      debounceMs: 200,
      active: alive,
      match: event => matchGitRelevantRuntimeEvent(event, [props.directory], props.directory).matched,
    },
    () => {
      if (untracked(isVisible)) revalidateSilently();
      else pendingSilentRevalidate = true;
    },
  );

  // Lightweight conditional (?since=<rev>) background check while visibly focused
  // so external commits (e.g. side-by-side or integrated terminal) refresh reliably.
  createInterval(
    revalidateSilently,
    () => (isForegroundFocused() ? desktopGitPollIntervalMs() : false),
    { active: isForegroundFocused },
  );

  return (
    <View testID={props.workingTab ? 'desktop-working-changes' : undefined} style={{ flex: 1, minHeight: 0 }}>
      {/* The panel captures its reader, so a replaced reader needs a fresh panel. */}
      <Each of={[owner.reader]} key={reader => reader}>
        {current => {
          const reader = untracked(current);
          // A cached status from the composer is display-only; writes here need this reader's own read.
          untracked(() => {
            if (reader.current() && !reader.state().loading && !reader.state().snapshot) void reader.refresh();
          });
          return (
            <NativeWorkspaceChanges
              owner={owner}
              renderDiff={props.workingTab ? controls => (
                <DesktopDiffTabContent tab={props.workingTab!()} active={isVisible} workspace={{ owner, controls }} />
              ) : undefined}
              active={isVisible()}
              compact
              bottomInset={12}
              refreshRevision={externalRefreshRev}
              onMutationComplete={bumpSiblingGitStatus}
              onSelectFile={(filePath, staged) => {
                desktopOpenFileDiff(props.directory, filePath, staged);
              }}
            />
          );
        }}
      </Each>
    </View>
  );
}

function DesktopGitSidebarPane(props: {
  directory: string;
  visible: () => boolean;
}) {
  const scopeKey = () => `${desktopConnKey()}:${props.directory}`;
  return (
    <View testID="desktop-git-sidebar" style={{ flex: 1, flexDirection: 'column' }}>
      <If
        when={!!props.directory}
        else={() => <WorkbenchCenterState text={t('diffView.state.selectSessionDirectory')} padding={16} fontSize={12} />}
      >
        <Each of={props.directory ? [scopeKey()] : []} key={k => k}>
          {() => (
            <DesktopGitDirectoryChanges
              directory={props.directory}
              visible={props.visible}
            />
          )}
        </Each>
      </If>
    </View>
  );
}

async function confirmDiscardDesktopFile(windowId: string) {
  const result = await showNativeConfirm({
    windowId,
    title: t('filesView.unsaved.title'),
    description: t('sessions.scheduledTasks.workspace.confirm.discardChanges'),
    actions: [
      { id: 'cancel', label: t('settings.common.actions.cancel'), role: 'cancel' },
      { id: 'discard', label: t('filesView.unsaved.discard'), role: 'destructive' },
    ],
  });
  return result.action === 'discard';
}

function DesktopTaskLog(props: { session: string; task: string; active: () => boolean }) {
  const cursor = signal('tail');
  const following = signal(true);
  const running = signal(false);
  let scroll: ScrollRef | undefined;
  const lane = createScopeLane({ requireLifecycleActive: false });
  const page = createQuery<{ text: string; start: number; next: number; length: number }>({
    lane,
    active: props.active,
    key: () => ['task-log', props.session, props.task, cursor()],
    staleTime: 0,
    keepPreviousData: false,
    refetchInterval: () => props.active() && running() && following() ? 2000 : false,
    queryFn: async ({ request, current }) => {
      const path = '/api/session/' + encodeURIComponent(props.session) + '/commands/log/' + props.task + '/' + cursor();
      const row = record(unwrap(await request(path)));
      if (typeof row.text !== 'string' || typeof row.start !== 'number' || typeof row.next !== 'number' ||
          typeof row.length !== 'number' || typeof row.running !== 'boolean') throw new Error('Invalid log page');
      if (current()) running.set(row.running);
      return { text: row.text, start: row.start, next: row.next, length: row.length };
    },
  });
  function go(offset: string) {
    following.set(offset === 'tail');
    if (cursor() === offset) void page.refetch(true);
    else cursor.set(offset);
    if (offset === 'tail') scroll?.scrollToEnd({ animated: false });
    else scroll?.scrollTo({ x: 0, y: 0, animated: false });
  }
  const color = () => desktopPalette().mutedForeground;
  return <View testID="desktop-task-log" class="flex-1 min-h-0">
    <View class="flex-row items-center gap-1 px-2 py-1">
      <Text class="flex-1 text-xs text-muted-foreground">{t('chat.shell.log')}</Text>
      <WorkbenchIconButton accessibilityLabel={t('chat.shell.prev')} disabled={!page.data()?.start}
        onPress={() => go('before_' + page.data()?.start)}>
        <Icon name="arrow-up" size={14} color={color()} />
      </WorkbenchIconButton>
      <WorkbenchIconButton accessibilityLabel={t('chat.shell.next')} disabled={(page.data()?.next ?? 0) >= (page.data()?.length ?? 0)}
        onPress={() => go(String(page.data()?.next))}>
        <Icon name="arrow-down" size={14} color={color()} />
      </WorkbenchIconButton>
      <WorkbenchIconButton accessibilityLabel={t('chat.shell.follow')} selected={following()} onPress={() => go('tail')}>
        <Icon name="time" size={14} color={color()} />
      </WorkbenchIconButton>
    </View>
    <Scroll ref={v => { scroll = v; }} class="flex-1 min-h-0" onScroll={e => {
      if (cursor() === 'tail') following.set(e.contentSize.height - e.size.height - e.offset.y < 48);
    }}>
      <View class="p-3" onLayout={() => { if (following()) scroll?.scrollToEnd({ animated: false }); }}>
        <Text class="text-xs text-foreground">{page.error() ? t('common.unavailable') : page.data()?.text ?? ''}</Text>
      </View>
    </Scroll>
  </View>;
}

function DesktopFileTabContent(props: { tab: Extract<DesktopContextTab, { kind: 'file' }>; active: () => boolean }) {
  const log = /^task-log:([\w-]+):(run_[a-f0-9]{32})$/i.exec(props.tab.id);
  if (log) return <DesktopTaskLog session={log[1]} task={log[2]} active={props.active} />;
  const {
    owner,
    runInWindow,
    desktopBumpGitStatus,
    desktopOpenBrowserTab,
    desktopOpenFileAtLocation,
    desktopShowToast,
    desktopState,
  } = useDesktopWindowActions();
  const p = () => desktopPalette();
  const lane = createScopeLane({ requireLifecycleActive: false });
  const previewKind = computed(() => classifyDesktopFilePreviewKind(props.tab.path));
  const isMediaImage = computed(() => previewKind() === 'image');
  const isKnownSystemOpen = computed(() => previewKind() === 'system-open');
  const canOpenLocally = computed(() =>
    isDesktopLocalMachineConnection(app.connection()),
  );
  const [st, setSt] = createStore<{
    content: string;
    original: string;
    previewMarkdown: boolean;
    downloading: boolean;
    imageLoading: boolean;
    imageError: boolean;
    imageContent: ResourceContent | null;
  }>({
    content: '',
    original: '',
    previewMarkdown: false,
    downloading: false,
    imageLoading: false,
    imageError: false,
    imageContent: null,
  });
  const alive = createActive(undefined, false);

  let heldImageLease: string | undefined;
  let imageLoadRevision = 0;
  function releaseImageLease(lease: string | undefined) {
    if (!lease) return;
    void native('resources.close', { lease })
      .catch(() => {})
      .then(() => native('resources.release', { lease }))
      .catch(() => {});
  }
  function clearImagePreview() {
    imageLoadRevision += 1;
    if (heldImageLease) {
      releaseImageLease(heldImageLease);
      heldImageLease = undefined;
    }
    setSt({ imageContent: null, imageLoading: false, imageError: false });
  }
  async function loadImagePreview() {
    const filePath = props.tab.path;
    const activeLane = lane.lane();
    if (!filePath || !activeLane?.scope || !activeLane.current()) {
      setSt({ imageLoading: false, imageError: true });
      return;
    }
    const rev = ++imageLoadRevision;
    setSt({ imageLoading: true, imageError: false });
    try {
      const content = (await bindResourceRead(activeLane.scope, native)(filePath, generateId())) as ResourceContent;
      if (rev !== imageLoadRevision || !activeLane.current()) {
        releaseImageLease(content?.lease);
        return;
      }
      if (!content?.thumbnail) {
        releaseImageLease(content?.lease);
        setSt({ imageLoading: false, imageError: true });
        return;
      }
      const prev = heldImageLease;
      heldImageLease = content.lease;
      setSt({ imageContent: content, imageLoading: false, imageError: false });
      if (prev && prev !== content.lease) releaseImageLease(prev);
    } catch {
      if (rev === imageLoadRevision) {
        setSt({ imageLoading: false, imageError: true });
      }
    }
  }
  cleanup(clearImagePreview);

  const fileQuery = createQuery<DesktopLoadedFile>({
    lane,
    key: () =>
      props.tab.path && previewKind() === 'inspect'
        ? ['desktop-fs-read', props.tab.directory ?? '', props.tab.path]
        : null,
    keepPreviousData: false,
    staleTime: 0,
    queryFn: ({ request }) => loadDesktopFileContent(request, props.tab.path, props.tab.directory),
  });

  const isSystemOpen = computed(
    () =>
      isKnownSystemOpen() ||
      (previewKind() === 'inspect' && fileQuery.isReady() && fileQuery.data()?.kind === 'binary'),
  );

  let baselineRevision: string | null | undefined;
  let sourceText = '';
  let sourceBom = false;
  const drafts = owner.fileDrafts;
  const confirmDiscard = confirmDiscardDesktopFile.bind(null, owner.windowId);
  let draftKey = '';
  let draftLane: ReturnType<typeof lane.lane> = null;
  const currentDraft = () =>
    draftLane !== null && draftLane === lane.lane() && draftLane.current() && drafts.key(props.tab) === draftKey;
  function rememberContent(content: string, original: string) {
    if (!draftKey || baselineRevision === undefined) return;
    drafts.update(draftKey, { original, content, sourceText, sourceBom, revision: baselineRevision, confirmDiscard });
  }
  let lastFileResetKey = '';
  const initialSessionId = untracked(() => desktopState.activeChat()?.id);
  effect(() => {
    const path = props.tab.path;
    const directory = props.tab.directory ?? '';
    const imageMode = isMediaImage();
    const activeLane = lane.lane();
    const resetKey = JSON.stringify([
      path,
      directory,
      imageMode,
      activeLane?.generation ?? 0,
      activeLane?.scope?.hostID ?? '',
      activeLane?.scope?.lease ?? '',
    ]);
    if (resetKey === lastFileResetKey && activeLane === draftLane) return;
    lastFileResetKey = resetKey;
    baselineRevision = undefined;
    sourceText = '';
    sourceBom = false;
    draftKey = '';
    draftLane = null;
    if (activeLane?.current()) {
      draftLane = activeLane;
      drafts.scope = JSON.stringify([lane.identityKey, activeLane.scope?.hostID ?? '']);
      draftKey = drafts.key(props.tab);
    }
    untracked(() => {
      setSt({ original: '', content: '' });
      clearImagePreview();
      if (path && imageMode) void loadImagePreview();
    });
  });

  effect(() => {
    if (!lane.lane() || !fileQuery.isReady()) return;
    const loaded = fileQuery.data();
    if (!loaded || loaded.kind !== 'text') return;
    untracked(() => {
      if (!currentDraft()) return;
      const draft = drafts.read(draftKey);
      const content = editorText(loaded.content);
      if (draft && (drafts.saving(draftKey) || draft.content !== content)) {
        sourceText = draft.sourceText ?? loaded.content;
        sourceBom = draft.sourceBom ?? (loaded.bom === true);
        baselineRevision = draft.revision;
        const original = draft.original === draft.content && !drafts.saving(draftKey) ? content : draft.original;
        if (original !== draft.original) rememberContent(draft.content, original);
        setSt({ original, content: draft.content });
        return;
      }
      sourceText = loaded.content;
      sourceBom = loaded.bom === true;
      baselineRevision = loaded.revision ?? null;
      if (draft) rememberContent(content, content);
      setSt({ original: content, content });
    });
  });

  const saveMutation = createMutation<{ content: string; encoded: string; bom: boolean; revision?: string; key: string }, string>({
    lane,
    mutationFn: ({ encoded, revision, key }, { request }) => {
      if (!currentDraft() || key !== lastFileResetKey) throw new Error('stale_file_scope');
      const url = props.tab.directory ? `/api/fs/write?${query(props.tab.directory)}` : '/api/fs/write';
      return drafts.save(draftKey, () => saveDesktopFileContent(request, url, props.tab.path, encoded, revision));
    },
    onSuccess: (revision, saved) => {
      if (saved.key !== lastFileResetKey || !currentDraft()) return;
      baselineRevision = revision;
      sourceText = saved.encoded;
      sourceBom = saved.bom;
      rememberContent(untracked(st.content), saved.content);
      setSt('original', saved.content);
      fileQuery.setData({ kind: 'text', content: saved.encoded, revision, bom: saved.bom });
      desktopBumpGitStatus();
    },
    onError: (cause, saved) => {
      if (saved.key !== lastFileResetKey || !currentDraft()) return;
      if (untracked(st.content) === untracked(st.original)) void fileQuery.refetch();
      desktopShowToast(t(desktopFileWriteErrorKey(cause)), 'error');
    },
  });

  const dirty = computed(() => !isMediaImage() && !isSystemOpen() && st.content() !== st.original());
  const loading = () =>
    isMediaImage()
      ? st.imageLoading()
      : isKnownSystemOpen()
        ? false
        : fileQuery.isLoading() || (!fileQuery.isReady() && !fileQuery.error());
  const saving = () => saveMutation.isPending();
  const isMarkdown = () => !isMediaImage() && !isSystemOpen() && /\.(md|markdown)$/i.test(props.tab.path);
  const revealLabel = () => t(platform.os === 'windows' ? 'common.revealPath.fileExplorer' : 'common.revealPath.finder');
  const revealFile = () => {
    if (!props.tab.path || !untracked(canOpenLocally)) return;
    void native('desktop.revealInFolder', { path: props.tab.path }).catch(() => {
      desktopShowToast(t('sidebarFilesTree.toast.revealFailed'), 'error');
    });
  };
  const openFileExternally = () => {
    if (!props.tab.path || !untracked(canOpenLocally)) return;
    void native('desktop.openInApp', { path: props.tab.path }).catch(() => {
      desktopShowToast(t('sidebarFilesTree.toast.operationFailed'), 'error');
    });
  };

  const saveFile = () => {
    if (!dirty() || saving() || drafts.saving(draftKey) || !currentDraft()) return;
    const content = untracked(st.content);
    saveMutation.mutate({
      content, encoded: encodeEditorText(sourceText, content), bom: sourceBom,
      revision: baselineRevision ?? undefined, key: lastFileResetKey,
    });
  };
  const canDownloadText = () =>
    !loading() &&
    !isMediaImage() &&
    !isSystemOpen() &&
    !fileQuery.error() &&
    fileQuery.isReady() &&
    fileQuery.data()?.kind === 'text';
  const canDownloadImage = () =>
    isMediaImage() && !loading() && !st.imageError() && !!st.imageContent()?.lease;
  const canDownloadFile = () => canDownloadText() || canDownloadImage();
  const downloadFile = async () => {
    if (untracked(st.downloading) || !untracked(canDownloadFile)) return;
    const lease = untracked(canDownloadImage) ? untracked(st.imageContent)?.lease : undefined;
    const target = lease
      ? ({ kind: 'lease', lease } as const)
      : ({ kind: 'text', filePath: props.tab.path, content: editorCopyText(sourceText, untracked(st.content), sourceBom) } as const);
    setSt('downloading', true);
    try {
      const result = await saveDesktopFileDownload(native, target);
      if (result === 'saved') {
        desktopShowToast(t('filesView.editor.saved'), 'success');
      }
    } catch {
      desktopShowToast(t('filesView.toast.saveFailed'), 'error');
    } finally {
      if (alive()) setSt('downloading', false);
    }
  };

  const isVisibleActive = () =>
    props.active() &&
    desktopState.contextPanelOpen() &&
    desktopState.activeMainTab() === 'chat' &&
    !desktopState.settingsOpen() &&
    !desktopState.commandPaletteOpen() &&
    !desktopState.shortcutsHelpOpen() &&
    !desktopState.addProjectDialogOpen() &&
    !desktopState.addConnectionDialogOpen();

  effect(() => {
    if (!isVisibleActive()) return;
    if (!desktopWindowAcceptsKeys()) return;
    const unbind = keymap.bind(
      'mod+s',
      () => {
        if (dirty()) saveFile();
      },
      { when: 'always' },
    );
    cleanup(unbind);
  });

  type EditorCodeSelectionState = {
    text: string;
    startLine: number;
    endLine: number;
    end: EditorPosition;
    anchor: Bounds | ViewRef;
  };
  let editorRef: EditorRef | null = null;
  let appliedNavigationKey = 0;
  let highlightLineTimer: ReturnType<typeof setTimeout> | undefined;
  const highlightLine = signal<number | null>(null);
  let editorSelectionSeq = 0;
  let editorSelectionClearTimer: ReturnType<typeof setTimeout> | undefined;
  let editorSelectionReleaseTimer: ReturnType<typeof setTimeout> | undefined;
  let editorMenuPressed = false;
  let editorClearedWhilePressed = false;
  const editorSelectionOwner = {};
  const editorSelection = signal<EditorCodeSelectionState | null>(null);

  const canSendCodeToChat = () => {
    const active = desktopState.activeChat();
    return !active || active.kind === 'session';
  };
  const canSendCodeToBtw = () => desktopCanOpenBtw();

  const cancelEditorSelectionTimers = () => {
    clearTimeout(editorSelectionClearTimer);
    editorSelectionClearTimer = undefined;
    clearTimeout(editorSelectionReleaseTimer);
    editorSelectionReleaseTimer = undefined;
  };

  const holdEditorMenuPress = () => {
    editorMenuPressed = true;
    editorClearedWhilePressed = false;
    cancelEditorSelectionTimers();
  };

  const releaseEditorMenuPress = () => {
    clearTimeout(editorSelectionReleaseTimer);
    editorSelectionReleaseTimer = setTimeout(() => {
      editorSelectionReleaseTimer = undefined;
      editorMenuPressed = false;
      if (editorClearedWhilePressed) {
        editorClearedWhilePressed = false;
        editorSelection.set(null);
        unregisterDesktopSelection(editorSelectionOwner, owner.windowId);
      }
    }, DESKTOP_SELECTION_MENU_RELEASE_DELAY_MS);
  };

  const dismissEditorSelection = (collapseNative = false) => {
    editorSelectionSeq++;
    editorMenuPressed = false;
    editorClearedWhilePressed = false;
    cancelEditorSelectionTimers();
    const prev = untracked(editorSelection);
    editorSelection.set(null);
    unregisterDesktopSelection(editorSelectionOwner, owner.windowId);
    if (collapseNative && prev && editorRef) {
      try {
        editorRef.setSelections([{ anchor: prev.end, head: prev.end }]);
      } catch {
        // Ignore selection collapse errors when editor is unmounted.
      }
    }
  };

  const dispatchEditorSelection = (toBtw: boolean) => {
    const sel = untracked(editorSelection);
    if (!sel || !isVisibleActive()) return;
    if (toBtw ? !canSendCodeToBtw() : !canSendCodeToChat()) return;
    const quote = formatCodeSelectionQuote({
      path: props.tab.path,
      startLine: sel.startLine,
      endLine: sel.endLine,
      language: guessLanguage(props.tab.path),
      code: sel.text,
    });
    dismissEditorSelection(true);
    if (!quote) return;
    if (toBtw) {
      const active = untracked(desktopState.activeChat);
      if (active?.kind === 'session') {
        runInWindow(() => desktopOpenBtw({ sessionId: active.id, directory: active.directory, quote }));
      }
    } else {
      desktopAddConversationQuote(quote, undefined, { windowId: owner.windowId });
    }
  };

  const handleEditorSelectionChange = (selections: readonly { anchor: EditorPosition; head: EditorPosition }[]) => {
    const primary = selections.at(-1);
    const normalized = normalizeEditorSelectionRange(primary);
    if (!normalized) {
      editorSelectionSeq++;
      if (!untracked(editorSelection)) return;
      if (editorMenuPressed) {
        editorClearedWhilePressed = true;
        return;
      }
      clearTimeout(editorSelectionClearTimer);
      editorSelectionClearTimer = setTimeout(() => {
        editorSelectionClearTimer = undefined;
        if (!editorMenuPressed) {
          editorSelection.set(null);
          unregisterDesktopSelection(editorSelectionOwner, owner.windowId);
        }
      }, DESKTOP_SELECTION_CLEAR_DELAY_MS);
      return;
    }

    editorClearedWhilePressed = false;
    clearTimeout(editorSelectionClearTimer);
    editorSelectionClearTimer = undefined;
    if (!isVisibleActive() || !editorRef) return;

    const currentRef = editorRef;
    const seq = ++editorSelectionSeq;
    void Promise.all([
      currentRef.selectedText().catch(() => ''),
      currentRef.rangeBounds({ start: normalized.start, end: normalized.end }).catch(() => []),
    ]).then(([selectedText, bounds]) => {
      if (seq !== editorSelectionSeq || editorRef !== currentRef || !untracked(isVisibleActive)) return;
      if (!selectedText.trim()) {
        editorSelection.set(null);
        unregisterDesktopSelection(editorSelectionOwner, owner.windowId);
        return;
      }
      const anchor = anchorBoundsFromEditorRange(bounds) ?? currentRef.node;
      editorSelection.set({
        text: selectedText,
        startLine: normalized.startLine,
        endLine: normalized.endLine,
        end: normalized.end,
        anchor,
      });
      registerDesktopSelection(editorSelectionOwner, {
        canAddToChat: canSendCodeToChat,
        canAddToSideChat: canSendCodeToBtw,
        addToChat: () => dispatchEditorSelection(false),
        addToSideChat: () => dispatchEditorSelection(true),
        dismiss: () => dismissEditorSelection(true),
      }, owner.windowId);
    });
  };

  const handleEditorBlur = () => {
    if (!untracked(editorSelection)) return;
    if (editorMenuPressed) {
      editorClearedWhilePressed = true;
      return;
    }
    dismissEditorSelection(true);
  };

  const handleEditorPressOutside = (event: { pagePosition: Point }) => {
    const currentRef = editorRef;
    const seqAtPress = editorSelectionSeq;
    if (!currentRef || typeof currentRef.node?.measure !== 'function') {
      dismissEditorSelection(true);
      return;
    }
    void Promise.resolve(currentRef.node.measure())
      .then(rect => {
        if (editorSelectionSeq !== seqAtPress || editorRef !== currentRef) return;
        if (isPointInsideMeasuredRect(event.pagePosition, rect)) {
          // Clicking inside the editor starts a new caret/drag; hide stale pill without blurring.
          dismissEditorSelection(false);
          return;
        }
        dismissEditorSelection(true);
        try {
          currentRef.blur();
        } catch {
          // Ignore blur errors on unmounted editors.
        }
      })
      .catch(() => {
        if (editorSelectionSeq === seqAtPress) dismissEditorSelection(true);
      });
  };

  const markdownSelection = createDesktopTextSelectionController({
    allowed: () => isVisibleActive() && st.previewMarkdown() && isMarkdown(),
    canAddToChat: canSendCodeToChat,
    canAddToSideChat: canSendCodeToBtw,
    onAddToChat: markdown => {
      desktopAddConversationQuote(markdown, undefined, { windowId: owner.windowId });
    },
    onAddToSideChat: markdown => {
      const active = untracked(desktopState.activeChat);
      if (active?.kind === 'session') {
        runInWindow(() => desktopOpenBtw({ sessionId: active.id, directory: active.directory, quote: markdown }));
      }
    },
  });

  const flashTargetLine = (line: number) => {
    highlightLine.set(line);
    clearTimeout(highlightLineTimer);
    highlightLineTimer = setTimeout(() => {
      highlightLineTimer = undefined;
      highlightLine.set(null);
    }, 1200);
  };

  const applyPendingNavigation = () => {
    const navKey = props.tab.navigationKey ?? 0;
    const targetLine = props.tab.targetLine;
    if (!navKey || navKey === appliedNavigationKey || targetLine === undefined) return;
    if (!editorRef || untracked(loading) || untracked(isSystemOpen) || !fileQuery.isReady() || untracked(fileQuery.error)) return;
    appliedNavigationKey = navKey;
    const pos: EditorPosition = {
      line: Math.max(0, targetLine),
      column: Math.max(0, props.tab.targetColumn ?? 0),
    };
    const targetRef = editorRef;
    try {
      targetRef.setSelections([{ anchor: pos, head: pos }]);
      targetRef.revealPosition(pos, true);
      targetRef.focus();
      flashTargetLine(pos.line);
    } catch {
      // Ignore editor position errors when unmounted or not yet laid out.
    }
  };

  effect(() => {
    props.tab.navigationKey;
    props.tab.targetLine;
    props.tab.targetColumn;
    const ready =
      isVisibleActive() &&
      !(st.previewMarkdown() && isMarkdown()) &&
      !loading() &&
      !isSystemOpen() &&
      fileQuery.isReady() &&
      !fileQuery.error();
    if (!ready) return;
    untracked(() => applyPendingNavigation());
  });

  const targetLineDecorations = computed<EditorDecoration[]>(() => {
    const line = highlightLine();
    if (line === null) return [];
    const pal = p();
    return [
      {
        range: { start: { line, column: 0 }, end: { line, column: 0 } },
        lineStyle: {
          backgroundColor: desktopColorWithAlpha(pal.primary, pal.dark ? 0.18 : 0.13),
        },
      },
    ];
  });

  effect(() => {
    const visible =
      isVisibleActive() &&
      !(st.previewMarkdown() && isMarkdown()) &&
      !loading() &&
      !isSystemOpen() &&
      !fileQuery.error();
    if (!visible) {
      untracked(() => {
        dismissEditorSelection(false);
      });
    }
  });

  cleanup(() => {
    cancelEditorSelectionTimers();
    clearTimeout(highlightLineTimer);
    unregisterDesktopSelection(editorSelectionOwner, owner.windowId);
  });

  return (
    <View testID="desktop-file-editor-pane" style={{ flex: 1, flexDirection: 'column' }}>
        <View
          style={{
            height: 34,
            paddingHorizontal: 12,
            borderBottomWidth: 1,
            borderBottomColor: p().divider,
            flexDirection: 'row',
            alignItems: 'center',
            justifyContent: 'space-between',
            gap: 8,
          }}
        >
          <View style={{ flex: 1, flexDirection: 'row', alignItems: 'center', gap: 6, minWidth: 0 }}>
            <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 12, color: p().mutedForeground, flex: 1, minWidth: 0, numberOfLines: 1, textOverflow: 'ellipsis-middle' }}>
              {props.tab.path}
            </Text>
            <If when={dirty()}>
              <Text accessibilityLabel={t('filesView.unsaved.title')} style={{ fontFamily: desktopInterfaceFont(), fontSize: 12, flexShrink: 0, color: p().foreground }}>•</Text>
            </If>
          </View>
          <View style={{ flexDirection: 'row', alignItems: 'center', gap: 4, flexShrink: 0 }}>
            <If when={isMarkdown()}>
              <WorkbenchIconButton
                testID="desktop-file-markdown-preview-toggle"
                selected={st.previewMarkdown()}
                accessibilityLabel={
                  st.previewMarkdown()
                    ? t('filesView.editor.switchToEditMode')
                    : t('contextPanel.mode.preview')
                }
                onPress={() => setSt('previewMarkdown', v => !v)}
              >
                <Icon
                  name={st.previewMarkdown() ? 'eye' : 'eye-off'}
                  size={14}
                  color={st.previewMarkdown() ? p().foreground : p().mutedForeground}
                />
              </WorkbenchIconButton>
            </If>
            <If when={canDownloadFile()}>
              <WorkbenchIconButton
                testID="desktop-file-download-button"
                disabled={st.downloading()}
                opacity={st.downloading() ? 0.65 : 1}
                accessibilityLabel={t('filesView.editor.saveFile')}
                onPress={() => {
                  void downloadFile();
                }}
              >
                <DesktopSpinner
                  name={st.downloading() ? 'loader-4' : 'download'}
                  size={14}
                  color={p().mutedForeground}
                  spinning={st.downloading()}
                />
              </WorkbenchIconButton>
            </If>
            <If when={canDownloadText() || dirty() || saving()}>
              <WorkbenchIconButton
                testID="desktop-file-save-button"
                disabled={!dirty() || saving()}
                opacity={saving() ? 0.65 : dirty() ? 1 : 0.4}
                accessibilityLabel={
                  saving() ? t('filesView.editor.saving') : t('sidebarFilesTree.menu.save')
                }
                onPress={saveFile}
              >
                <DesktopSpinner
                  name={saving() ? 'loader-4' : 'save-3'}
                  size={14}
                  color={p().foreground}
                  spinning={saving()}
                />
              </WorkbenchIconButton>
            </If>
          </View>
        </View>
        <If when={loading()}>
          <WorkbenchCenterState text={t('common.loading')} />
        </If>

        <If when={!loading() && isMediaImage()}>
          <If
            when={!st.imageError() && !!st.imageContent()?.thumbnail}
            else={() => (
              <DesktopFilePreviewError
                testID="desktop-image-preview-error"
                message={t('chat.fileAttachment.image.loadFailed')}
                retryLabel={t('common.actionRetry')}
                onRetry={() => { void loadImagePreview(); }}
                secondaryLabel={canOpenLocally() ? t('filesView.binary.openSystemApp') : undefined}
                onSecondary={canOpenLocally() ? openFileExternally : undefined}
              />
            )}
          >
            <Scroll style={{ flex: 1 }} contentStyle={{ flexGrow: 1, alignItems: 'center', justifyContent: 'center', padding: 24, gap: 12 }}>
              <NativeContentImage
                testID="desktop-file-image-preview"
                src={st.imageContent()?.thumbnail ?? ''}
                label={nameOf(props.tab.path)}
                width={st.imageContent()?.width}
                height={st.imageContent()?.height}
                frameWidth={Math.max(240, Math.min(windowSize().width - 120, 720))}
                frameHeight={Math.max(200, Math.min(windowSize().height - 200, 520))}
                thumbnailPosition="center"
                radius={8}
              />
              <View style={{ flexDirection: 'row', alignItems: 'center', gap: 10 }}>
                <If when={!!st.imageContent()?.width && !!st.imageContent()?.height}>
                  <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 12, color: p().mutedForeground }}>
                    {`${st.imageContent()?.width} × ${st.imageContent()?.height}`}
                  </Text>
                </If>
                <If when={canOpenLocally()}>
                  <Button
                    style={{
                      height: 28,
                      paddingHorizontal: 10,
                      borderRadius: 7,
                      borderWidth: 1,
                      borderColor: p().border,
                      backgroundColor: p().card,
                      alignItems: 'center',
                      justifyContent: 'center',
                      ...DESKTOP_BTN_TRANSITION,
                    }}
                    hoverStyle={{ backgroundColor: p().hover }}
                    onPress={openFileExternally}
                  >
                    <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 12, color: p().foreground }}>{t('filesView.binary.openSystemApp')}</Text>
                  </Button>
                  <Button
                    style={{
                      height: 28,
                      paddingHorizontal: 10,
                      borderRadius: 7,
                      borderWidth: 1,
                      borderColor: p().border,
                      backgroundColor: p().card,
                      alignItems: 'center',
                      justifyContent: 'center',
                      ...DESKTOP_BTN_TRANSITION,
                    }}
                    hoverStyle={{ backgroundColor: p().hover }}
                    onPress={revealFile}
                  >
                    <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 12, color: p().foreground }}>{revealLabel()}</Text>
                  </Button>
                </If>
              </View>
            </Scroll>
          </If>
        </If>

        <If when={!loading() && isSystemOpen()}>
          <View testID="desktop-file-system-open-fallback" style={{ flex: 1, alignItems: 'center', justifyContent: 'center', padding: 24, gap: 10 }}>
            <NativeFileTypeIcon path={props.tab.path} size={32} />
            <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 14, fontWeight: '500', color: p().foreground, textAlign: 'center' }}>
              {nameOf(props.tab.path)}
            </Text>
            <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 12, color: p().mutedForeground, textAlign: 'center', maxWidth: 320 }}>
              {t('filesView.binary.description')}
            </Text>
            <If when={canOpenLocally()}>
              <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8, marginTop: 6 }}>
                <Button
                  testID="desktop-file-open-system-app"
                  style={{
                    height: 30,
                    paddingHorizontal: 12,
                    borderRadius: 8,
                    backgroundColor: p().buttonSolid,
                    alignItems: 'center',
                    justifyContent: 'center',
                    ...DESKTOP_BTN_TRANSITION,
                  }}
                  hoverStyle={{ backgroundColor: p().buttonSolidHover }}
                  activeStyle={DESKTOP_SOLID_ACTIVE_STYLE}
                  onPress={openFileExternally}
                >
                  <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 12, color: p().foreground }}>{t('filesView.binary.openSystemApp')}</Text>
                </Button>
                <Button
                  testID="desktop-file-reveal-in-folder"
                  style={{
                    height: 30,
                    paddingHorizontal: 12,
                    borderRadius: 8,
                    borderWidth: 1,
                    borderColor: p().border,
                    backgroundColor: p().card,
                    alignItems: 'center',
                    justifyContent: 'center',
                    ...DESKTOP_BTN_TRANSITION,
                  }}
                  hoverStyle={{ backgroundColor: p().hover }}
                  onPress={revealFile}
                >
                  <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 12, color: p().foreground }}>{revealLabel()}</Text>
                </Button>
              </View>
            </If>
          </View>
        </If>

        <If when={!loading() && !isMediaImage() && !isSystemOpen() && !!fileQuery.error()}>
          <DesktopFilePreviewError
            testID="desktop-file-preview-error"
            message={fileQuery.error()?.trim() || t('filesView.error.readFileFailed')}
            retryLabel={t('common.actionRetry')}
            onRetry={() => { void fileQuery.refetch(true); }}
          />
        </If>

        <If when={!loading() && !isMediaImage() && !isSystemOpen() && !fileQuery.error()}>
          <If
            when={st.previewMarkdown() && isMarkdown()}
            else={() => (
              <Editor
                ref={r => {
                  editorRef = r;
                  applyPendingNavigation();
                }}
                value={st.content()}
                onChange={e => {
                  if (baselineRevision === undefined || !currentDraft()) return;
                  rememberContent(e.value, untracked(st.original));
                  setSt('content', e.value);
                }}
                onSelectionChange={e => handleEditorSelectionChange(e.selections)}
                onBlur={handleEditorBlur}
                onScroll={() => {
                  if (untracked(editorSelection)) dismissEditorSelection(false);
                }}
                decorations={targetLineDecorations()}
                language={basename(props.tab.path) || undefined}
                fontFamily={nativeAppearance.current()?.typography?.editor.fontFamily}
                lineHeight={Math.round(desktopEditorFontSize() * (nativeAppearance.current()?.typography?.editor.line ?? 1.4))}
                fontSize={desktopEditorFontSize()}
                lineNumbers
                style={{ flex: 1 }}
              />
            )}
          >
            <Scroll
              style={{ flex: 1, padding: 20 }}
              onScroll={() => {
                if (untracked(markdownSelection.open)) markdownSelection.dismiss();
              }}
            >
              <NativeMessageText
                markdown={st.content()}
                selectable
                links="report"
                onLinkPress={e => {
                  const href = e.url.trim();
                  if (!href) return;
                  const loopback = parseLoopbackHttpUrl(href);
                  if (loopback || /^https?:\/\//i.test(href)) {
                    desktopOpenBrowserTab(
                      props.tab.directory,
                      t('contextPanel.mode.browser'),
                      loopback?.href ?? href,
                    );
                    return;
                  }
                  const linkedFile = resolveResourceLink(props.tab.path, href, props.tab.directory);
                  if (linkedFile) {
                    desktopOpenFileAtLocation({
                      directory: props.tab.directory,
                      path: linkedFile,
                    });
                    return;
                  }
                  if (/^mailto:/i.test(href)) {
                    void openUrl(href).catch(() => {});
                  }
                }}
                current={() => isVisibleActive() && st.previewMarkdown() && isMarkdown()}
                onQuoteSelection={markdownSelection.onQuoteSelection}
              />
            </Scroll>
          </If>
        </If>

      <DesktopSelectionActionMenu
        open={() => isVisibleActive() && !(st.previewMarkdown() && isMarkdown()) && editorSelection() !== null}
        anchor={() => editorSelection()?.anchor ?? null}
        canAddToChat={canSendCodeToChat}
        canAddToSideChat={canSendCodeToBtw}
        onAddToChat={() => dispatchEditorSelection(false)}
        onAddToSideChat={() => dispatchEditorSelection(true)}
        onHoldPress={holdEditorMenuPress}
        onReleasePress={releaseEditorMenuPress}
        onCancel={() => dismissEditorSelection(true)}
        onPressOutside={handleEditorPressOutside}
        onDismiss={() => dismissEditorSelection(true)}
      />

      <DesktopSelectionActionMenu
        open={markdownSelection.open}
        anchor={markdownSelection.anchor}
        canAddToChat={canSendCodeToChat}
        canAddToSideChat={canSendCodeToBtw}
        onAddToChat={markdownSelection.addToChat}
        onAddToSideChat={markdownSelection.addToSideChat}
        onHoldPress={markdownSelection.holdMenuPress}
        onReleasePress={markdownSelection.releaseMenuPress}
        onCancel={markdownSelection.clearSelection}
        onPressOutside={markdownSelection.handlePressOutside}
        onDismiss={markdownSelection.dismiss}
      />

    </View>
  );
}

const DIFF_DATA_IMAGE_PATTERN = /^data:image\/[a-z0-9.+-]+;base64,/i;
const VALID_TURN_STATUSES = new Set(['added', 'deleted', 'modified', 'renamed']);

type DesktopDiffFileItem = {
  path: string;
  statusCode: string;
  insertions: number;
  deletions: number;
  isNew: boolean;
  repoDirectory?: string;
  repoRelativePath?: string;
  historical?: HistoricalChange;
};

type DesktopDiffBodyResult =
  | { kind: 'ok'; data: HistoricalChange }
  | { kind: 'unavailable' };

type DesktopTurnSource = NonNullable<DesktopDiffContextTab['turnSource']>;

function normalizeBinaryPatch(diff: HistoricalChange): HistoricalChange {
  return typeof diff.patch === 'string' && isBinaryUnifiedPatch(diff.patch)
    ? { ...diff, isBinary: true }
    : diff;
}

async function fetchHydratedTurnFiles(
  src: DesktopTurnSource,
  req: ScopeLaneRequest,
  current: () => boolean,
): Promise<HistoricalChange[]> {
  // If every entry already carries inline historical body (e.g. tool call patches), no extra list read is needed.
  if (isCompleteTurnSource(src)) return [...src.files];

  const dirQ = query(src.directory);
  let rows: unknown[] | null = null;
  try {
    const v2 = unwrap(
      await req(`${sessionPath(src.sessionID, 'diff')}?${dirQ}&from=${encodeURIComponent(src.messageID)}`),
    );
    if (Array.isArray(v2) && v2.length > 0) rows = v2;
  } catch {
    /* Fallback to GCode V1 changes endpoint below. */
  }
  if (!current()) return [...src.files];

  if (!rows) {
    try {
      const v1 = record(
        await req(
          `/api/gcode/sessions/${encodeURIComponent(src.sessionID)}/changes?${dirQ}&messageID=${encodeURIComponent(src.messageID)}`,
        ),
      );
      if (Array.isArray(v1.files)) rows = v1.files;
    } catch {
      /* Keep source.files as projected by the turn card. */
    }
  }
  if (!current() || !rows || rows.length === 0) return [...src.files];

  const fetchedByRelPath = new Map<string, HistoricalChange>();
  for (const value of rows) {
    const f = record(value);
    const filePath = text(f.file);
    if (!filePath) continue;
    const statusRaw = text(f.status);
    fetchedByRelPath.set(filePath, {
      path: filePath,
      additions: typeof f.additions === 'number' && Number.isFinite(f.additions) ? f.additions : 0,
      deletions: typeof f.deletions === 'number' && Number.isFinite(f.deletions) ? f.deletions : 0,
      ...(VALID_TURN_STATUSES.has(statusRaw) ? { status: statusRaw as HistoricalChange['status'] } : {}),
      ...(typeof f.patch === 'string' ? { patch: f.patch } : {}),
      ...(typeof f.before === 'string' ? { before: f.before } : {}),
      ...(typeof f.after === 'string' ? { after: f.after } : {}),
      ...(f.isBinary === true ? { isBinary: true } : {}),
    });
  }

  const merged: HistoricalChange[] = [];
  const seen = new Set<string>();
  for (const existing of src.files) {
    const rel = existing.repoRelativePath ?? relativeDiffPath(existing.path, src.directory);
    const fetched = fetchedByRelPath.get(rel) ?? fetchedByRelPath.get(existing.path);
    seen.add(rel);
    seen.add(existing.path);
    if (fetched) {
      merged.push({
        ...fetched,
        ...existing,
        additions: existing.additions ?? fetched.additions,
        deletions: existing.deletions ?? fetched.deletions,
        status: existing.status ?? fetched.status,
        patch: existing.patch || fetched.patch,
        before: existing.before !== undefined ? existing.before : fetched.before,
        after: existing.after !== undefined ? existing.after : fetched.after,
        isBinary: existing.isBinary ?? fetched.isBinary,
      });
    } else {
      merged.push(existing);
    }
  }
  for (const fetched of fetchedByRelPath.values()) {
    if (!seen.has(fetched.path)) merged.push(fetched);
  }
  return merged;
}

async function fetchDiffBody(
  item: DesktopDiffFileItem,
  scope: DesktopDiffScope,
  tabDirectory: string,
  turnSource: DesktopTurnSource | null,
  req: ScopeLaneRequest,
  current: () => boolean,
): Promise<DesktopDiffBodyResult> {
  if (scope === 'turn') {
    // Fast path for turn snapshots that already carry inline patch/before+after (e.g. tool patches / hydrated V2).
    if (hasUsableDiffBody(item.historical)) {
      return { kind: 'ok', data: normalizeBinaryPatch(item.historical) };
    }
    try {
      if (!turnSource) throw new HistoricalDiffUnavailable('Turn snapshot unavailable');
      const relPath = item.repoRelativePath ?? relativeDiffPath(item.path, turnSource.directory);
      let resolved: HistoricalChange | undefined;

      if (turnSource.loadFile) {
        const loaded = await turnSource.loadFile(item.path);
        if (hasUsableDiffBody(loaded)) resolved = { ...loaded, path: item.path };
      }
      if (!current()) throw new Error('diff_body_stale');

      if (!resolved) {
        const enc = encodeURIComponent;
        const q = `directory=${enc(turnSource.directory)}&messageID=${enc(turnSource.messageID)}`;
        let diffObj: Record<string, unknown> = {};
        try {
          const body = record(await req(`/api/gcode/sessions/${enc(turnSource.sessionID)}/changes?${q}&file=${enc(relPath)}`));
          diffObj = record(body.diff);
        } catch (cause) {
          if (![404, 405, 501].includes(Number(record(cause).status))) throw cause;
        }
        if (!current()) throw new Error('diff_body_stale');

        if (!text(diffObj.file)) {
          try {
            const v2 = unwrap(
              await req(`${sessionPath(turnSource.sessionID, 'diff')}?directory=${enc(turnSource.directory)}&from=${enc(turnSource.messageID)}`),
            );
            if (Array.isArray(v2)) {
              const match = v2.find(v => text(record(v).file) === relPath);
              if (match) diffObj = record(match);
            }
          } catch {
            /* Fallback to legacy session diff below. */
          }
        }
        if (!current()) throw new Error('diff_body_stale');

        if (!text(diffObj.file)) {
          const legacy = record(await req(`/api/session/${enc(turnSource.sessionID)}/diff?${q}`));
          const match = Array.isArray(legacy.data)
            ? legacy.data.find(v => text(record(v).file) === relPath)
            : undefined;
          diffObj = record(match);
        }
        if (!current()) throw new Error('diff_body_stale');

        if (text(diffObj.file) !== relPath) {
          throw new HistoricalDiffUnavailable('Historical diff body unavailable');
        }
        const st = text(diffObj.status);
        resolved = {
          path: item.path,
          ...(typeof diffObj.patch === 'string' ? { patch: diffObj.patch } : {}),
          ...(typeof diffObj.before === 'string' ? { before: diffObj.before } : {}),
          ...(typeof diffObj.after === 'string' ? { after: diffObj.after } : {}),
          ...(typeof diffObj.isBinary === 'boolean' ? { isBinary: diffObj.isBinary } : {}),
          ...(VALID_TURN_STATUSES.has(st) ? { status: st as HistoricalChange['status'] } : {}),
        };
      }

      if (!hasUsableDiffBody(resolved)) {
        throw new HistoricalDiffUnavailable('Historical diff body unavailable');
      }
      return { kind: 'ok', data: normalizeBinaryPatch(resolved) };
    } catch (cause) {
      if (cause instanceof HistoricalDiffUnavailable || [400, 404].includes(Number(record(cause).status))) {
        return { kind: 'unavailable' };
      }
      throw cause;
    }
  }

  const dir = item.repoDirectory ?? tabDirectory;
  const relPath = item.repoRelativePath ?? item.path;
  const staged = scope === 'staged';
  const enc = encodeURIComponent;
  let resolved: HistoricalChange | null = null;
  try {
    const body = record(
      await req(`/api/git/file-diff?directory=${enc(dir)}&path=${enc(relPath)}&staged=${staged}`),
    );
    if (typeof body.original === 'string' && typeof body.modified === 'string') {
      resolved = {
        path: item.path,
        before: body.original,
        after: body.modified,
        isBinary: body.isBinary === true,
      };
    }
  } catch {
    /* Fallback to unified patch endpoint for legacy hosts or test fixtures. */
  }
  if (!current()) throw new Error('diff_body_stale');
  if (!resolved) {
    const params = new URLSearchParams({ directory: dir, path: relPath });
    if (staged) params.set('staged', 'true');
    const res = await req(`/api/git/diff?${params.toString()}`);
    if (!current()) throw new Error('diff_body_stale');
    const patch =
      typeof res === 'string'
        ? res
        : text(record(res).diff) || text(record(res).patch) || '';
    resolved = {
      path: item.path,
      patch,
      isBinary: isBinaryUnifiedPatch(patch),
    };
  }
  return { kind: 'ok', data: resolved };
}

function diffStatusColor(code: string, palette: ReturnType<typeof desktopPalette>): string {
  const s = code.trim().charAt(0).toUpperCase();
  if (s === 'A') return String(token('success'));
  if (s === 'D') return String(token('destructive'));
  if (s === 'M') return nativeAgentPaletteTokens()['--status-warning'] ?? palette.mutedForeground;
  if (s === '?' || s === 'R' || s === 'C') {
    return nativeAgentPaletteTokens()['--status-info'] ?? palette.mutedForeground;
  }
  return palette.mutedForeground;
}

function statusFromTurn(status?: string): string {
  if (status === 'added') return 'A';
  if (status === 'deleted') return 'D';
  if (status === 'renamed') return 'R';
  return 'M';
}

function statusFromGitFile(file: { index: string; working_dir: string }, staged: boolean): string {
  const idx = file.index.trim();
  const work = file.working_dir.trim();
  if (staged && idx && idx !== '?') return idx.charAt(0).toUpperCase();
  if (work) return work.charAt(0).toUpperCase();
  return (idx || 'M').charAt(0).toUpperCase();
}

function isBinaryUnifiedPatch(patch: string): boolean {
  return /^(Binary files .+ differ|GIT binary patch)$/m.test(patch);
}

function resolveAbsoluteFilePath(directory: string, filePath: string): string {
  if (!filePath) return directory;
  if (filePath.startsWith('/') || /^[A-Za-z]:[\\/]/.test(filePath)) return filePath;
  const base = directory.replace(/\/+$/, '');
  const rel = filePath.replace(/^\/+/, '');
  return base ? `${base}/${rel}` : rel;
}

function DesktopNativeDiffCanvas(props: {
  diff: HistoricalChange;
  layout: 'unified' | 'split';
  wrap: boolean;
  expandAll: boolean;
  targetLine?: number;
  isTurn: boolean;
  onContentHeight?: (height: number) => void;
  active?: () => boolean;
}) {
  const { desktopState, owner, runInWindow } = useDesktopWindowActions();
  const p = () => desktopPalette();
  const alive = createActive(undefined, false);
  let ref: DiffViewRef | undefined;
  let laidOut = false;
  let scrolledInitial = false;
  let hunks: DiffHunk[] | undefined;

  const maybeJump = () => {
    if (!alive() || !ref || !hunks || !laidOut || scrolledInitial) return;
    const loc = nativeChangeLocation(hunks, props.targetLine);
    if (loc) {
      scrolledInitial = true;
      ref.goToHunk(loc.index);
    }
  };

  const readHunks = async () => {
    const view = ref;
    if (!view) return;
    try {
      const next = await view.hunks();
      if (alive() && ref === view) {
        hunks = nativeSourceHunks(next, props.diff.patch);
        maybeJump();
      }
    } catch {
      /* Ignore transient diff layout reads. */
    }
  };

  const isImg = () => isImageFile(props.diff.path);
  const imageSides = () =>
    [
      { side: 'before' as const, value: props.diff.before },
      { side: 'after' as const, value: props.diff.after },
    ].filter(item => typeof item.value === 'string' && DIFF_DATA_IMAGE_PATTERN.test(item.value));

  const codeFontSize = () => desktopDiffFontSize();
  const codeLineHeight = () => Math.max(16, Math.round((20 * codeFontSize()) / 13));

  const canSendDiffToChat = () => {
    const active = desktopState.activeChat();
    return !active || active.kind === 'session';
  };
  const canSendDiffToBtw = () => desktopCanOpenBtw();
  const diffSelectionAllowed = () =>
    alive() &&
    (props.active?.() ?? true) &&
    desktopState.contextPanelOpen() &&
    desktopState.activeMainTab() === 'chat' &&
    !desktopState.settingsOpen() &&
    !desktopState.commandPaletteOpen() &&
    !desktopState.shortcutsHelpOpen() &&
    !desktopState.addProjectDialogOpen() &&
    !desktopState.addConnectionDialogOpen();

  const diffSelection = createDesktopDiffSelectionController({
    getRef: () => ref,
    allowed: diffSelectionAllowed,
    canAddToChat: canSendDiffToChat,
    canAddToSideChat: canSendDiffToBtw,
    formatQuote: sel =>
      formatCodeSelectionQuote({
        path: props.diff.path,
        startLine: sel.range.start + 1,
        endLine: sel.range.end + 1,
        language: guessLanguage(props.diff.path),
        code: sel.text,
      }),
    onAddToChat: quote => {
      desktopAddConversationQuote(quote, undefined, { windowId: owner.windowId });
    },
    onAddToSideChat: quote => {
      const active = untracked(desktopState.activeChat);
      if (active?.kind === 'session') {
        runInWindow(() => desktopOpenBtw({ sessionId: active.id, directory: active.directory, quote }));
      }
    },
  });

  return (
    <View style={{ flex: 1, flexDirection: 'column', position: 'relative' }}>
      <If when={props.diff.isBinary === true}>
        <WorkbenchCenterState text={t('diffView.binary.unavailable')} padding={20} />
      </If>
      <If when={props.diff.isBinary !== true && isImg()}>
        <If
          when={imageSides().length > 0}
          else={() => <WorkbenchCenterState text={t('mobile.changes.diffDetail.imageUnavailable')} padding={20} />}
        >
          <Scroll style={{ flex: 1 }} contentStyle={{ padding: 16, gap: 16 }}>
            <View
              style={{
                flexDirection: props.layout === 'split' ? 'row' : 'column',
                gap: 16,
                alignItems: 'center',
                justifyContent: 'center',
              }}
            >
              <Each of={imageSides()} key={item => item.side}>
                {sideAccessor => {
                  const item = () => sideAccessor();
                  return (
                    <View style={{ flex: 1, alignItems: 'center', gap: 6 }}>
                      <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 11, color: p().mutedForeground }}>
                        {t(
                          item().side === 'before'
                            ? 'diffView.image.original'
                            : props.diff.before
                              ? 'diffView.image.modified'
                              : 'diffView.image.new',
                        )}
                      </Text>
                      <Image
                        src={item().value!}
                        accessibilityLabel={t(
                          item().side === 'before'
                            ? 'diffView.image.originalAlt'
                            : 'diffView.image.modifiedAlt',
                          { path: props.diff.path },
                        )}
                        style={{
                          width: props.layout === 'split' ? 320 : 480,
                          height: 320,
                          objectFit: 'contain',
                        }}
                      />
                    </View>
                  );
                }}
              </Each>
            </View>
          </Scroll>
        </If>
      </If>
      <If when={props.diff.isBinary !== true && !isImg()}>
        <DiffView
          testID="desktop-native-diff-view"
          ref={v => {
            ref = v;
            void readHunks();
          }}
          patch={props.diff.patch || undefined}
          oldValue={props.diff.patch ? undefined : props.diff.before ?? ''}
          newValue={props.diff.patch ? undefined : props.diff.after ?? ''}
          language={props.diff.path}
          layout={props.layout}
          inline="word"
          indicators="classic"
          contextLines={3}
          expandAll={props.expandAll}
          softWrap={props.wrap}
          lineNumbers
          background
          fontFamily={nativeChatTextStyle('code').fontFamily}
          fontSize={codeFontSize()}
          lineHeight={codeLineHeight()}
          classes={{
            side: 'bg-background text-foreground',
            content: 'select-text',
            gutter: 'bg-background',
            lineNumber: 'text-muted-foreground',
            lineAdded: 'bg-success/10',
            lineDeleted: 'bg-destructive/10',
            wordAdded: 'bg-success/20',
            wordDeleted: 'bg-destructive/20',
            indicatorAdded: 'text-success',
            indicatorDeleted: 'text-destructive',
            separator: 'bg-secondary text-muted-foreground',
          }}
          styles={{
            annotation: { pointerEvents: 'none' },
          }}
          annotations={diffSelection.annotations()}
          renderAnnotation={annotation => {
            let anchorEl: ViewRef | null = null;
            cleanup(() => {
              diffSelection.detachAnchorNode(anchorEl);
            });
            return (
              <View
                accessible={false}
                ref={el => {
                  anchorEl = el;
                  diffSelection.attachAnchorNode(annotation.id, el);
                }}
                style={{
                  width: '100%',
                  height: 0,
                  pointerEvents: 'none',
                }}
              />
            );
          }}
          style={{ flex: 1 }}
          onStatsChange={() => {
            void readHunks();
          }}
          onLineSelectionChange={e => diffSelection.onLineSelectionChange(e.range)}
          onScroll={event => {
            if (event.contentSize.height > 0) props.onContentHeight?.(Math.ceil(event.contentSize.height));
            if (!laidOut) {
              laidOut = true;
              maybeJump();
            }
            diffSelection.syncAnchorVisibility();
          }}
        />
        <DesktopSelectionActionMenu
          open={diffSelection.open}
          anchor={diffSelection.anchor}
          placement="bottom"
          align="center"
          offset={6}
          canAddToChat={canSendDiffToChat}
          canAddToSideChat={canSendDiffToBtw}
          onAddToChat={diffSelection.addToChat}
          onAddToSideChat={diffSelection.addToSideChat}
          onCancel={diffSelection.clearSelection}
          onPressOutside={diffSelection.handlePressOutside}
          onDismiss={diffSelection.clearSelection}
        />
      </If>
    </View>
  );
}

function DesktopFileDiffActionsPill(props: {
  filePath: string;
  staged: boolean;
  busyAction: 'stage' | 'unstage' | 'discard' | null;
  disabled?: boolean;
  onAction: (action: 'stage' | 'unstage' | 'discard') => void;
}) {
  const p = () => desktopPalette();
  const disabled = () => props.disabled || props.busyAction !== null;
  return (
    <View
      testID="desktop-diff-file-actions"
      style={{
        position: 'absolute',
        right: 12,
        bottom: 12,
        zIndex: 20,
        flexDirection: 'row',
        alignItems: 'center',
        gap: 2,
        paddingHorizontal: 4,
        paddingVertical: 3,
        ...desktopGlassToolbarCapsuleStyle(999),
      }}
    >
      <If when={props.staged}>
        <WorkbenchIconButton
          testID="desktop-diff-action-unstage"
          disabled={disabled()}
          size={26}
          radius={999}
          glass
          accessibilityLabel={t('gitView.changes.unstageFileAria', { path: props.filePath })}
          onPress={() => props.onAction('unstage')}
        >
          <DesktopSpinner
            name={props.busyAction === 'unstage' ? 'loader-4' : 'arrow-go-back'}
            size={13}
            color={p().mutedForeground}
            spinning={props.busyAction === 'unstage'}
          />
        </WorkbenchIconButton>
      </If>
      <If when={!props.staged}>
        <WorkbenchIconButton
          testID="desktop-diff-action-discard"
          disabled={disabled()}
          size={26}
          radius={999}
          glass
          accessibilityLabel={t('gitView.changes.revertFileAria', { path: props.filePath })}
          onPress={() => props.onAction('discard')}
        >
          <DesktopSpinner
            name={props.busyAction === 'discard' ? 'loader-4' : 'arrow-go-back'}
            size={13}
            color={String(token('destructive'))}
            spinning={props.busyAction === 'discard'}
          />
        </WorkbenchIconButton>
        <WorkbenchIconButton
          testID="desktop-diff-action-stage"
          disabled={disabled()}
          size={26}
          radius={999}
          glass
          accessibilityLabel={t('gitView.changes.stageFileAria', { path: props.filePath })}
          onPress={() => props.onAction('stage')}
        >
          <DesktopSpinner
            name={props.busyAction === 'stage' ? 'loader-4' : 'add'}
            size={14}
            color={String(token('success'))}
            spinning={props.busyAction === 'stage'}
          />
        </WorkbenchIconButton>
      </If>
    </View>
  );
}

function sameHistoricalDiff(a: HistoricalChange | undefined, b: HistoricalChange | undefined): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  return (
    a.path === b.path &&
    a.patch === b.patch &&
    a.before === b.before &&
    a.after === b.after &&
    a.isBinary === b.isBinary &&
    a.status === b.status
  );
}

function sameDiffBodyResult(
  prev: DesktopDiffBodyResult | undefined,
  next: DesktopDiffBodyResult,
): boolean {
  if (!prev || prev.kind !== next.kind) return false;
  if (prev.kind === 'unavailable') return true;
  return next.kind === 'ok' && sameHistoricalDiff(prev.data, next.data);
}

function DesktopDiffTabContent(props: {
  tab: DesktopDiffContextTab;
  active: () => boolean;
  workspace?: { owner: ReturnType<typeof createChangesOwner>; controls: WorkspaceDiffControls };
}) {
  const workspace = props.workspace;
  const {
    desktopBumpGitStatus,
    desktopCurrentDirectory,
    desktopOpenContextTab,
    desktopState,
    desktopUpdateDiffTabScope,
  } = useDesktopWindowActions();
  const p = () => desktopPalette();
  const desktopWindow = useDesktopWindowState();
  const isSingleFileView = () => props.tab.mode === 'file-diff';
  const activeScope = (): DesktopDiffScope =>
    props.tab.scope ?? (props.tab.staged ? 'staged' : 'working');

  const lane = createScopeLane({
    active: props.active,
    requireLifecycleActive: false,
  });

  const [ui, setUi] = createStore<{
    layout: 'unified' | 'split';
    wrapLines: boolean;
    loadFullFiles: boolean;
    scopePopoverOpen: boolean;
    // Expanded file path in stacked diff view (or target path in single-file view).
    expandedPath: string | null;
    busyFileAction: 'stage' | 'unstage' | 'discard' | null;
  }>({
    layout: untracked(preferredDiffLayout),
    wrapLines: true,
    loadFullFiles: false,
    scopePopoverOpen: false,
    expandedPath: untracked(() => props.tab.path ?? null),
    busyFileAction: null,
  });

  let userToggledLayout = false;

  effect(() => {
    const preferred = preferredDiffLayout();
    if (!userToggledLayout) {
      untracked(() => setUi('layout', preferred));
    }
  });

  // Resolve the active turn snapshot source: prefer the tab's pinned historical turn/tool
  // snapshot, falling back to the active session's latest diff-bearing turn for the same directory.
  const effectiveTurnSource = computed(() => {
    if (props.tab.turnSource) return props.tab.turnSource;
    const latest = desktopState.latestTurnChanges();
    if (!latest) return null;
    if (latest.directory === props.tab.directory) return latest;
    return null;
  });

  const turnSourceKey = computed(() => computeDesktopTurnSourceKey(effectiveTurnSource()));
  const turnSourceComplete = computed(() => isCompleteTurnSource(effectiveTurnSource()));

  const statusQuery = createQuery<ChangesSnapshot | null>({
    lane,
    key: () => (!workspace && props.tab.directory ? ['desktop-git-status', props.tab.directory] : null),
    keepPreviousData: true,
    staleTime: 10_000,
    queryFn: async ({ request, previous }) => {
      const next = changesSnapshot(await request(`/api/git/status?${query(props.tab.directory)}`));
      return sameChangesSnapshot(previous, next) ? (previous ?? next) : next;
    },
  });

  // Resolved turn snapshot list (hydrated from runtime V2 session/diff or V1 session/changes when needed).
  const turnQuery = createQuery<HistoricalChange[]>({
    lane,
    key: () =>
      activeScope() === 'turn' && turnSourceKey() && !turnSourceComplete()
        ? ['desktop-turn-files', turnSourceKey()]
        : null,
    keepPreviousData: false,
    staleTime: 30_000,
    queryFn: async ({ request, current }) => {
      const src = untracked(effectiveTurnSource);
      return src ? fetchHydratedTurnFiles(src, request, current) : [];
    },
  });

  // Build working / staged / turn file lists and counts (aligned with Electron DiffView.tsx).
  const gitFilesFor = (staged: boolean): DesktopDiffFileItem[] => {
    const snap = workspace ? workspace.owner.snapshot() : statusQuery.data();
    if (!snap) return [];
    const group = changeGroups(snap).find(g => g.staged === staged);
    const stats = snap.diffStats ?? {};
    return (group?.files ?? []).map(f => {
      const code = statusFromGitFile(f, staged);
      return {
        path: f.path,
        statusCode: code,
        insertions: stats[f.path]?.insertions ?? 0,
        deletions: stats[f.path]?.deletions ?? 0,
        isNew: code === 'A' || code === '?',
      };
    });
  };

  const workingFiles = computed<DesktopDiffFileItem[]>(() => gitFilesFor(false));
  const stagedFiles = computed<DesktopDiffFileItem[]>(() => gitFilesFor(true));

  const turnFiles = computed<DesktopDiffFileItem[]>(() => {
    const src = effectiveTurnSource();
    const listFiles = turnSourceComplete()
      ? (src?.files ?? [])
      : ((turnQuery.isReady() ? turnQuery.data() : undefined) ?? src?.files ?? []);
    return [...listFiles]
      .filter(f => Boolean(f.path))
      .sort((a, b) => a.path.localeCompare(b.path))
      .map(f => ({
        path: f.path,
        statusCode: statusFromTurn(f.status),
        insertions: f.additions ?? 0,
        deletions: f.deletions ?? 0,
        isNew: f.status === 'added',
        repoDirectory: f.repoDirectory,
        repoRelativePath: f.repoRelativePath,
        historical: f,
      }));
  });

  const scopedFiles = computed<DesktopDiffFileItem[]>(() => {
    const scope = activeScope();
    if (isSingleFileView()) {
      const target = props.tab.path ?? '';
      if (!target) return [];
      const sourceList = scope === 'staged' ? stagedFiles() : workingFiles();
      const matched = findMatchingDiffFile(sourceList, target, props.tab.directory);
      if (matched) return [matched];
      return [{ path: target, statusCode: 'M', insertions: 0, deletions: 0, isNew: false }];
    }
    if (scope === 'turn') return turnFiles();
    if (scope === 'staged') return stagedFiles();
    return workingFiles();
  });

  // Sync expandedPath when navigation target or scope changes.
  let lastNavSyncKey = '';
  effect(() => {
    const scope = activeScope();
    const target = props.tab.path ?? '';
    const navKey = props.tab.navigationKey ?? 0;
    const files = scopedFiles();
    const matchedTarget = target ? findMatchingDiffFile(files, target, props.tab.directory) : undefined;
    const syncKey = `${scope}:${turnSourceKey()}:${target}:${navKey}:${files.length}:${matchedTarget?.path ?? ''}:${files[0]?.path ?? ''}`;
    if (syncKey === lastNavSyncKey) return;
    lastNavSyncKey = syncKey;
    untracked(() => {
      if (isSingleFileView()) {
        setUi('expandedPath', matchedTarget?.path || target || files[0]?.path || null);
        return;
      }
      if (matchedTarget) {
        setUi('expandedPath', matchedTarget.path);
        return;
      }
      const cur = ui.expandedPath();
      if (cur && files.some(f => f.path === cur)) return;
      setUi('expandedPath', files[0]?.path ?? null);
    });
  });

  const activeFileItem = computed<DesktopDiffFileItem | null>(() => {
    const files = scopedFiles();
    if (isSingleFileView()) return files[0] ?? null;
    const path = ui.expandedPath();
    return path ? files.find(f => f.path === path) ?? null : null;
  });

  const inlineTurnDiff = computed<HistoricalChange | null>(() => {
    if (activeScope() !== 'turn') return null;
    const item = activeFileItem();
    return hasUsableDiffBody(item?.historical) ? normalizeBinaryPatch(item!.historical!) : null;
  });

  const bodyQuery = createQuery<DesktopDiffBodyResult>({
    lane,
    key: () => {
      const item = activeFileItem();
      if (!item || inlineTurnDiff()) return null;
      const scope = activeScope();
      if (scope === 'turn') return ['desktop-diff-body', 'turn', turnSourceKey(), item.path];
      return ['desktop-diff-body', 'git', props.tab.directory, scope, item.path];
    },
    keepPreviousData: false,
    staleTime: 60_000,
    queryFn: async ({ request, previous }) => {
      const item = untracked(activeFileItem);
      if (!item) throw new Error('diff_item_missing');
      // Same-key refetches share this read, so only a retired lane makes it stale.
      const next = await fetchDiffBody(
        item,
        untracked(activeScope),
        props.tab.directory,
        untracked(effectiveTurnSource),
        request,
        () => lane.current(),
      );
      return sameDiffBodyResult(previous, next) ? previous! : next;
    },
  });

  // Refresh Git status and invalidate cached Git diffs whenever gitStatusRevision bumps.
  // Retained background diff tabs defer the refetch until they become visible again.
  let lastGitRev = untracked(desktopState.gitStatusRevision);
  let lastRevalidateRev = untracked(desktopState.gitRevalidateRevision);
  let pendingGitRefresh = false;
  let pendingGitRevalidate = false;
  let silentChecking = false;

  const silentRevalidateDiff = async () => {
    if (workspace || silentChecking || !props.tab.directory || untracked(activeScope) === 'turn') return;
    const curLane = untracked(lane.lane);
    if (!curLane?.current()) return;
    silentChecking = true;
    try {
      const prev = untracked(statusQuery.data);
      const since = prev?.revision ? `&since=${encodeURIComponent(prev.revision)}` : '';
      const raw = await curLane.request(`/api/git/status?${query(props.tab.directory)}${since}`);
      if (!curLane.current()) return;
      if (since && record(raw).unchanged === true) return;
      const next = changesSnapshot(raw);
      if (sameChangesSnapshot(prev, next)) {
        if (prev && next.revision && next.revision !== prev.revision) {
          statusQuery.setData({ ...prev, revision: next.revision });
        }
        return;
      }
      statusQuery.setData(next);
      queryClient.invalidateQueries([lane.identityKey, 'desktop-diff-body', 'git', props.tab.directory]);
      if (untracked(activeFileItem) && !untracked(inlineTurnDiff)) {
        void bodyQuery.refetch(true);
      }
      desktopBumpGitStatus();
      lastGitRev = untracked(desktopState.gitStatusRevision);
    } catch {
      // Preserve prior diff & status on transient background check errors.
    } finally {
      silentChecking = false;
    }
  };

  effect(() => {
    const rev = desktopState.gitStatusRevision();
    const visible = props.active();
    if (rev !== lastGitRev) {
      lastGitRev = rev;
      pendingGitRefresh = true;
    }
    if (!visible) return;
    if (pendingGitRefresh) {
      pendingGitRefresh = false;
      pendingGitRevalidate = false;
      untracked(() => {
        if (!workspace) void statusQuery.refetch(true);
        if (props.tab.directory) {
          queryClient.invalidateQueries([lane.identityKey, 'desktop-diff-body', 'git', props.tab.directory]);
        }
      });
      return;
    }
    if (pendingGitRevalidate) {
      pendingGitRevalidate = false;
      untracked(() => { void silentRevalidateDiff(); });
    }
  });

  effect(() => {
    const rev = desktopState.gitRevalidateRevision();
    if (rev === lastRevalidateRev) return;
    lastRevalidateRev = rev;
    if (untracked(activeScope) === 'turn') return;
    if (untracked(props.active)) {
      untracked(() => { void silentRevalidateDiff(); });
    } else {
      pendingGitRevalidate = true;
    }
  });

  createRuntimeEvent(
    {
      key: 'global',
      debounceMs: 200,
      active: () => !workspace && Boolean(props.tab.directory) && activeScope() !== 'turn',
      match: event =>
        Boolean(props.tab.directory) &&
        matchGitRelevantRuntimeEvent(event, [props.tab.directory], props.tab.directory).matched,
    },
    () => {
      if (untracked(props.active)) void silentRevalidateDiff();
      else pendingGitRevalidate = true;
    },
  );

  // Only poll from the Diff tab when the Git sidebar isn't already polling this directory.
  const shouldDiffPoll = () => {
    if (workspace || !props.active() || activeScope() === 'turn' || !props.tab.directory) return false;
    if (!desktopWindow.windowFocused() || lifecycle() !== 'active') return false;
    const sidebarPollingSameDir =
      desktopState.contextPanelOpen() &&
      desktopState.rightSidebarOpen() &&
      desktopState.rightSidebarTab() === 'git' &&
      desktopCurrentDirectory(app.projects()) === props.tab.directory;
    return !sidebarPollingSameDir;
  };
  createInterval(
    () => { void silentRevalidateDiff(); },
    () => (shouldDiffPoll() ? desktopGitPollIntervalMs() : false),
    { active: shouldDiffPoll },
  );

  const fileActionMutation = createMutation<
    { item: DesktopDiffFileItem; action: 'stage' | 'unstage' | 'discard' },
    void
  >({
    lane,
    onMutate: ({ action }) => {
      setUi('busyFileAction', action);
    },
    mutationFn: async ({ item, action }, { request }) => {
      const dir = item.repoDirectory ?? props.tab.directory;
      const rel = item.repoRelativePath ?? item.path;
      const route = action === 'discard' ? 'revert' : action;
      const body = action === 'discard' ? { path: rel, scope: 'working' } : { paths: [rel] };
      await request(`/api/git/${route}?${query(dir)}`, 'POST', body);
    },
    onSuccess: async (_res, { item }) => {
      queryClient.removeQueries([
        lane.identityKey,
        'desktop-diff-body',
        'git',
        props.tab.directory,
        activeScope(),
        item.path,
      ]);
      desktopBumpGitStatus();
      await statusQuery.refetch(true);
      if (lane.current() && untracked(activeFileItem)?.path === item.path) {
        void bodyQuery.refetch(true);
      }
    },
  });

  const busyFileAction = () => (fileActionMutation.isPending() ? ui.busyFileAction() : null);

  const openFileInWorkbench = (item: DesktopDiffFileItem) => {
    const dir = item.repoDirectory ?? props.tab.directory;
    const rel = item.repoRelativePath ?? item.path;
    const abs = resolveAbsoluteFilePath(dir, rel);
    desktopOpenContextTab({
      id: `file:${abs}`,
      kind: 'file',
      title: basename(rel) || rel,
      directory: dir,
      path: abs,
    });
  };

  async function handleFileAction(item: DesktopDiffFileItem, action: 'stage' | 'unstage' | 'discard') {
    if (workspace?.controls.disabled() || fileActionMutation.isPending() || activeScope() === 'turn') return;
    if (action === 'discard') {
      const confirmed = await showNativeConfirm({
        title: t('gitView.changes.revertAllDialogTitle'),
        description: t('gitView.changes.revertAllDescriptionSingle', { count: 1 }),
        actions: [
          { id: 'cancel', label: t('gitView.common.cancel'), role: 'cancel' },
          { id: 'revert', label: t('gitView.changes.revertAll'), role: 'destructive' },
        ],
      });
      if (!lane.current() || confirmed.action !== 'revert') return;
    }
    if (workspace) {
      const paths = [item.path];
      if (action === 'discard') {
        await workspace.controls.actions.revert(paths, true, 'working');
      } else {
        const scope = activeScope();
        const moved = await workspace.controls.actions.move(paths, action === 'unstage');
        if (moved && props.active() && activeScope() === scope && !scopedFiles().length) {
          desktopUpdateDiffTabScope(props.tab.id, action === 'stage' ? 'staged' : 'working');
        }
      }
      return;
    }
    fileActionMutation.mutate({ item, action });
  }

  const diffRefreshSpin = signal(0);
  const refreshActive = () => {
    if (activeScope() === 'turn') {
      void turnQuery.refetch(true);
    } else if (workspace) {
      void workspace.owner.reader.refresh();
    } else {
      void statusQuery.refetch(true);
    }
    if (activeFileItem() && !inlineTurnDiff()) {
      void bodyQuery.refetch(true);
    }
  };

  const toggleLayout = () => {
    userToggledLayout = true;
    setUi('layout', v => (v === 'split' ? 'unified' : 'split'));
  };

  const currentScopeLabel = () => {
    const scope = activeScope();
    if (scope === 'staged') return `${t('diffView.scope.staged')}: ${stagedFiles().length}`;
    if (scope === 'turn') return t('contextPanel.tab.turnFiles', { count: turnFiles().length });
    return `${t('diffView.scope.changed')}: ${workingFiles().length}`;
  };

  const statusLoading = () => workspace ? workspace.owner.state().loading : statusQuery.isFetching();
  const isAnyLoading = () => statusLoading() || turnQuery.isFetching() || bodyQuery.isFetching();

  const resolvedDiff = (): HistoricalChange | undefined => {
    const inline = inlineTurnDiff();
    if (inline) return inline;
    const res = bodyQuery.data();
    return res?.kind === 'ok' ? res.data : undefined;
  };

  const renderDiffBody = (itemAccessor: () => DesktopDiffFileItem) => {
    const contentHeight = signal<number | undefined>(undefined);
    const scope = () => activeScope();
    const diff = () => resolvedDiff();
    const isUnavailable = () => !inlineTurnDiff() && bodyQuery.data()?.kind === 'unavailable';
    const isBodyLoading = () => !diff() && !isUnavailable() && bodyQuery.isFetching();
    const isBodyError = () => !diff() && !bodyQuery.isFetching() && (isUnavailable() || !!bodyQuery.error());
    const showActions = () => scope() !== 'turn' && !isBodyLoading() && !!diff() && !isEmptyDiffContent(diff());

    return (
      <View style={{ flex: 1, position: 'relative', flexDirection: 'column',
        maxHeight: !isSingleFileView() && contentHeight() ? contentHeight()! + (showActions() ? 48 : 0) : undefined }}>
        <If when={isBodyLoading()}>
          <WorkbenchCenterState spinner />
        </If>

        <If when={isBodyError()}>
          <DesktopFilePreviewError
            testID="desktop-diff-preview-error"
            message={t(
              isUnavailable()
                ? 'mobile.changes.diffDetail.historyUnavailable'
                : 'diffView.state.failedToLoadDiff',
            )}
            retryLabel={t('diffView.actions.retry')}
            onRetry={isUnavailable() ? undefined : () => { void bodyQuery.refetch(true); }}
          />
        </If>

        <If when={!!diff()}>
          <Each of={diff() ? [diff()!] : []} key={d => d}>
            {diffAccessor => {
              const diffData = () => diffAccessor();
              const isEmptyPatch = () => isEmptyDiffContent(diffData());
              return (
                <If
                  when={!isEmptyPatch()}
                  else={() => (
                    <If
                      when={scope() === 'turn'}
                      else={() => <DesktopGitCleanEmpty testID="desktop-diff-clean-empty" />}
                    >
                      <WorkbenchCenterState padding={20} text={t('diffView.state.noLastTurnChanges')} />
                    </If>
                  )}
                >
                  <DesktopNativeDiffCanvas
                    diff={diffData()}
                    layout={ui.layout()}
                    wrap={ui.wrapLines()}
                    expandAll={scope() !== 'turn' && ui.loadFullFiles()}
                    targetLine={
                      props.tab.path && matchesDiffFilePath(itemAccessor().path, props.tab.path, props.tab.directory)
                        ? props.tab.targetLine
                        : undefined
                    }
                    isTurn={scope() === 'turn'}
                    onContentHeight={isSingleFileView() ? undefined : height => contentHeight.set(height)}
                    active={props.active}
                  />
                </If>
              );
            }}
          </Each>
        </If>

        <If when={showActions()}>
          <DesktopFileDiffActionsPill
            filePath={itemAccessor().path}
            staged={scope() === 'staged'}
            disabled={workspace?.controls.disabled()}
            busyAction={busyFileAction()}
            onAction={action => { void handleFileAction(itemAccessor(), action); }}
          />
        </If>
      </View>
    );
  };

  const renderFileHeaderRow = (item: () => DesktopDiffFileItem, isExpanded: () => boolean) => (
    <View
      testID={`desktop-diff-file-header-${item().path}`}
      style={{
        height: 32,
        paddingHorizontal: 10,
        borderBottomWidth: 1,
        borderBottomColor: p().divider,
        backgroundColor: isExpanded() ? p().hover : 'transparent',
        flexDirection: 'row',
        alignItems: 'center',
        gap: 6,
        flexShrink: 0,
      }}
    >
      <Button
        style={{
          flex: 1,
          minWidth: 0,
          height: 28,
          flexDirection: 'row',
          alignItems: 'center',
          gap: 6,
        }}
        onPress={() => {
          setUi('expandedPath', isExpanded() ? null : item().path);
        }}
      >
        <Icon
          name={isExpanded() ? 'arrow-down-s' : 'arrow-right-s'}
          size={13}
          color={p().mutedForeground}
        />
        <Text
          style={{
            width: 14,
            textAlign: 'center',
            fontFamily: desktopInterfaceFont(), fontSize: 11,
            fontWeight: '600',
            color: diffStatusColor(item().statusCode, p()),
          }}
        >
          {item().statusCode}
        </Text>
        <NativeFileTypeIcon path={item().path} size={13} />
        <Text
          style={{
            flex: 1,
            fontFamily: desktopInterfaceFont(), fontSize: 12,
            color: p().foreground,
            numberOfLines: 1,
            textOverflow: 'ellipsis-middle',
          }}
        >
          {item().path}
        </Text>
      </Button>
      <DiffStatBadges insertions={item().insertions} deletions={item().deletions} />
      <WorkbenchIconButton
        size={22}
        radius={5}
        accessibilityLabel={t('diffView.actions.openFilePreview')}
        onPress={() => openFileInWorkbench(item())}
      >
        <Icon name="eye" size={13} color={p().mutedForeground} />
      </WorkbenchIconButton>
    </View>
  );

  // Short diffs fit their measured rows. Long diffs keep a bounded virtualized viewport.
  const splitFileGroups = computed(() => {
    const files = scopedFiles();
    const cur = ui.expandedPath();
    const idx = cur ? files.findIndex(f => f.path === cur) : -1;
    if (idx < 0) return { upper: files, expanded: null as DesktopDiffFileItem | null, lower: [] as DesktopDiffFileItem[] };
    return {
      upper: files.slice(0, idx + 1),
      expanded: files[idx],
      lower: files.slice(idx + 1),
    };
  });

  const DIFF_SCOPES: readonly DesktopDiffScope[] = workspace ? ['working', 'staged'] : ['working', 'staged', 'turn'];
  const scopeActiveIndex = signal(0);

  effect(() => {
    if (!ui.scopePopoverOpen()) return;
    if (!desktopWindowAcceptsKeys()) return;
    cleanup(
      keymap.bind(
        {
          up: () => scopeActiveIndex.update(i => (i - 1 + DIFF_SCOPES.length) % DIFF_SCOPES.length),
          down: () => scopeActiveIndex.update(i => (i + 1) % DIFF_SCOPES.length),
        },
        { when: 'always', repeat: true, overFocused: true },
      ),
    );
    cleanup(
      keymap.bind(
        {
          enter: () => {
            const chosen = DIFF_SCOPES[scopeActiveIndex()] ?? 'working';
            setUi('scopePopoverOpen', false);
            desktopUpdateDiffTabScope(props.tab.id, chosen);
          },
          escape: () => setUi('scopePopoverOpen', false),
        },
        { when: 'always', overFocused: true },
      ),
    );
  });

  return (
    <View testID="desktop-diff-pane" style={{ flex: 1, flexDirection: 'column' }}>
      {/* Electron-aligned toolbar: scope selector (or single-file header) on left, icon-only controls on right */}
      <View
        style={{
          height: 34,
          paddingHorizontal: 10,
          borderBottomWidth: 1,
          borderBottomColor: p().divider,
          flexDirection: 'row',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: 6,
          flexShrink: 0,
        }}
      >
        <If
          when={isSingleFileView()}
          else={() => (
            <Popover
              style={{ minWidth: 0, flexShrink: 1 }}
              open={ui.scopePopoverOpen()}
              placement="bottom"
              align="start"
              offset={4}
              margin={8}
              closeOnEscape
              closeOnPressOutside
              onOpenChange={e => {
                if (e.open) {
                  const idx = DIFF_SCOPES.indexOf(activeScope());
                  scopeActiveIndex.set(idx >= 0 ? idx : 0);
                }
                setUi('scopePopoverOpen', e.open);
              }}
              popupStyle={{
                ...desktopGlassPopoverStyle(10),
                width: 176,
                paddingVertical: 4,
                paddingHorizontal: 4,
                flexDirection: 'column',
                gap: 2,
              }}
              trigger={
                <View role="button"
                  testID="desktop-diff-scope-selector"
                  tooltip={currentScopeLabel()}
                  accessibilityLabel={t('diffView.scope.selectorAria') + ' · ' + currentScopeLabel()}
                  style={{
                    height: 24,
                    paddingHorizontal: 8,
                    borderRadius: 6,
                    flexDirection: 'row',
                    alignItems: 'center',
                    gap: 4,
                    ...DESKTOP_BTN_TRANSITION,
                  }}
                  hoverStyle={{ backgroundColor: p().hover }}
                  activeStyle={DESKTOP_SOLID_ACTIVE_STYLE}
                >
                  <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 12, fontWeight: '600', color: p().foreground, minWidth: 0, flexShrink: 1, numberOfLines: 1, textOverflow: 'ellipsis' }}>
                    {currentScopeLabel()}
                  </Text>
                  <Icon name="arrow-down-s" size={13} color={p().mutedForeground} />
                </View>
              }
            >
              {(
                [
                  ['working', t('diffView.scope.changed'), () => workingFiles().length],
                  ['staged', t('diffView.scope.staged'), () => stagedFiles().length],
                  ['turn', t('contextPanel.tab.turn'), () => turnFiles().length],
                ] as const
              ).filter(([scopeId]) => DIFF_SCOPES.includes(scopeId)).map(([scopeId, label, countOf], idx) => {
                const selected = () => activeScope() === scopeId;
                const focused = () => scopeActiveIndex() === idx;
                return (
                  <Button
                    testID={`desktop-diff-scope-${scopeId}`}
                    style={{
                      height: 28,
                      paddingHorizontal: 8,
                      borderRadius: 6,
                      flexDirection: 'row',
                      alignItems: 'center',
                      gap: 6,
                      backgroundColor: focused() || selected() ? p().selection : 'transparent',
                      ...DESKTOP_BTN_TRANSITION,
                    }}
                    hoverStyle={{ backgroundColor: focused() || selected() ? p().selection : p().hover }}
                    onMouseEnter={() => scopeActiveIndex.set(idx)}
                    onPress={() => {
                      setUi('scopePopoverOpen', false);
                      desktopUpdateDiffTabScope(props.tab.id, scopeId);
                    }}
                  >
                    <View style={{ width: 14, alignItems: 'center', justifyContent: 'center' }}>
                      <If when={selected()}>
                        <Icon name="check" size={13} color={p().foreground} />
                      </If>
                    </View>
                    <Text style={{ flex: 1, fontFamily: desktopInterfaceFont(), fontSize: 12, color: p().foreground }}>{label}</Text>
                    <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 11, color: p().mutedForeground }}>{countOf()}</Text>
                  </Button>
                );
              })}
            </Popover>
          )}
        >
          <View style={{ flex: 1, minWidth: 0, flexDirection: 'row', alignItems: 'center', gap: 6 }}>
            <If when={!!activeFileItem()}>
              <Text
                style={{
                  width: 14,
                  textAlign: 'center',
                  fontFamily: desktopInterfaceFont(), fontSize: 11,
                  fontWeight: '600',
                  color: diffStatusColor(activeFileItem()!.statusCode, p()),
                }}
              >
                {activeFileItem()!.statusCode}
              </Text>
              <NativeFileTypeIcon path={activeFileItem()!.path} size={13} />
            </If>
            <Text
              style={{
                flex: 1,
                fontFamily: desktopInterfaceFont(), fontSize: 12,
                color: p().foreground,
                numberOfLines: 1,
                textOverflow: 'ellipsis-middle',
              }}
            >
              {activeFileItem()?.path || props.tab.path || props.tab.directory}
            </Text>
            <DiffStatBadges
              insertions={activeFileItem()?.insertions ?? 0}
              deletions={activeFileItem()?.deletions ?? 0}
            />
          </View>
        </If>

        {/* Right side: icon-only buttons matching Electron DiffView toolbar */}
        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 2, flexShrink: 0 }}>
          <If when={isSingleFileView() && !!activeFileItem()}>
            <WorkbenchIconButton
              testID="desktop-diff-open-file"
              accessibilityLabel={t('diffView.actions.openFilePreview')}
              onPress={() => {
                const cur = activeFileItem();
                if (cur) openFileInWorkbench(cur);
              }}
            >
              <Icon name="eye" size={14} color={p().mutedForeground} />
            </WorkbenchIconButton>
          </If>
          <If when={!isSingleFileView() && scopedFiles().length > 1}>
            <WorkbenchIconButton
              testID="desktop-diff-toggle-expand"
              accessibilityLabel={
                ui.expandedPath() ? t('diffView.actions.collapseAll') : t('diffView.actions.expandAll')
              }
              onPress={() => {
                setUi('expandedPath', ui.expandedPath() ? null : (scopedFiles()[0]?.path ?? null));
              }}
            >
              <Icon
                name={ui.expandedPath() ? 'contract-up-down' : 'expand-up-down'}
                size={14}
                color={p().mutedForeground}
              />
            </WorkbenchIconButton>
          </If>
          <If when={activeScope() !== 'turn' && scopedFiles().length > 0}>
            <WorkbenchIconButton
              testID="desktop-diff-full-files"
              selected={ui.loadFullFiles()}
              accessibilityLabel={
                ui.loadFullFiles()
                  ? t('diffView.actions.disableFullFiles')
                  : t('diffView.actions.loadFullFiles')
              }
              onPress={() => setUi('loadFullFiles', v => !v)}
            >
              <Icon
                name="file-download"
                size={14}
                color={ui.loadFullFiles() ? p().foreground : p().mutedForeground}
              />
            </WorkbenchIconButton>
          </If>
          <If when={scopedFiles().length > 0}>
            <WorkbenchIconButton
              testID="desktop-diff-wrap-toggle"
              selected={ui.wrapLines()}
              accessibilityLabel={
                ui.wrapLines()
                  ? t('diffView.actions.disableLineWrap')
                  : t('diffView.actions.enableLineWrap')
              }
              onPress={() => setUi('wrapLines', v => !v)}
            >
              <Icon
                name="text-wrap"
                size={14}
                color={ui.wrapLines() ? p().foreground : p().mutedForeground}
              />
            </WorkbenchIconButton>
            <WorkbenchIconButton
              testID="desktop-diff-layout-toggle"
              accessibilityLabel={
                ui.layout() === 'split'
                  ? t('settings.gcode.visual.option.diffLayout.inline.label')
                  : t('settings.gcode.visual.option.diffLayout.sideBySide.label')
              }
              onPress={toggleLayout}
            >
              <Icon
                name={ui.layout() === 'split' ? 'align-justify' : 'layout-column'}
                size={14}
                color={p().mutedForeground}
              />
            </WorkbenchIconButton>
          </If>
          <WorkbenchIconButton
            testID="desktop-diff-refresh"
            accessibilityLabel={t('filesView.tree.actions.refreshTitle')}
            onPress={() => {
              diffRefreshSpin.set(diffRefreshSpin() + 1);
              refreshActive();
            }}
          >
            <DesktopSpringRefreshIcon
              size={13}
              color={p().mutedForeground}
              spinning={isAnyLoading}
              spinTrigger={diffRefreshSpin}
            />
          </WorkbenchIconButton>
        </View>
      </View>

      {/* Main diff body */}
      <If when={scopedFiles().length === 0}>
        <If
          when={statusLoading() || turnQuery.isFetching()}
          else={() => (
            <If
              when={activeScope() === 'turn'}
              else={() => (
                <If when={!!workspace?.owner.state().error} else={() => (
                  <If when={!!workspace && (workingFiles().length > 0 || stagedFiles().length > 0)}
                    else={() => <DesktopGitCleanEmpty testID="desktop-diff-clean-empty" />}>
                    <WorkbenchCenterState padding={20} text={currentScopeLabel()} />
                  </If>
                )}>
                  <DesktopFilePreviewError
                    testID="desktop-working-status-error"
                    message={t('gitView.toast.refreshRepositoryFailed')}
                    retryLabel={t('diffView.actions.retry')}
                    onRetry={refreshActive}
                  />
                </If>
              )}
            >
              <WorkbenchCenterState padding={20} text={t('diffView.state.noLastTurnChanges')} />
            </If>
          )}
        >
          <WorkbenchCenterState spinner />
        </If>
      </If>

      <If when={scopedFiles().length > 0 && isSingleFileView()}>
        <Each of={activeFileItem() ? [activeFileItem()!] : []} key={item => `${activeScope()}:${item.path}`}>
          {itemAccessor => renderDiffBody(itemAccessor)}
        </Each>
      </If>

      <If when={scopedFiles().length > 0 && !isSingleFileView()}>
        <View style={{ flex: 1, flexDirection: 'column' }}>
          <If when={splitFileGroups().upper.length > 0}>
            <Scroll
              style={
                splitFileGroups().expanded
                  ? { maxHeight: Math.min(192, splitFileGroups().upper.length * 32), flexShrink: 0 }
                  : { flex: 1 }
              }
            >
              <Each of={splitFileGroups().upper} key={item => item.path}>
                {itemAccessor => renderFileHeaderRow(itemAccessor, () => ui.expandedPath() === itemAccessor().path)}
              </Each>
            </Scroll>
          </If>

          <If when={!!splitFileGroups().expanded}>
            <Each
              of={splitFileGroups().expanded ? [splitFileGroups().expanded!] : []}
              key={item => `${activeScope()}:${turnSourceKey()}:${item.path}`}
            >
              {itemAccessor => renderDiffBody(itemAccessor)}
            </Each>
          </If>

          <If when={splitFileGroups().lower.length > 0}>
            <Scroll
              style={{
                maxHeight: Math.min(160, splitFileGroups().lower.length * 32),
                flexShrink: 0,
                borderTopWidth: 1,
                borderTopColor: p().divider,
              }}
            >
              <Each of={splitFileGroups().lower} key={item => item.path}>
                {itemAccessor => renderFileHeaderRow(itemAccessor, () => false)}
              </Each>
            </Scroll>
          </If>
        </View>
      </If>
    </View>
  );
}

const LazyDesktopChat = createLazyComponent<DesktopChatProps>(() =>
  import('./desktop-chat').then(m => m.DesktopChat),
);

function DesktopChatTabContent(props: {
  tab: Extract<DesktopContextTab, { kind: 'chat' }>;
  active: () => boolean;
}) {
  const { desktopState, desktopUpdateContextTabTitle } = useDesktopWindowActions();
  return (
    <View testID={`desktop-context-chat-${props.tab.target.id}`} style={{ flex: 1, minWidth: 0 }}>
      <LazyDesktopChat
        target={props.tab.target}
        active={() => desktopState.contextPanelOpen() && props.active()}
        contextPanel
        onTitleChange={title => desktopUpdateContextTabTitle(props.tab.id, title)}
      />
    </View>
  );
}

function extractHttpOrigin(raw: string): string | undefined {
  const m = /^(https?:\/\/(?:\[[a-fA-F0-9:]+\]|[^/?#:\s]+)(?::[0-9]{1,5})?)(?:[/?#]|$)/i.exec(raw.trim());
  return m?.[1];
}

function DesktopBrowserTabContent(props: {
  tab: DesktopBrowserContextTab;
}) {
  const { desktopState, desktopUpdateBrowserTabUrl } = useDesktopWindowActions();
  const p = () => desktopPalette();
  const tabId = props.tab.id;
  const proxyOwner = `desktop-browser-${generateId()}`;
  const liveTab = computed(
    () =>
      (desktopState.contextTabs().find(
        item => item.id === tabId && item.kind === 'browser',
      ) as DesktopBrowserContextTab | undefined) ?? props.tab,
  );
  const connKey = computed(desktopConnKey);

  const initialUrl = props.tab.url ? normalizeDesktopBrowserUrl(props.tab.url) : '';
  const [browser, setBrowser] = createStore({
    addressInput: initialUrl,
    currentUrl: initialUrl,
    resolvedSrc: '',
    allowOrigin: undefined as string | undefined,
    resolving: false,
    reloadNonce: 0,
    rebindNonce: 0,
    loadError: '',
  });

  let activeProxy: {
    scopeKey: string;
    proxyOrigin: string;
    targetOrigin: string;
  } | null = null;
  let resolveSeq = 0;
  let lastRebindNonce = 0;
  let lastHandledTabUrl = initialUrl;
  let lastHandledNavNonce = props.tab.navigationNonce ?? 0;
  let navSyncedUrl = '';

  const releaseProxy = () => {
    if (!activeProxy) return;
    activeProxy = null;
    void native('desktop.browserProxy.release', { owner: proxyOwner }).catch(() => {});
  };

  cleanup(() => {
    resolveSeq += 1;
    releaseProxy();
  });

  // React to external tab navigation updates (e.g. clicking another local-service link in chat).
  effect(() => {
    const tab = liveTab();
    const nextUrl = tab.url ? normalizeDesktopBrowserUrl(tab.url) : '';
    const nextNonce = tab.navigationNonce ?? 0;
    if (nextUrl === navSyncedUrl && nextNonce === lastHandledNavNonce) {
      navSyncedUrl = '';
      lastHandledTabUrl = nextUrl;
      return;
    }
    if (nextUrl === lastHandledTabUrl && nextNonce === lastHandledNavNonce) return;
    lastHandledTabUrl = nextUrl;
    lastHandledNavNonce = nextNonce;
    setBrowser(prev => ({
      loadError: '',
      addressInput: nextUrl,
      currentUrl: nextUrl,
      reloadNonce: prev.reloadNonce + 1,
    }));
  });

  // Resolve target URL: local machine loopback loads directly; Relay / LAN
  // loopback URLs are proxied over Host `/api/gui-network/ws` onto a local ephemeral loopback port.
  effect(() => {
    const displayUrl = browser.currentUrl();
    const scope = app.runtimeScope();
    const conn = app.connection();
    const currentScopeKey = `${connKey()}|${scope?.hostID ?? ''}|${scope?.lease ?? ''}`;
    const rebindToken = browser.rebindNonce();
    void browser.reloadNonce();

    const seq = ++resolveSeq;
    if (!displayUrl) {
      releaseProxy();
      setBrowser({ resolvedSrc: '', allowOrigin: undefined, resolving: false, loadError: '' });
      return;
    }

    const loopback = parseLoopbackHttpUrl(displayUrl);
    if (!loopback) {
      releaseProxy();
      setBrowser({
        resolvedSrc: displayUrl,
        allowOrigin: extractHttpOrigin(displayUrl),
        resolving: false,
        loadError: '',
      });
      return;
    }

    if (isDesktopLocalMachineConnection(conn)) {
      releaseProxy();
      setBrowser({
        resolvedSrc: loopback.href,
        allowOrigin: undefined,
        resolving: false,
        loadError: '',
      });
      return;
    }

    // Fast path: reuse existing loopback proxy listener when navigating within the same origin.
    if (
      activeProxy &&
      activeProxy.scopeKey === currentScopeKey &&
      rebindToken === lastRebindNonce
    ) {
      const reused = mapDisplayUrlToProxyUrl(
        loopback.href,
        activeProxy.proxyOrigin,
        activeProxy.targetOrigin,
      );
      if (reused) {
        setBrowser({
          resolvedSrc: reused,
          allowOrigin: undefined,
          resolving: false,
          loadError: '',
        });
        return;
      }
    }
    lastRebindNonce = rebindToken;

    if (!scope) {
      setBrowser({
        resolvedSrc: '',
        allowOrigin: undefined,
        resolving: false,
        loadError: t('contextPanel.preview.proxyError'),
      });
      return;
    }

    setBrowser({ resolving: true, loadError: '' });
    void native('desktop.browserProxy.resolve', {
      url: loopback.href,
      expectedHost: scope,
      owner: proxyOwner,
    })
      .then(raw => {
        if (seq !== resolveSeq) return;
        const res = record(raw);
        const mode = text(res.mode);
        const proxyUrl = text(res.proxyUrl);
        const proxyOrigin = text(res.proxyOrigin);
        const targetOrigin = text(res.targetOrigin);
        if (!proxyUrl) {
          setBrowser({
            resolvedSrc: '',
            allowOrigin: undefined,
            resolving: false,
            loadError: t('contextPanel.preview.proxyError'),
          });
          return;
        }
        if (mode === 'proxy' && proxyOrigin && targetOrigin) {
          activeProxy = { scopeKey: currentScopeKey, proxyOrigin, targetOrigin };
        } else {
          activeProxy = null;
        }
        setBrowser({
          resolvedSrc: proxyUrl,
          allowOrigin: undefined,
          resolving: false,
          loadError: '',
        });
      })
      .catch(() => {
        if (seq !== resolveSeq) return;
        activeProxy = null;
        setBrowser({
          resolvedSrc: '',
          allowOrigin: undefined,
          resolving: false,
          loadError: t('contextPanel.preview.proxyError'),
        });
      });
  });

  const navigate = (raw?: string) => {
    const target = normalizeDesktopBrowserUrl(raw ?? browser.addressInput());
    lastHandledTabUrl = target;
    setBrowser(prev => ({
      loadError: '',
      addressInput: target,
      currentUrl: target,
      reloadNonce: prev.reloadNonce + 1,
    }));
    desktopUpdateBrowserTabUrl(tabId, target);
  };

  const reload = () => {
    if (!browser.currentUrl()) return;
    setBrowser(prev => ({
      loadError: '',
      reloadNonce: prev.reloadNonce + 1,
      rebindNonce: prev.rebindNonce + 1,
    }));
  };

  return (
    <View testID="desktop-browser-pane" style={{ flex: 1, flexDirection: 'column' }}>
      <View
        style={{
          height: 36,
          paddingHorizontal: 8,
          borderBottomWidth: 1,
          borderBottomColor: p().divider,
          flexDirection: 'row',
          alignItems: 'center',
          gap: 6,
        }}
      >
        <WorkbenchIconButton
          accessibilityLabel={t('contextPanel.preview.actions.reload')}
          onPress={reload}
        >
          <Icon name="refresh" size={13} color={p().mutedForeground} />
        </WorkbenchIconButton>
        <Input
          testID="desktop-browser-address-input"
          value={browser.addressInput()}
          onChange={e => setBrowser('addressInput', e.value)}
          onSubmit={() => navigate()}
          placeholder="http://localhost:3000"
          accessibilityLabel={t('contextPanel.browser.addressAria')}
          style={{
            flex: 1,
            minWidth: 0,
            height: 26,
            paddingHorizontal: 10,
            borderRadius: 6,
            borderWidth: 1,
            borderColor: p().border,
            backgroundColor: p().muted,
            color: p().foreground,
            fontFamily: desktopInterfaceFont(), fontSize: 12,
          }}
        />
        <View style={{ width: 24, height: 24, flexShrink: 0 }}>
          <If when={!!browser.currentUrl()}>
            <WorkbenchIconButton
              accessibilityLabel={t('contextPanel.preview.actions.openExternal')}
              onPress={() => {
                const externalUrl =
                  (activeProxy && browser.resolvedSrc()) || browser.currentUrl();
                if (externalUrl) void openUrl(externalUrl).catch(() => {});
              }}
            >
              <Icon name="external-link" size={13} color={p().mutedForeground} />
            </WorkbenchIconButton>
          </If>
        </View>
      </View>

      <If
        when={!!browser.currentUrl()}
        else={() => (
          <View
            style={{
              flex: 1,
              alignItems: 'center',
              justifyContent: 'center',
              padding: 24,
              gap: 8,
            }}
          >
            <Icon name="global" size={28} color={p().mutedForeground} />
            <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 14, fontWeight: '500', color: p().foreground }}>
              {t('contextPanel.browser.empty')}
            </Text>
            <Text
              style={{
                fontFamily: desktopInterfaceFont(), fontSize: 12,
                color: p().mutedForeground,
                maxWidth: 320,
                textAlign: 'center',
              }}
            >
              {t('contextPanel.browser.emptyHint')}
            </Text>
          </View>
        )}
      >
        <View style={{ flex: 1, position: 'relative' }}>
          <If when={browser.resolving()}>
            <WorkbenchCenterState spinner text={t('contextPanel.preview.loading')} />
          </If>
          <If when={!browser.resolving() && !!browser.resolvedSrc()}>
            <Each of={[`${browser.resolvedSrc()}#${browser.reloadNonce()}`]} key={item => item}>
              {() => (
                <WebView
                  src={browser.resolvedSrc()}
                  allowOrigin={browser.allowOrigin()}
                  style={{ flex: 1, width: '100%', height: '100%' }}
                  onNavigationStateChange={e => {
                    if (!e.url) return;
                    const mapped = activeProxy
                      ? mapBrowserProxyUrlToDisplay(
                          e.url,
                          activeProxy.proxyOrigin,
                          activeProxy.targetOrigin,
                        )
                      : null;
                    const display = mapped ?? (activeProxy ? null : e.url);
                    if (display && display !== untracked(browser.addressInput)) {
                      navSyncedUrl = display;
                      setBrowser('addressInput', display);
                      desktopUpdateBrowserTabUrl(tabId, display);
                    }
                  }}
                  onError={() => setBrowser('loadError', t('common.unavailable'))}
                />
              )}
            </Each>
          </If>
          <If when={!browser.resolving() && !!browser.loadError()}>
            <View
              style={{
                position: 'absolute',
                top: 0,
                left: 0,
                right: 0,
                bottom: 0,
                backgroundColor: p().background,
              }}
            >
              <DesktopFilePreviewError
                testID="desktop-browser-preview-error"
                message={browser.loadError()}
                retryLabel={t('contextPanel.preview.actions.retry')}
                onRetry={reload}
              />
            </View>
          </If>
        </View>
      </If>
    </View>
  );
}

const TAB_KIND_ICON = {
  diff: 'arrow-left-right',
  context: 'file-list-2',
  browser: 'global',
  terminal: 'terminal-box',
  btw: 'chat-thread',
  chat: 'chat-3',
} as const;

export function DesktopWorkbench(props: { onNewTerminal: () => void }) {
  const newTabMenu = signal(false);
  const {
    runInWindow,
    desktopCloseContextTab,
    desktopCloseContextTabs,
    desktopCurrentDirectory,
    desktopOpenContextTab,
    desktopOpenRightSidebar,
    desktopSelectContextTab,
    desktopState,
    schedulePersistDesktopLayout,
  } = useDesktopWindowActions();
  const windows = platform.os === 'windows';
  const p = () => desktopPalette();
  const owner = useDesktopWindowState();
  const ownerWindowId = owner.windowId;
  const connKey = computed(desktopConnKey);
  const directory = computed(() => desktopCurrentDirectory(app.projects()));
  const actions = [
    ['browser', 'global', t('contextPanel.mode.browser')],
    ['terminal', 'terminal-box', t('layout.mainTab.terminal')],
    ['git', 'git-branch', t('gitView.changes.title')],
    ['files', 'folder-3', t('layout.rightSidebar.files')],
  ] as const;
  const openAction = (kind: typeof actions[number][0] | 'btw') => {
    newTabMenu.set(false);
    if (kind === 'browser') {
      desktopOpenContextTab({ id: `browser:${generateId()}`, kind, title: t('contextPanel.mode.browser'), directory: directory() });
    } else if (kind === 'terminal') {
      props.onNewTerminal();
    } else if (kind === 'btw') {
      const chat = desktopState.activeChat();
      if (chat?.kind === 'session' && desktopCanOpenBtw(chat)) {
        runInWindow(() => desktopOpenBtw({ sessionId: chat.id, directory: chat.directory, windowId: ownerWindowId }));
      }
    } else {
      desktopOpenRightSidebar(kind);
    }
  };
  const launchButton = (kind: typeof actions[number][0] | 'btw', icon: typeof actions[number][1] | 'chat-thread', label: string) => (
    <Button
      testID={`desktop-workbench-start-${kind}`}
      accessibilityLabel={label}
      style={{
        height: 42, width: '100%', borderRadius: 9, borderWidth: 1, borderColor: p().border,
        backgroundColor: desktopGlassInsetFill(), flexDirection: 'row', gap: 9, alignItems: 'center', justifyContent: 'center',
      }}
      hoverStyle={{ backgroundColor: p().hover }}
      onPress={() => openAction(kind)}
    >
      <Icon name={icon} size={16} color={p().mutedForeground} />
      <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 13, color: p().foreground }}>{label}</Text>
    </Button>
  );
  const tabs = () => desktopState.contextTabs();
  const tabMenu = createDesktopContextMenu('workbench-tab');
  function showTabMenu(id: string, at: Point) {
    const list = tabs();
    const index = list.findIndex(tab => tab.id === id);
    if (index < 0) return;
    const close = (scope: Parameters<typeof desktopCloseContextTabs>[1]) => () => { void desktopCloseContextTabs(id, scope); };
    const items: DesktopContextMenuItem[] = [
      { icon: 'close', label: t('contextPanel.tab.closeCurrent'), onSelect: close('current') },
      { icon: 'layout-column', label: t('contextPanel.tab.closeOthers'), disabled: list.length === 1, onSelect: close('others') },
      { type: 'separator' },
      { icon: 'arrow-left', label: t('contextPanel.tab.closeLeft'), disabled: index === 0, onSelect: close('left') },
      { icon: 'arrow-right', label: t('contextPanel.tab.closeRight'), disabled: index === list.length - 1, onSelect: close('right') },
      { type: 'separator' },
      { icon: 'close-circle', label: t('contextPanel.tab.closeAll'), onSelect: close('all') },
    ];
    tabMenu.open(items, at);
  }
  const activeTab = computed(() => {
    const id = desktopState.activeContextTabId();
    return tabs().find(item => item.id === id) ?? tabs().at(-1) ?? null;
  });
  // When the outer workbench panel is closed (`!contextPanelOpen`), keep the last inner
  // split visibility frozen so closing/reopening the panel across session switches does not
  // toggle inner `ResizablePanel`s to `display: none` and trigger full DiffView re-layouts.
  const lastOpenShowDocPane = signal(untracked(() => activeTab() !== null));
  const lastOpenShowRightRail = signal(untracked(() => desktopState.rightSidebarOpen()));
  effect(() => {
    if (!desktopState.contextPanelOpen()) return;
    const nextDoc = activeTab() !== null;
    const nextRail = desktopState.rightSidebarOpen();
    untracked(() => {
      if (lastOpenShowDocPane() !== nextDoc) lastOpenShowDocPane.set(nextDoc);
      if (lastOpenShowRightRail() !== nextRail) lastOpenShowRightRail.set(nextRail);
    });
  });
  const showDocPane = () => (desktopState.contextPanelOpen() ? activeTab() !== null : lastOpenShowDocPane());
  const showRightRail = () =>
    desktopState.contextPanelOpen() ? desktopState.rightSidebarOpen() : lastOpenShowRightRail();
  const showStartPage = () => !showDocPane() && !showRightRail();
  const filesMounted = signal(untracked(desktopState.rightSidebarTab) === 'files');
  const gitMounted = signal(untracked(desktopState.rightSidebarTab) === 'git');
  effect(() => {
    const tab = desktopState.rightSidebarTab();
    if (tab === 'files' && !untracked(filesMounted)) filesMounted.set(true);
    else if (tab === 'git' && !untracked(gitMounted)) gitMounted.set(true);
  });

  // Bounded LRU warm pool for diff/file workbench tabs across session switches so
  // switching sessions does not tear down and re-parse native DiffView/Editor subtrees.
  const retainedTabsPool = signal<DesktopRetainedWorkbenchTabPoolState>(
    untracked(() =>
      reconcileDesktopRetainedWorkbenchTabs(
        EMPTY_DESKTOP_RETAINED_WORKBENCH_TAB_POOL,
        desktopState.contextTabs(),
        activeTab()?.id ?? null,
        DESKTOP_RETAINED_WORKBENCH_INACTIVE_MAX,
      ),
    ),
  );
  // Keep live PTYs mounted while their owning session is in the window's workspace snapshots.
  const retainedTabEntries = computed(() => {
    const rendered = retainedTabsPool().rendered;
    const activeKey = desktopChatSessionScopeKey(desktopState.activeChat());
    // The pool settles in an effect. Include the incoming tabs immediately so a
    // snapshot handoff never drops a keyed terminal for one render.
    const terminals: DesktopContextTab[] = tabs().filter(tab => tab.kind === 'terminal' && !rendered.some(item => item.id === tab.id));
    for (const [key, snapshot] of owner.sessionWorkspaceSnapshots) {
      if (key === activeKey) continue;
      for (const tab of snapshot.contextTabs) {
        if (tab.kind === 'terminal' && !rendered.some(item => item.id === tab.id)) terminals.push(tab);
      }
    }
    return terminals.length ? [...rendered, ...terminals] : rendered;
  });
  const drop = desktopDrop(owner);
  effect(() => drop.terminalTabs.set(retainedTabEntries().filter((tab): tab is Extract<DesktopContextTab, { kind: 'terminal' }> => tab.kind === 'terminal')));
  cleanup(() => drop.terminalTabs.set([]));
  let lastPoolConnKey = untracked(connKey);
  let lastPoolActiveId: string | null = untracked(() => activeTab()?.id ?? null);
  effect(() => {
    const nextConn = connKey();
    const currentTabs = tabs();
    const nextActiveId = activeTab()?.id ?? null;
    untracked(() => {
      const base =
        nextConn !== lastPoolConnKey
          ? EMPTY_DESKTOP_RETAINED_WORKBENCH_TAB_POOL
          : retainedTabsPool();
      lastPoolConnKey = nextConn;
      const nextPool = reconcileDesktopRetainedWorkbenchTabs(
        base,
        currentTabs,
        lastPoolActiveId,
        DESKTOP_RETAINED_WORKBENCH_INACTIVE_MAX,
      );
      lastPoolActiveId = nextActiveId;
      if (nextPool !== retainedTabsPool()) retainedTabsPool.set(nextPool);
    });
  });
  cleanup(
    registerDesktopLifecycleHooks({
      onContextTabClose: (windowId, tabId) => {
        if (windowId !== ownerWindowId) return;
        const prev = untracked(retainedTabsPool);
        const next = evictDesktopRetainedWorkbenchTab(prev, tabId);
        if (next !== prev) retainedTabsPool.set(next);
      },
      onHostReset: windowId => {
        if (windowId !== ownerWindowId) return;
        retainedTabsPool.set(EMPTY_DESKTOP_RETAINED_WORKBENCH_TAB_POOL);
      },
    }),
  );

  return (
    <View
      testID="desktop-workbench"
      style={{
        flex: 1,
        height: '100%',
        ...(!windows ? { paddingTop: 6, paddingBottom: 8, paddingLeft: 4, paddingRight: 8 } : {}),
        backgroundColor: p().background,
      }}
    >
      <View
        style={{
          flex: 1,
          ...(windows
            ? {
                backgroundColor: p().dark ? p().card : p().workspaceSurface,
                borderLeftWidth: 1,
                borderLeftColor: desktopGlassDividerColor(),
              }
            : desktopElevatedPaneStyle(14)),
          overflow: 'hidden',
          flexDirection: 'column',
        }}
      >
        <tabMenu.Host />
        <View
          testID="desktop-workbench-toolbar"
          desktop={{ windowDrag: true }}
          style={{
            height: windows ? DESKTOP_GEOMETRY.headerHeight : 36,
            flexShrink: 0,
            paddingLeft:
              desktopState.contextPanelExpanded() && !desktopState.sidebarOpen()
                ? desktopLeftControlsClearance()
                : 8,
            paddingRight: rightPanelControlsInset(),
            flexDirection: 'row',
            alignItems: 'center',
            gap: 4,
          }}
        >
          <Scroll horizontal style={{ flexShrink: 1, minWidth: 0, height: 30 }}>
            <View style={{ height: 30, flexDirection: 'row', alignItems: 'center', gap: 4 }}>
              <Each of={tabs()} key={tab => tab.id}>
                {tabAccessor => {
                  const tab = () => tabAccessor();
                  const selected = () => activeTab()?.id === tab().id;
                  const drag = drop.handlers(() => {
                    const item = tab();
                    if (item.kind === 'terminal') return { kind: 'terminal', id: item.id, title: item.title };
                    if (item.kind === 'file') return { kind: 'file', path: item.path, name: item.title, directory: item.directory };
                    return null;
                  });
                  cleanup(drag.cancel);
                  return (
                    <View {...drag.events}
                      onContextMenu={event => showTabMenu(tab().id, event.pagePosition)}
                      desktop={{ windowDrag: false }}
                      style={{
                        height: 26,
                        paddingLeft: 8,
                        paddingRight: 4,
                        borderRadius: 6,
                        flexDirection: 'row',
                        alignItems: 'center',
                        gap: 5,
                        backgroundColor: selected() ? p().selection : 'transparent',
                        ...DESKTOP_BTN_TRANSITION,
                      }}
                      hoverStyle={{ backgroundColor: selected() ? p().selection : p().hover }}
                    >
                      <Button
                        style={{ height: 26, flexDirection: 'row', alignItems: 'center', gap: 5, ...DESKTOP_BTN_TRANSITION }}
                        testID={`desktop-workbench-tab-${tab().id}`}
                        accessibilityLabel={tab().title}
                        accessibilityState={{ selected: selected() }}
                        onPress={() => {
                          if (drag.suppressed()) return;
                          if (drop.docked() === tab().id) drop.returnTerminal();
                          desktopSelectContextTab(tab().id);
                        }}
                      >
                        <If
                          when={tab().kind === 'file'}
                          else={() => (
                            <Icon
                              name={TAB_KIND_ICON[tab().kind as Exclude<DesktopContextTab['kind'], 'file'>]}
                              size={12}
                              color={selected() ? p().foreground : p().mutedForeground}
                            />
                          )}
                        >
                          <NativeFileTypeIcon
                            path={(tab() as Extract<DesktopContextTab, { kind: 'file' }>).path}
                            size={13}
                          />
                        </If>
                        <Text
                          style={{
                            fontFamily: desktopInterfaceFont(), fontSize: 12,
                            color: selected() ? p().foreground : p().mutedForeground,
                            maxWidth: 140,
                            numberOfLines: 1,
                            textOverflow: 'ellipsis',
                          }}
                        >
                          {tab().title}
                        </Text>
                      </Button>
                      <WorkbenchIconButton
                        size={18}
                        radius={4}
                        accessibilityLabel={t('contextPanel.tab.closeTabAria', { label: tab().title })}
                        onPress={() => desktopCloseContextTab(tab().id)}
                      >
                        <Icon name="close" size={11} color={p().mutedForeground} />
                      </WorkbenchIconButton>
                    </View>
                  );
                }}
              </Each>
            </View>
          </Scroll>

          <If when={!showStartPage()}>
            <View desktop={{ windowDrag: false }} style={{ flexShrink: 0 }}>
              <Popover
                open={newTabMenu()}
                placement="bottom"
                align="start"
                offset={4}
                margin={8}
                closeOnEscape
                closeOnPressOutside
                onOpenChange={e => newTabMenu.set(e.open)}
                popupStyle={{ ...desktopGlassPopoverStyle(10), width: 156, padding: 4, gap: 2 }}
                trigger={
                  <View
                    testID="desktop-workbench-new-tab"
                    role="button"
                    accessibilityLabel={t('terminalView.tabs.newTabTitle')}
                    style={{ width: 26, height: 26, borderRadius: 6, alignItems: 'center', justifyContent: 'center' }}
                    hoverStyle={{ backgroundColor: p().hover }}
                  >
                    <Icon name="add" size={15} color={p().mutedForeground} />
                  </View>
                }
              >
                {actions.map(([kind, icon, label]) => (
                  <Button
                    testID={`desktop-workbench-new-${kind}`}
                    style={{ height: 30, paddingHorizontal: 8, flexDirection: 'row', alignItems: 'center', gap: 8, borderRadius: 6 }}
                    hoverStyle={{ backgroundColor: p().hover }}
                    onPress={() => openAction(kind)}
                  >
                    <Icon name={icon} size={14} color={p().mutedForeground} />
                    <Text style={{ fontFamily: desktopInterfaceFont(), fontSize: 13, color: p().foreground }}>{label}</Text>
                  </Button>
                ))}
              </Popover>
            </View>
          </If>
          <View style={{ flex: 1 }} />

          <View desktop={{ windowDrag: false }} style={{ flexDirection: 'row', alignItems: 'center', gap: 4 }}>
            <WorkbenchIconButton
              testID="desktop-workbench-expand"
              size={26}
              accessibilityLabel={
                desktopState.contextPanelExpanded()
                  ? t('contextPanel.actions.collapsePanel')
                  : t('contextPanel.actions.expandPanel')
              }
              onPress={() => {
                desktopState.contextPanelExpanded.set(!desktopState.contextPanelExpanded());
              }}
            >
              <Icon
                name={desktopState.contextPanelExpanded() ? 'collapse-diagonal' : 'expand-diagonal'}
                size={14}
                color={p().mutedForeground}
              />
            </WorkbenchIconButton>

            {!windows && (
              <Button
                testID="desktop-workbench-close"
                accessibilityLabel={t('contextPanel.actions.closePanel')}
                style={{
                  width: 26,
                  height: 26,
                  borderRadius: 7,
                  alignItems: 'center',
                  justifyContent: 'center',
                  ...desktopSpringTransition(),
                }}
                hoverStyle={desktopCloseButtonHoverStyle(false)}
                activeStyle={DESKTOP_CLOSE_ACTIVE_STYLE}
                onPress={() => {
                  dismissDesktopSelection();
                  batch(() => {
                    desktopState.contextPanelOpen.set(false);
                    desktopState.contextPanelExpanded.set(false);
                  });
                  schedulePersistDesktopLayout();
                }}
              >
                <Icon name="close" size={14} color={p().mutedForeground} />
              </Button>
            )}
          </View>
        </View>

        <View style={{ flex: 1, flexDirection: 'row' }}>
          <ResizablePanelGroup
            axis="horizontal"
            style={{ flex: 1 }}
            handleClass={DESKTOP_SPLIT_HANDLE_CLASS}
            handleThumbClass={DESKTOP_SPLIT_THUMB_CLASS}
          >
            <ResizablePanel visible={showDocPane() || !showRightRail()} minSize={240}>
              <View style={{ flex: 1, position: 'relative' }}>
                <If when={showStartPage()}>
                  <View testID="desktop-workbench-start" style={{ flex: 1, justifyContent: 'center', alignItems: 'center', paddingHorizontal: 24 }}>
                    <View style={{ width: '100%', maxWidth: 272, gap: 8 }}>
                      <If when={desktopCanOpenBtw(desktopState.activeChat())}>
                        {launchButton('btw', 'chat-thread', t('chat.btw.title'))}
                      </If>
                      {actions.map(([kind, icon, label]) => launchButton(kind, icon, label))}
                    </View>
                  </View>
                </If>
                <Each of={retainedTabEntries()} key={tab => `${connKey()}:${tab.id}`}>
                  {tabAccessor => {
                    const tab = () => tabAccessor();
                    const selected = () => desktopState.contextPanelOpen() && activeTab()?.id === tab().id;
                    let lastW = 0;
                    let lastH = 0;
                    return (
                      <View
                        accessibilityElementsHidden={!selected()}
                        onLayout={e => {
                          if (untracked(selected) && e.bounds.size.width > 0 && e.bounds.size.height > 0) {
                            lastW = e.bounds.size.width;
                            lastH = e.bounds.size.height;
                          }
                        }}
                        style={
                          selected()
                            ? {
                                position: 'absolute',
                                top: 0,
                                left: 0,
                                right: 0,
                                bottom: 0,
                                visibility: 'visible',
                                zIndex: 1,
                                pointerEvents: 'auto',
                              }
                            : {
                                position: 'absolute',
                                top: 0,
                                left: 0,
                                ...(lastW > 0 && lastH > 0
                                  ? { width: lastW, height: lastH }
                                  : { right: 0, bottom: 0 }),
                                visibility: 'hidden',
                                zIndex: 0,
                                pointerEvents: 'none',
                              }
                        }
                      >
                        <If when={tab().kind === 'file'}>
                          <DesktopFileTabContent
                            tab={tab() as Extract<DesktopContextTab, { kind: 'file' }>}
                            active={selected}
                          />
                        </If>
                        <If when={tab().kind === 'diff' && tab().id.startsWith('working-diff:')}>
                          <DesktopGitDirectoryChanges
                            directory={(tab() as DesktopDiffContextTab).directory}
                            workingTab={() => tab() as DesktopDiffContextTab}
                            visible={selected}
                          />
                        </If>
                        <If when={tab().kind === 'diff' && !tab().id.startsWith('working-diff:')}>
                          <DesktopDiffTabContent
                            tab={tab() as Extract<DesktopContextTab, { kind: 'diff' }>}
                            active={selected}
                          />
                        </If>
                        <If when={tab().kind === 'context'}>
                          <DesktopContextUsagePane
                            tab={tab() as Extract<DesktopContextTab, { kind: 'context' }>}
                            active={selected}
                          />
                        </If>
                        <If when={tab().kind === 'terminal'}>
                          <If when={selected()}><TerminalSlot id={tab().id} /></If>
                        </If>
                        <If when={tab().kind === 'browser'}>
                          <DesktopBrowserTabContent tab={tab() as Extract<DesktopContextTab, { kind: 'browser' }>} />
                        </If>
                        <If when={tab().kind === 'btw'}>
                          <DesktopBtwTabContent
                            tab={tab() as Extract<DesktopContextTab, { kind: 'btw' }>}
                            active={selected}
                            onOpenFile={(filePath, dir) =>
                              desktopOpenContextTab({
                                id: `file:${filePath}`,
                                kind: 'file',
                                title: basename(filePath) || filePath,
                                directory: dir,
                                path: filePath,
                              })
                            }
                          />
                        </If>
                        <If when={tab().kind === 'chat'}>
                          <DesktopChatTabContent
                            tab={tab() as Extract<DesktopContextTab, { kind: 'chat' }>}
                            active={selected}
                          />
                        </If>
                      </View>
                    );
                  }}
                </Each>
              </View>
            </ResizablePanel>

            <ResizablePanel
              visible={showRightRail()}
              size={showDocPane() ? desktopState.rightSidebarWidth() : undefined}
              minSize={DESKTOP_GEOMETRY.rightSidebarMinWidth}
              maxSize={showDocPane() ? DESKTOP_GEOMETRY.rightSidebarMaxWidth : undefined}
              fixed={showDocPane()}
              onResize={e => {
                const next = Math.round(e.size);
                if (next !== untracked(desktopState.rightSidebarWidth)) {
                  desktopState.rightSidebarWidth.set(next);
                  schedulePersistDesktopLayout();
                }
              }}
            >
              <View
                style={{
                  flex: 1,
                  backgroundColor: 'transparent',
                  borderLeftWidth: showDocPane() ? 0.5 : 0,
                  borderLeftColor: desktopGlassDividerColor(),
                }}
              >
                <View style={{ flex: 1, display: desktopState.rightSidebarTab() === 'files' ? 'flex' : 'none' }}>
                  <If when={filesMounted()}>
                    <Each of={[`${connKey()}`]} key={k => k}>
                      {() => <DesktopFilesTreePane directory={directory()} />}
                    </Each>
                  </If>
                </View>
                <View style={{ flex: 1, display: desktopState.rightSidebarTab() === 'git' ? 'flex' : 'none' }}>
                  <If when={gitMounted()}>
                    <DesktopGitSidebarPane
                      directory={directory()}
                      visible={() =>
                        desktopState.contextPanelOpen() &&
                        desktopState.rightSidebarOpen() &&
                        desktopState.rightSidebarTab() === 'git'
                      }
                    />
                  </If>
                </View>
              </View>
            </ResizablePanel>
          </ResizablePanelGroup>
        </View>
      </View>
    </View>
  );
}
