import { cleanup, computed, createMotion, effect, lifecycle, platform, reduceMotion, safeArea, Scroll, signal, Text, untracked, View, windowSize, type Signal } from 'nsh';
import { token } from './appearance-colors';
import { Button, TextView, type TextViewImage } from 'nsh/base';
import { createActive, createInterval, createStore } from './kit';
import { chatPressFeedback } from './chat-haptics';
import { t } from './i18n';
import { record, text, unwrap, type ChatTarget, type Row } from './model';
import { app, captureHostOperation, sessionWork } from './state';
import { canDetachShellCommand, CODE_EXEC_TOOLS, DIFF_FILE_TOOLS, DIRECT_FILE_TOOLS, SHELL_TOOLS, TODO_TOOLS, isFileSearchToolName, isPathToolName, isWebMarkdownToolName, nativeMultiFileEntries, nativeQuestionBody, nativeQuestionCount, nativeReadImagePath, nativeReadImageResult, nativeSearchOutput, nativeToolDescription, nativeToolDescriptionIsPath, nativeToolDetails, nativeToolDuration, nativeToolLineDiffTotals, type NativeQuestionBody, type NativeToolFile } from './transcript-tools-model';
import { toolIconSpec } from './shared/components/chat/message/parts/toolIconModel';
import { getSkillNameFromToolPart } from './shared/components/chat/message/parts/skillToolGrouping';
import { parseShellOutput } from './shared/components/chat/message/parts/shellOutputModel';
import { formatToolInput, resolveToolDisplayName } from './shared/lib/toolHelpers';
import { toTodoStatus } from './shared/components/chat/todo/todoStatus';
import type { I18nKey } from './shared/lib/i18n/messages/en';
import { NativeAgentAvatar } from './chat-identity';
import { NativeTaskProgress, NativeTodoItemRow } from './chat-tasks';
import { NativeCharacterFadeText, NativeFadeInText, NativeShimmerText } from './text-motion';
import { androidMotionInFlight } from './glass-surface';
import { Icon } from './Icon';
import { NativeFileTypeIcon } from './file-type-icon';
import { nativeChatTextStyle, nativeToolPaletteTokens, nativeToolRailStyle } from './appearance';
import { nativeAssistantMarkdownTextStyle, nativeTranscriptMarkdownStyles } from './transcript-body-markdown';
import { NativeAttachmentCard } from './attachment-card';
import { NativeImagePreview } from './native-image-preview';
import { navigationIconActionClass } from './navigation-actions';
import { NativeSheet } from './native-sheet';
import { desktopGlassDividerColor, desktopGlassHoverFill } from './desktop-theme';
import { NativeShellOutputInspector } from './shell-output-inspector';
import { NativeSearchOutputInspector } from './search-output-inspector';
import { sameRuntimeScope, type RuntimeScope } from './runtime-scope';

export type NativeToolRowProps = {
  shellSnapshot?: () => import('./desktop-work-status').ShellSnapshot | undefined;
  onTranscriptLink?: import('./transcript-file-links').TranscriptLinkAction;
  childExecuting?: (id: string) => boolean; tool: Row; target: ChatTarget;
  /** Host generation + active chat fence; also checked before every navigation. */ current: () => boolean;
  onOpenChat?: (target: ChatTarget) => void; onOpenFile?: (path: string, target: ChatTarget, line?: number) => void; onOpenReadImageFile?: (path: string, directory: string) => void;
  materializeReadImage?: () => Promise<Row | undefined>; materializeTool?: () => Promise<void>;
  /** Held by the turn so a row rebuilt by virtualization keeps its disclosure. */ disclosure?: Signal<boolean>;
  /** Under a parallel-Agent header the task description leads and the repeated Agent name recedes. */ agentGroup?: boolean;
  onOpenLink?: (href: string) => void;
  /** Patch is historical tool data, never substituted with the current working-tree diff. */ onOpenDiff?: (path: string | undefined, target: ChatTarget, files: NativeToolFile[]) => void;
  /** Reports transient navigation failures via the host toast rather than inline row text. */ onError?: (key: I18nKey) => void;
};

const action = 'min-h-9 px-2 py-1 rounded-lg active:bg-accent disabled:opacity-40 items-center justify-center', toolDisplayName = (name: string) => resolveToolDisplayName(name, t);
const RawToolText = (props: { value: string; error?: boolean }) => {
  const color = () => token(props.error ? 'destructive' : 'foreground');
  const style = () => ({ ...nativeChatTextStyle('assistant'), color: color() });
  return <TextView document={{ blocks: [{ type: 'codeBlock', code: props.value }] }} selectable codeBlockActions={[{ id: 'copy' }]} style={style()} styles={nativeTranscriptMarkdownStyles('assistant', false, color())} />;
};

/** Shared +added / -removed inline diff totals for tool rows and process/activity headers. */
export function NativeDiffCounts(props: { added?: number | null; removed?: number | null; showZero?: boolean; slashColor?: string; style?: ReturnType<typeof nativeChatTextStyle>; gap?: boolean }) {
  const show = () => props.showZero ? (props.added != null || props.removed != null) : ((props.added ?? 0) > 0 || (props.removed ?? 0) > 0);
  const st = () => props.style ?? nativeToolLabelStyle(), hasAdd = () => props.showZero || (props.added ?? 0) > 0, hasRem = () => props.showZero || (props.removed ?? 0) > 0;
  return <If when={show()}><View class={props.gap ? 'flex-row items-center gap-0.5' : 'flex-row'} style={{ flexShrink: 0 }}>
    <If when={hasAdd()}><Text class="text-success" style={st()}>+{props.added ?? 0}</Text></If>
    <If when={hasAdd() && hasRem()}><Text class="text-muted-foreground" style={props.slashColor ? { ...st(), color: props.slashColor } : st()}>/</Text></If>
    <If when={hasRem()}><Text class="text-destructive" style={st()}>-{props.removed ?? 0}</Text></If>
  </View></If>;
}

/** Same 3×3, 12pt/2400ms wave as Web LatticeOrb, animated on the native thread. */
export const NativeToolChevron = (props: { expanded: boolean; size?: number; testID?: string }) =>
  <View testID={props.testID} style={{ flexShrink: 0, opacity: 0.7 }}><Icon name={props.expanded ? 'arrow-down-s' : 'arrow-right-s'} size={props.size ?? 14} color={nativeToolPaletteTokens()?.mutedForeground ?? token('muted-foreground')} /></View>;

const isToolDesktop = () => {
  try {
    return platform?.desktop === true;
  } catch {
    return false;
  }
};
const isToolForeground = () => isToolDesktop() ? lifecycle() !== 'background' : lifecycle() === 'active';

export function RunningToolIcon(props: { name: ReturnType<typeof toolIconSpec>['name']; current: () => boolean; color?: string }) {
  const motion = createMotion();
  effect(() => {
    const writing = props.name === 'pencil' || props.name === 'file-edit';
    motion.stop();
    motion.reset();
    if (!props.current() || !isToolForeground() || reduceMotion() || androidMotionInFlight()) return;
    void motion.play({
      keyframes: writing
        ? [{ translateX: -1.5, translateY: 0 }, { translateX: -1, translateY: -1.5 }, { translateX: 0, translateY: 0 }, { translateX: 1, translateY: -1 }, { translateX: 2, translateY: 0 }, { translateX: -1.5, translateY: 0 }]
        : [{ opacity: 1 }, { opacity: .45 }, { opacity: 1 }],
      duration: writing ? 1050 : 1450, iterations: 'infinite', easing: 'easeInOut',
    });
  });
  cleanup(() => motion.stop());
  return <View style={motion.style}><Icon name={props.name} size={14} color={props.color} /></View>;
}

export function NativeToolOrb(props: { current: () => boolean; color?: string; size?: number }) {
  const size = () => props.size ?? (isToolDesktop() ? 14 : 12);
  const scale = () => size() / 28;
  const dot = () => 4 * scale();
  const color = () => props.color ?? nativeToolPaletteTokens()?.icon ?? String(token('muted-foreground'));
  return <View style={{ width: size(), height: size() }}><Each of={[0, 1, 2, 3, 4, 5, 6, 7, 8]}>{index => {
    const x = index() % 3, y = Math.floor(index() / 3), center = x === 1 && y === 1, motion = createMotion({ initial: { opacity: .16 } });
    let playing = false;
    effect(() => {
      const running = props.current() && isToolForeground() && !reduceMotion() && !androidMotionInFlight();
      if (running === playing) {
        if (!running) motion.opacity.set(center ? 1 : .16);
        return;
      }
      playing = running;
      if (!running) { motion.stop(); motion.opacity.set(center ? 1 : .16); return; }
      void motion.play({ keyframes: [{ offset: 0, opacity: .16 }, { offset: .35, opacity: 1 }, { offset: 1, opacity: .16 }], duration: 2400, delay: Math.hypot(x - 1, y - 1) * 700 - (center ? 180 : 0), iterations: 'infinite', easing: 'easeInOut' });
    });
    cleanup(() => { playing = false; motion.stop(); });
    return <View style={{ position: 'absolute', left: (2 + x * 10) * scale(), top: (2 + y * 10) * scale(), width: dot(), height: dot(), borderRadius: dot() / 2, backgroundColor: color(), opacity: motion.opacity }} />;
  }}</Each></View>;
}

export const nativeToolLabelStyle = () => { const style = nativeChatTextStyle('meta'); return { ...style, lineHeight: Math.max(isToolDesktop() ? 24 : 20, style.fontSize) }; };

export function NativeToolRow(props: NativeToolRowProps) {
  const desktop = platform?.desktop === true;
  const fileActionClass = desktop ? 'h-7 px-2.5 rounded-md hover:bg-accent active:bg-accent disabled:opacity-40 items-center justify-center' : action;
  const localExpanded = signal(false), disclosure = computed(() => props.disclosure ?? localExpanded), expanded = () => disclosure()(), setExpanded = (v: boolean) => disclosure().set(v);
  const [ui, setUi] = createStore({ shellAction: '', shellError: '', pendingOpen: false, skillPreview: null as { title: string; markdown: string } | null, skillOpen: false, shellOpen: false, shellMounted: false, codeOpen: false, codeMounted: false, searchOpen: false, searchMounted: false, toolMaterializing: false, toolMaterializeFailed: false, readPreview: null as { src: string; path: string; scope: RuntimeScope; toolID: Row['id'] } | null });
  const skillPreview = ui.skillPreview, now = signal(Date.now()), current = createActive(() => props.current(), false);
  const details = computed(() => nativeToolDetails(props.tool)), multi = computed(() => nativeMultiFileEntries(details())), question = computed(() => nativeQuestionBody(details()));
  const renderImage = (image: TextViewImage) => <NativeAttachmentCard
    file={{ type: 'file', url: image.src, filename: image.alt, mime: 'image/*' }}
    target={props.target}
    current={current}
  />;
  const shellResult = computed(() => {
    const d = details();
    if (d.name !== 'bash') return;
    if (d.slim || !d.output) {
      const snapshot = props.shellSnapshot?.();
      const id = snapshot?.byCall.get(String(props.tool.id));
      const path = id && snapshot?.jobs.get(id)?.logPath;
      if (id && path) return { id, path, blocked: false };
    }
    if (!d.output.startsWith('{') || d.output.length > 8192) return;
    try {
      const result = record(JSON.parse(d.output));
      if (result.status === 'blocked' && result.code === 'foreground_wait') return { blocked: true, id: '', path: '' };
      if (result.status === 'background' && typeof result.task_id === 'string' &&
          /^run_[a-f0-9]{32}$/i.test(result.task_id) && typeof result.logPath === 'string' &&
          result.logPath.replaceAll('\\', '/').endsWith('/tasks/' + props.target.id + '/' + result.task_id + '.log')) {
        return { blocked: false, id: result.task_id, path: result.logPath };
      }
    } catch { /* Ordinary shell output. */ }
  });
  const logPath = () => shellResult()?.path;
  const background = () => logPath() ? props.shellSnapshot?.()?.jobs.get(shellResult()!.id) : undefined;
  const isTodo = () => TODO_TOOLS.has(details().name), todoDone = () => details().todos.filter(x => x.status === 'completed').length, active = () => details().active || background()?.status === 'running', shell = () => SHELL_TOOLS.has(details().name), codeExec = () => CODE_EXEC_TOOLS.has(details().name), fileSearch = () => isFileSearchToolName(details().name), sheetInspector = () => shell() || codeExec() || fileSearch(), toolID = () => String(props.tool.id || details().name);
  async function controlShell(action: 'background' | 'stop') {
    if (!current() || ui.shellAction()) return;
    const op = captureHostOperation();
    const id = toolID(), session = props.target.id;
    const path = '/api/session/' + encodeURIComponent(session) + '/commands';
    const valid = () => current() && op.current() && toolID() === id && props.target.id === session;
    setUi({ shellAction: action, shellError: '' });
    try {
      const rows = record(unwrap(await op.request(path + '/status'))).commands;
      if (!valid()) return;
      const job = Array.isArray(rows) && rows.find(row => row.status === 'running' && (logPath() ? row.id === shellResult()?.id && action === 'stop' : row.callID === id && !row.background));
      if (!job || !active()) throw new Error('Command ended');
      const result = record(unwrap(await op.request(path + '/' + action, 'POST', { id: job.id })));
      if (result[action === 'stop' ? 'stopping' : 'background'] !== true) throw new Error('Action not confirmed');
    } catch {
      if (valid()) setUi('shellError', action === 'stop' ? t('chat.workStatus.shell.stopFailed') : t('chat.overview.detachFailed'));
    } finally {
      if (valid()) setUi('shellAction', '');
    }
  }
  let openingReadImage = false, previousToolID: string | undefined;
  // Reset transient per-tool state when a recycled List cell switches to another tool.
  effect(() => { const id = toolID(); if (previousToolID !== undefined && id !== previousToolID) untracked(() => { localExpanded.set(false); setUi.reset(); openingReadImage = false; }); previousToolID = id; });
  const parsedShell = computed(() => shell() && ui.shellMounted() ? parseShellOutput(shellResult()?.blocked ? t('chat.shell.reason') : details().output, details().exitCode) : null);
  const parsedCode = computed(() => codeExec() && ui.codeMounted() ? parseShellOutput(details().output, null) : null);
  const parsedSearch = computed(() => fileSearch() && ui.searchMounted() ? nativeSearchOutput(details(), props.target.directory) : null);
  async function triggerToolMaterialize() {
    if (!current() || !details().slim || !props.materializeTool || ui.toolMaterializing()) return;
    const id = toolID(); setUi({ toolMaterializing: true, toolMaterializeFailed: false });
    try { await props.materializeTool(); if (current() && toolID() === id && details().slim) setUi('toolMaterializeFailed', true); }
    catch { if (current() && toolID() === id) setUi('toolMaterializeFailed', true); } finally { if (toolID() === id) setUi('toolMaterializing', false); }
  }
  const rowStyle = nativeToolLabelStyle, palette = nativeToolPaletteTokens, failed = () => background()?.status === 'failed' || ['error', 'failed'].includes(details().status);
  const taskBusy = () => { const d = details(); return d.task && !failed() && (active() || !!d.sessionID && props.childExecuting?.(d.sessionID) === true); };
  const grouped = () => props.agentGroup === true && details().task, titleColor = () => grouped() ? palette()?.description : palette()?.title, descriptionColor = () => grouped() ? palette()?.title : palette()?.description;
  const titleStyle = () => ({ ...rowStyle(), color: failed() ? palette()?.error : titleColor(),
    maxWidth: '50%' as const, flexShrink: 1, minWidth: 0, numberOfLines: 1, textOverflow: 'ellipsis' as const });
  const icon = () => toolIconSpec(details().name), skillName = computed(() => details().name === 'skill' ? getSkillNameFromToolPart(props.tool) : null), hasSkillOutput = () => details().name === 'skill' && details().status === 'completed' && !!details().output.trim();
  const filePath = () => { const d = details(); return d.name === 'skill' || isTodo() ? '' : d.path || (d.files.length === 1 ? d.files[0].path : ''); };
  const descriptionText = () => {
    const count = nativeQuestionCount(details());
    if (count !== undefined) return t(count === 1 ? 'chat.toolPart.askedQuestion' : 'chat.toolPart.askedQuestions', { count });
    return skillName() || nativeToolDescription(details(), props.target.directory);
  };
  const descriptionIsPath = () => !skillName() && nativeToolDescriptionIsPath(details());
  const totals = computed(() => nativeToolLineDiffTotals(props.tool, details().name));
  const directFile = () => {
    if (!props.onOpenFile || props.target.kind !== 'session') return undefined;
    const d = details();
    if (DIRECT_FILE_TOOLS.has(d.name)) return d.path && !d.path.endsWith('/') ? d.path : undefined;
    const p = d.name === 'skill' ? (d.path || text(record(record(props.tool.state).metadata ?? props.tool.metadata).dir).trim()) : '';
    return !p || p === '<built-in>' ? undefined : /\/skill\.md$/i.test(p) ? p : `${p.replace(/\/+$/, '')}/SKILL.md`;
  };
  const readImagePath = computed(() => details().name === 'read' && details().status === 'completed' ? nativeReadImagePath(details().path, props.target.directory) : undefined), diffTool = () => DIFF_FILE_TOOLS.has(details().name);
  const navigation = () => hasSkillOutput() || !!readImagePath() && !expanded() && !!app.runtimeScope() || ((details().task && !!props.onOpenChat) || !!directFile() || (diffTool() && (!!details().files[0] || details().name === 'apply_patch' && !!props.onOpenDiff)));
  effect(() => { if (!current()) setUi({ skillOpen: false, shellOpen: false, codeOpen: false, searchOpen: false }); });
  createInterval(() => now.set(Date.now()), () => (shell() || codeExec()) && active() && details().start !== undefined && details().end === undefined ? 250 : false, { active: current });
  const durationText = () => background() ? nativeToolDuration(0, background()!.seconds * 1000, undefined, t) : nativeToolDuration(details().start, details().end, active() ? now() : undefined, t);
  const title = () => shellResult()?.blocked ? t('chat.shell.blocked') : logPath()
    ? t(background()?.status === 'completed' ? 'chat.todo.completed' : background()?.status === 'failed' ? 'chat.overview.failed'
      : background()?.status === 'stopped' ? 'chat.workStatus.shell.stopped' : !background() && props.shellSnapshot?.() ? 'chat.shell.interrupted' : 'chat.workStatus.section.background')
    : details().agent ? details().agent!.charAt(0).toUpperCase() + details().agent!.slice(1) : (details().task && !details().sessionID && !['completed', 'error'].includes(details().status) ? t('chat.assistantStatus.delegatingTask') : toolDisplayName(details().name));
  const navigate = (work: () => void) => { if (current()) try { work(); } catch { if (current()) props.onError?.('common.unavailable'); } };
  const openChild = () => { const id = details().sessionID; if (!id) return; const known = sessionWork().identities.get(id); navigate(() => props.onOpenChat?.({ kind: 'session', id, title: known?.title || details().title || details().description || id, directory: known?.directory || props.target.directory })); };
  effect(() => { if (ui.pendingOpen() && details().sessionID && current()) { setUi('pendingOpen', false); openChild(); } });
  const readCurrent = (scope: RuntimeScope, id: Row['id'], path: string) => current() && isToolForeground() && props.tool.id === id && readImagePath() === path && sameRuntimeScope(scope, app.runtimeScope());
  async function openReadImage(path: string) {
    const scope = app.runtimeScope(), tool = props.tool;
    if (!scope || !readCurrent(scope, tool.id, path) || openingReadImage || ui.readPreview()) return;
    openingReadImage = true;
    try {
      const full = tool.slim === true ? await props.materializeReadImage?.() : tool;
      if (!readCurrent(scope, tool.id, path)) return;
      const src = full && nativeReadImageResult(full, props.target);
      if (src) setUi('readPreview', { src, path, scope, toolID: tool.id });
      else if (props.onOpenReadImageFile) navigate(() => props.onOpenReadImageFile?.(path, props.target.directory));
      else if (directFile()) navigate(() => props.onOpenFile?.(path, props.target, details().line));
      else setExpanded(!expanded());
    } finally { openingReadImage = false; }
  }
  async function openToolChanges() {
    if (details().slim && props.materializeTool && props.onOpenDiff) {
      if (ui.toolMaterializing()) return;
      const id = toolID(), scope = app.runtimeScope(), target = props.target;
      await triggerToolMaterialize();
      if (!current() || !isToolForeground() || toolID() !== id || !sameRuntimeScope(scope, app.runtimeScope()) ||
          props.target.id !== target.id || props.target.directory !== target.directory) return;
    }
    const d = details(), first = d.files[0];
    const multiple = !!first && d.files.some(f => f.path !== first.path);
    if (props.onOpenDiff && (d.name === 'apply_patch' || multiple || !!(first && (first.patch || first.before !== undefined || first.after !== undefined)))) return navigate(() => props.onOpenDiff?.(first && !multiple ? first.path : undefined, props.target, d.files));
    if (first && props.onOpenFile) return navigate(() => props.onOpenFile?.(first.path, props.target, d.line));
    setExpanded(!expanded());
  }
  function mainPress() {
    if (!current()) return; chatPressFeedback();
    const d = details();
    if (hasSkillOutput()) { if (skillPreview()) return; const output = d.output.trim(), wrapped = /^<skill_content\b[^>\r\n]*>\r?\n?([\s\S]*)<\/skill_content>$/.exec(output); return setUi({ skillPreview: { title: skillName() || title(), markdown: wrapped?.[1].trim() ?? output }, skillOpen: true }); }
    if (d.task && props.onOpenChat) return d.sessionID ? openChild() : setUi('pendingOpen', true);
    const imagePath = readImagePath(), path = directFile();
    if (imagePath && app.runtimeScope()) { void openReadImage(imagePath); return; }
    if (path) return navigate(() => props.onOpenFile?.(path, props.target, d.line));
    if (diffTool()) return void openToolChanges();
    if (logPath() && props.onTranscriptLink) return props.onTranscriptLink({ path: logPath()! });
    if (shell()) { setUi({ shellMounted: true, shellOpen: true }); if (d.slim && props.materializeTool) void triggerToolMaterialize(); return; }
    if (codeExec()) { setUi({ codeMounted: true, codeOpen: true }); if (d.slim && props.materializeTool) void triggerToolMaterialize(); return; }
    if (fileSearch()) { setUi({ searchMounted: true, searchOpen: true }); if (d.slim && props.materializeTool) void triggerToolMaterialize(); return; }
    setExpanded(!expanded());
  }
  const maxScroll = (ratio: number) => Math.max(0, windowSize().height - safeArea().top - safeArea().bottom) * ratio;
  return <View>
    <View class="gap-1">
      <View class="flex-row items-center gap-1">
        <Button testID={details().task && details().sessionID ? `tool-session-${details().sessionID}` : `tool-expand-${toolID()}`} class={multi().length > 0 ? 'min-h-6 w-full min-w-0 flex-row flex-wrap flex-1 items-center rounded-lg py-0.5' : 'min-h-6 min-w-0 flex-row flex-1 items-center gap-1.5 rounded-lg py-0.5'} activeStyle={{ backgroundColor: `color-mix(in srgb, ${token('foreground')} 5%, transparent)` }} style={multi().length > 0 ? { columnGap: 8, rowGap: 2 } : undefined} hitSlop={8} disabled={!current()} onPress={mainPress} accessibilityLabel={title()}>
          <View class="items-center justify-center" style={{ width: desktop ? 14 : 16, height: desktop ? 24 : 16 }}><If when={details().task && !!(details().agent || details().sessionID)} else={<If when={active()} else={<If when={isTodo() && details().todos.length > 0} else={<Icon name={icon().name} size={icon().size} color={failed() ? palette()?.error : palette()?.icon} />}><NativeTaskProgress completed={todoDone()} total={details().todos.length} active={current()} size={14} color={palette()?.icon} /></If>}><If when={desktop} else={<NativeToolOrb current={current} color={palette()?.icon} />}><RunningToolIcon current={current} name={icon().name} color={palette()?.icon} /></If></If>}><NativeAgentAvatar name={details().sessionID || details().agent} size={14} /></If></View>
          <If when={active() || taskBusy()} else={<NativeCharacterFadeText class={failed() ? 'text-destructive font-medium' : 'text-muted-foreground font-medium'} style={titleStyle()} text={title()} current={current} />}><NativeShimmerText testID={details().task && details().sessionID ? `tool-session-working-${details().sessionID}` : undefined} class="text-muted-foreground font-medium" active text={title()} shimmerBaseColor={titleColor()} highlightColor={palette()?.foreground} style={titleStyle()} current={current} /></If>
          <If when={multi().length > 0} else={
            <View class="flex-1 min-w-0 flex-row items-center gap-1.5">
              <If when={!!filePath()}><NativeFileTypeIcon path={filePath()} isDirectory={/[\\/]$/.test(filePath())} size={13} /></If>
              <If when={!!descriptionText()}><NativeFadeInText class="text-muted-foreground min-w-0" style={{ ...rowStyle(), color: descriptionColor(), flexShrink: 1, numberOfLines: 1, textOverflow: descriptionIsPath() ? 'ellipsis-middle' : 'ellipsis' }} text={descriptionText()} current={current} /></If>
              <If when={!!totals()}><NativeDiffCounts added={totals()!.added} removed={totals()!.removed} showZero={totals()!.showZero} /></If>
              <If when={details().todos.length > 0}><Text testID={`tool-todo-count-${toolID()}`} class="text-muted-foreground" style={{ ...rowStyle(), color: palette()?.mutedForeground ?? token('muted-foreground'), fontVariant: ['tabular-nums'], flexShrink: 0 }}>{todoDone()}/{details().todos.length}</Text></If>
            </View>
          }>
            <Each of={multi()} key={entry => entry.path}>{entry => <View class="flex-row items-center gap-1" style={{ maxWidth: '100%', flexShrink: 1, minWidth: 0 }}><NativeFileTypeIcon path={entry().path} size={13} /><Text class="text-muted-foreground" style={{ ...rowStyle(), color: palette()?.description, flexShrink: 1, minWidth: 0, numberOfLines: 1, textOverflow: 'ellipsis-middle' }}>{entry().name}</Text><NativeDiffCounts added={entry().added} removed={entry().removed} showZero slashColor={palette()?.description} /></View>}</Each>
          </If>
          {/* A stable trailing time column keeps the command start and disclosure aligned across ticks. */}
          <If when={(shell() || codeExec()) && !!durationText()}>
            <Text testID={`tool-duration-${toolID()}`} class="text-muted-foreground"
              style={{ ...rowStyle(), color: palette()?.mutedForeground ?? token('muted-foreground'), opacity: .8,
                fontVariant: ['tabular-nums'], width: Math.ceil(rowStyle().fontSize * 5.5), flexShrink: 0, textAlign: 'right', numberOfLines: 1 }}>
              {durationText()}
            </Text>
          </If>
          <If when={!navigation()}><NativeToolChevron expanded={sheetInspector() ? false : expanded()} /></If>
        </Button>
        <If when={desktop && !!logPath() && !!props.onTranscriptLink}>
          <Button testID={'tool-log-' + toolID()} class={fileActionClass} tooltip={logPath()} accessibilityLabel={t('chat.shell.log')}
            onPress={() => props.onTranscriptLink?.({ path: logPath()! })}
            onContextMenu={e => props.onTranscriptLink?.({ path: logPath()! }, e.pagePosition)}>
            <Icon name="file-text" size={14} color={palette()?.mutedForeground ?? token('muted-foreground')} />
          </Button>
        </If>
        <If when={desktop && props.target.kind === 'session' && details().name === 'bash' && active() && (!!logPath() || (details().status === 'running' && details().input.run_in_background !== true))}>
          <If when={!logPath() && canDetachShellCommand(details().input.command)}>
            <Button testID={`tool-background-${toolID()}`} class={fileActionClass}
              disabled={!!ui.shellAction()} onPress={() => void controlShell('background')}>
              <Text class="text-xs text-muted-foreground">{t('chat.overview.detach')}</Text>
            </Button>
          </If>
          <Button testID={`tool-stop-${toolID()}`} class={fileActionClass} accessibilityLabel={t('chat.workStatus.shell.stop')}
            tooltip={t('chat.workStatus.shell.stop')} disabled={!!ui.shellAction()} onPress={() => void controlShell('stop')}>
            <Icon name="stop" size={14} color={palette()?.mutedForeground ?? token('muted-foreground')} />
          </Button>
        </If>
        <If when={navigation() && details().task}><Button testID={`tool-details-${toolID()}`} class="min-h-0 h-6 w-6 items-end justify-center rounded-lg" activeStyle={{ backgroundColor: `color-mix(in srgb, ${token('foreground')} 6%, transparent)` }} hitSlop={8} accessibilityLabel={t('chat.toolPart.output')} disabled={!current()} onPress={() => setExpanded(!expanded())}><NativeToolChevron expanded={expanded()} /></Button></If>
      </View>
      <If when={!!ui.shellError() && active()}>
        <Text class="text-xs text-muted-foreground">{ui.shellError()}</Text>
      </If>
      <If when={expanded() && !sheetInspector()}>
        <If when={isTodo() && details().todos.length > 0}><Scroll testID={`tool-todo-scroll-${toolID()}`} style={{ maxHeight: maxScroll(.46) }} contentClass="ml-2 pl-3 border-l py-0.5" contentStyle={nativeToolRailStyle()}><Each of={details().todos}>{(todo, index) => <NativeTodoItemRow testID={`tool-todo-${toolID()}-${index()}`} content={String(todo().content || '')} status={toTodoStatus(text(todo().status))} divider={index() > 0} textStyle={rowStyle()} current={current} />}</Each></Scroll></If>
        <If when={!(isTodo() && details().todos.length > 0)}>
          <Each of={details().files} key={file => file.path}>{file => <View class="gap-1">
            <View class="flex-row items-center gap-2"><NativeFileTypeIcon path={file().path} size={14} /><Text class="flex-1 min-w-0 text-sm" style={{ color: token('foreground') }}>{file().path}{file().additions === undefined ? '' : ` +${file().additions}`}{file().deletions === undefined ? '' : ` −${file().deletions}`}</Text></View>
            <View class="flex-row flex-wrap gap-2">
              <If when={!!props.onOpenFile}><Button class={fileActionClass} disabled={!current()} onPress={() => navigate(() => props.onOpenFile?.(file().path, props.target, details().line))}><Text class={desktop ? 'text-xs' : ''} style={{ color: token('foreground') }}>{t('chat.toolPart.openFileAtFirstChange')}</Text></Button></If>
              <If when={!!props.onOpenDiff && !!(file().patch || file().before !== undefined || file().after !== undefined)}><Button class={fileActionClass} disabled={!current()} onPress={() => navigate(() => props.onOpenDiff?.(file().path, props.target, details().files))}><Text class={desktop ? 'text-xs' : ''} style={{ color: token('foreground') }}>{t('chat.toolPart.openFileDiff')}</Text></Button></If>
            </View>
          </View>}</Each>
          <Scroll style={{ maxHeight: maxScroll(.4) }} contentClass="ml-2 pl-3 border-l py-1 gap-2" contentStyle={nativeToolRailStyle()}>
            <If when={question()?.kind === 'answers'}><Each of={(question() as Extract<NativeQuestionBody, { kind: 'answers' }>).items}>{item => <View testID="tool-question-answer" class="gap-0.5"><Text style={{ ...nativeChatTextStyle('meta'), color: token('muted-foreground') }}>{item().question}</Text><View selectable><Text style={{ ...rowStyle(), color: token('foreground') }}>{item().answer}</Text></View></View>}</Each></If>
            <If when={question()?.kind === 'questions'}><Each of={(question() as Extract<NativeQuestionBody, { kind: 'questions' }>).items}>{item => <View testID="tool-question-asked" class="gap-0.5"><If when={!!item().header}><Text style={{ ...nativeChatTextStyle('meta'), color: token('muted-foreground') }}>{item().header}</Text></If><Text style={{ ...rowStyle(), color: token('foreground') }}>{item().question}</Text><If when={item().options.length > 0}><View class="flex-row flex-wrap gap-1 pt-0.5"><Each of={item().options}>{option => <View class="px-1.5 py-0.5 rounded border" style={{ backgroundColor: `color-mix(in srgb, ${token('muted')} 30%, transparent)`, borderColor: `color-mix(in srgb, ${token('border')} 30%, transparent)` }}><Text style={{ ...nativeChatTextStyle('meta'), color: token('muted-foreground') }}>{option()}</Text></View>}</Each></View></If></View>}</Each></If>
            <If when={question()?.kind === 'cancelled'}><Text style={{ ...rowStyle(), color: token('muted-foreground') }}>{t('chat.todo.cancelled')}</Text></If>
            <If when={question()?.kind === 'awaiting'}><Text style={{ ...rowStyle(), color: token('muted-foreground') }}>{t('chat.toolPart.awaitingResponse')}</Text></If>
            <If when={!navigation() && !question() && !details().todos.length && !details().task && Object.keys(details().input).length > 0}><Text class="italic" style={{ color: token('muted-foreground'), ...rowStyle(), opacity: .7 }}>{typeof details().input.content === 'string' ? text(details().input.content) : formatToolInput(details().input, details().name)}</Text></If>
            <If when={!!details().streamingInput}><RawToolText value={details().streamingInput} /></If>
            <Each of={details().summary}>{entry => <View class="flex-row items-center gap-1.5"><Icon name={toolIconSpec(entry().tool || 'tool').name} size={14} color={palette()?.icon} /><Text style={{ ...rowStyle(), color: token('muted-foreground') }}>{toolDisplayName(entry().tool || 'tool')}</Text><Text class="flex-1 min-w-0" style={{ color: token('muted-foreground'), ...rowStyle(), numberOfLines: 1, textOverflow: isPathToolName(entry().tool || '') ? 'ellipsis-middle' : 'ellipsis' }}>{entry().state?.title}</Text></View>}</Each>
            <If when={!!details().output && !question() && !details().todos.length}><If when={details().task || isWebMarkdownToolName(details().name)} else={<RawToolText value={details().output} />}><TextView markdown={details().output} renderImage={renderImage} selectable links={props.onOpenLink ? 'report' : 'open'} onLinkPress={event => { if (current()) props.onOpenLink?.(event.url); }} style={nativeAssistantMarkdownTextStyle(rowStyle())} styles={nativeTranscriptMarkdownStyles('assistant', false, undefined, 'framed')} /></If></If>
            <If when={!details().slim && !details().output && details().status === 'completed'}><Text class="text-xs" style={{ color: token('muted-foreground') }}>{t('chat.toolPart.noOutputProduced')}</Text></If>
          </Scroll>
        </If>
      </If>
    </View>
    <If when={ui.readPreview()}>{preview => { const v = preview(), activeRead = () => readCurrent(v.scope, v.toolID, v.path); return <NativeImagePreview open items={[{ src: v.src, label: v.path.split('/').at(-1) }]} active={activeRead()} current={activeRead} onOpenChange={() => {}} onClosed={() => setUi('readPreview', null)} />; }}</If>
    <If when={ui.shellMounted() && !!parsedShell()}><NativeShellOutputInspector open={ui.shellOpen()} mounted={ui.shellMounted()} title={nativeToolDescription(details(), props.target.directory) || title()} command={details().command || details().streamingInput} parsed={parsedShell()!} duration={durationText() || undefined} running={active()} slim={details().slim} materializing={ui.toolMaterializing()} materializeFailed={ui.toolMaterializeFailed()} onRetryMaterialize={props.materializeTool ? () => { void triggerToolMaterialize(); } : undefined} error={details().error || undefined} current={current} onOpenChange={o => setUi('shellOpen', o)} onClosed={() => setUi('shellMounted', false)} /></If>
    <If when={ui.codeMounted() && !!parsedCode()}><NativeShellOutputInspector kind="code" codeLanguage={details().codeLanguage || 'javascript'} open={ui.codeOpen()} mounted={ui.codeMounted()} title={(details().description && details().description.toLowerCase() !== 'execute' ? details().description : '') || title()} command={details().code || details().streamingInput} parsed={parsedCode()!} duration={durationText() || undefined} running={active()} slim={details().slim} materializing={ui.toolMaterializing()} materializeFailed={ui.toolMaterializeFailed()} onRetryMaterialize={props.materializeTool ? () => { void triggerToolMaterialize(); } : undefined} error={details().error || undefined} current={current} onOpenChange={o => setUi('codeOpen', o)} onClosed={() => setUi('codeMounted', false)} /></If>
    <If when={ui.searchMounted() && !!parsedSearch()}><NativeSearchOutputInspector open={ui.searchOpen()} mounted={ui.searchMounted()} toolName={details().name} title={title()} parsed={parsedSearch()!} running={active()} slim={details().slim} materializing={ui.toolMaterializing()} materializeFailed={ui.toolMaterializeFailed()} onRetryMaterialize={props.materializeTool ? () => { void triggerToolMaterialize(); } : undefined} error={details().error || undefined} canOpenFile={!!props.onOpenFile && props.target.kind === 'session'} current={current} onOpenFile={(p, l) => navigate(() => props.onOpenFile?.(p, props.target, l))} onOpenChange={o => setUi('searchOpen', o)} onClosed={() => setUi('searchMounted', false)} /></If>
    <If when={!!skillPreview()}><NativeSheet testID="tool-skill-sheet" open={ui.skillOpen()} closeOnSwipe closeOnBackdropPress closeOnEscape detents={[.72, .98]} viewportDetents popupClass={desktop ? undefined : 'bg-background rounded-t-3xl'} onOpenChange={e => setUi('skillOpen', e.open)} onClose={() => setUi('skillPreview', null)}>
      <View
        class={desktop ? 'flex-row items-center gap-2 px-4 py-3' : 'min-h-14 flex-row items-center gap-2 px-4'}
        style={desktop ? { borderBottomWidth: 0.5, borderBottomColor: desktopGlassDividerColor() } : undefined}
      ><Text class={desktop ? 'flex-1 text-sm font-semibold' : 'flex-1 font-medium'} style={{ color: token('foreground'), numberOfLines: 1 }}>{skillPreview()?.title}</Text><Button testID="tool-skill-close" class={desktop ? 'h-7 w-7 rounded-md items-center justify-center' : navigationIconActionClass('sheet')} hoverStyle={desktop ? { backgroundColor: desktopGlassHoverFill() } : undefined} accessibilityLabel={t('mobile.surface.closeAria')} onPress={() => setUi('skillOpen', false)}><Icon name="close" size={desktop ? 15 : 18} /></Button></View>
      <Scroll class="flex-1" contentClass={desktop ? 'px-4 pt-3' : 'px-4'} contentStyle={{ paddingBottom: (desktop ? 16 : 24) + safeArea().bottom }}><TextView testID="tool-skill-markdown" markdown={skillPreview()?.markdown ?? ''} renderImage={renderImage} selectable links="report" options={{ links: false, html: false }} style={nativeAssistantMarkdownTextStyle()} styles={nativeTranscriptMarkdownStyles('assistant', false, undefined, 'framed')} codeBlockActions={[{ id: 'copy' }]} /></Scroll>
    </NativeSheet></If>
  </View>;
}
