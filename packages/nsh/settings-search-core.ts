import { magicCommands, systemCommands } from './prompt-commands';
import type { I18nKey } from './shared/lib/i18n/messages/en';

type SearchPage =
  | 'general'
  | 'notifications'
  | 'voice'
  | 'projects'
  | 'instances'
  | 'providers'
  | 'summary-ai'
  | 'behavior'
  | 'agents'
  | 'commands'
  | 'mcp-servers'
  | 'about'
  | 'mcp'
  | 'sessions';

export type SettingsSearchItem = {
  page: SearchPage;
  id: string;
  title: I18nKey;
  description?: I18nKey;
  keywords: string;
};

type SearchRow = readonly [SearchPage, string, I18nKey, string, I18nKey?];
const toItems = (rows: readonly SearchRow[]): SettingsSearchItem[] =>
  rows.map(([page, id, title, keywords, description]) => ({
    page,
    id,
    title,
    keywords,
    ...(description ? { description } : {}),
  }));

const collectionSearchItems: readonly SettingsSearchItem[] = toItems([
  ['agents', 'agents.name', 'settings.agents.page.field.agentName', 'agent name 智能体 名称'],
  ['agents', 'agents.mode', 'settings.agents.page.field.mode', 'primary subagent visibility 模式', 'settings.agents.page.field.modeTooltip'],
  ['agents', 'agents.scope', 'settings.agents.page.field.scope', 'scope project user global 范围 项目'],
  ['agents', 'agents.model', 'settings.agents.page.field.overrideModel', 'model provider variant 模型 思考'],
  ['agents', 'agents.system-prompt', 'settings.agents.page.section.systemPrompt', 'prompt instructions 系统 提示词'],
  ['mcp', 'mcp.server', 'settings.mcp.page.server.title', 'server name transport 服务器'],
  ['mcp', 'mcp.command', 'settings.mcp.page.connection.command', 'stdio local command 本地 命令'],
  ['mcp', 'mcp.environment', 'settings.mcp.page.env.title', 'env variables api key 环境变量'],
  ['mcp', 'mcp.advanced', 'settings.mcp.page.advanced.title', 'oauth headers timeout 认证 请求头 超时'],
]);

const skillEditorTargets = new Set(['skills.basic-information', 'skills.description', 'skills.instructions', 'skills.supporting-files']);

/** Stable field search opens a local draft before reveal; no entity or project is guessed. */
export function prepareCollectionSearchTarget(page: string, target?: string): { create: true; draft: Record<string, unknown> } | null {
  if (page === 'skills.installed' && target && skillEditorTargets.has(target)) return { create: true, draft: {} };
  if (!target || !collectionSearchItems.some(item => item.page === page && item.id === target)) return null;
  return { create: true, draft: target === 'mcp.advanced' ? { type: 'remote' } : target === 'mcp.command' ? { type: 'local' } : {} };
}

export const settingsSearchItems: readonly SettingsSearchItem[] = [
  ...collectionSearchItems,
  ...systemCommands.map(({ name, title }): SettingsSearchItem => ({
    page: 'commands', id: '/' + name, title, keywords: `/${name} system command 系统命令 提示词`,
  })),
  ...magicCommands.map(({ name, label }): SettingsSearchItem => ({
    page: 'commands', id: '/' + name, title: `settings.magicPrompts.sidebar.item.${label}`, keywords: `/${name} slash command 内置命令 指令`,
  })),
  ...toItems([
    // General (Appearance + Typography & Layout + Chat core)
    ['general', 'appearance.theme-mode', 'settings.gcode.visual.section.colorMode', 'theme dark light system 主题 深色 浅色 外观'],
    ['general', 'appearance.light-theme', 'settings.gcode.visual.field.lightTheme', 'light theme color palette 浅色 主题 配色'],
    ['general', 'appearance.dark-theme', 'settings.gcode.visual.field.darkTheme', 'dark theme color palette 深色 主题 配色'],
    ['general', 'appearance.language', 'settings.appearance.language.label', 'locale language 语言 語言', 'settings.appearance.language.description'],
    ['general', 'appearance.terminal-placement', 'settings.terminal.placement', 'terminal sidebar bottom 终端 侧边栏 底部'],
    ['general', 'appearance.code-font', 'settings.gcode.visual.field.codeFont', 'mono code font family 代码 字体'],
    ['general', 'appearance.font-size', 'settings.gcode.visual.field.interfaceFontSize', 'font size scale 界面 字号 字体 大小'],
    ['general', 'appearance.code-font-size', 'settings.gcode.visual.field.codeFontSize', 'code font size 代码 字号 字体'],
    ['general', 'appearance.editor-font-size', 'settings.gcode.visual.field.editorFontSize', 'editor font size 编辑器 字号 字体'],
    ['general', 'appearance.spacing-density', 'settings.gcode.visual.field.spacingDensity', 'spacing density padding 间距 密度'],
    ['general', 'chat.follow-up-behavior', 'settings.gcode.visual.field.followUpBehavior', 'follow up queue steer chat 追问 排队 引导 发送', 'settings.gcode.visual.field.followUpBehaviorDescription'],
    ['general', 'chat.reasoning-traces', 'settings.gcode.visual.field.showReasoningTraces', 'thinking reasoning traces 思考 推理', 'settings.gcode.visual.field.showReasoningTracesHint'],
    ['general', 'chat.subagent-read-only-banner', 'settings.gcode.visual.field.allowPromptingSubagentSessions', 'subagent child session read only prompt 子智能体 会话 发消息'],
    ['general', 'chat.question-auto-delegate', 'settings.chat.questionDelegate.label', 'question auto delegate 问题 自动 委派', 'settings.chat.questionDelegate.description'],
    ['notifications', 'notifications.nativeNotificationsEnabled', 'settings.page.notifications.title', 'notifications alerts push 通知 提醒 推送'],
    ['notifications', 'notifications.notifyOnCompletion', 'settings.notifications.page.events.completionLabel', 'notifications completion done 完成 通知'],
    ['notifications', 'notifications.notifyOnError', 'settings.notifications.page.events.errorLabel', 'notifications error failure 报错 异常 通知'],
    ['notifications', 'notifications.notifyOnQuestion', 'settings.notifications.page.events.questionLabel', 'notifications question prompt 提问 确认 通知'],
    ['notifications', 'notifications.notifyOnScheduledTasks', 'settings.notifications.page.events.scheduledTasksLabel', 'notifications scheduled tasks 定时任务 通知'],
    ['notifications', 'notifications.notifyOnAssistants', 'settings.notifications.page.events.assistantsLabel', 'notifications assistants bot 助理 通知'],
    ['notifications', 'notifications.notifyOnGoals', 'settings.notifications.page.events.goalsLabel', 'notifications goals 目标 通知'],
    ['voice', 'voice.sttProvider', 'settings.voice.page.field.enableVoiceInput', 'voice input dictation mic stt volcengine 语音 输入 麦克风 火山引擎'],

    // Connections & Usage
    ['instances', 'instances.manage', 'mobile.connect.saved.title', 'instance server connection switch 实例 服务器 切换 连接'],
    ['instances', 'instances.add', 'mobile.instances.addTitle', 'add pairing QR link 配对 扫码 链接'],

    // AI & Models
    ['summary-ai', 'sessions.default-agent', 'settings.gcode.defaults.field.defaultAgent', 'default agent 默认 智能体'],
    ['summary-ai', 'summary-ai.configuration', 'settings.gcode.defaults.summary.providerModel', 'summary model provider 摘要 模型', 'settings.gcode.defaults.summary.description'],
    ['summary-ai', 'summary-ai.test-connection', 'settings.gcode.defaults.summary.testConnection', 'test connection 连接 测试'],
    ['summary-ai', 'summary-ai.commit-prompt', 'settings.gcode.defaults.summary.commitPrompt', 'git commit prompt 提交 提示词'],
    ['summary-ai', 'summary-ai.title-prompt', 'settings.gcode.defaults.summary.sessionTitlePrompt', 'session title prompt 标题 提示词'],
    ['behavior', 'behavior.builtin-prompts', 'settings.page.magicPrompts.title', 'built-in prompts GitHub fusion 内置提示词 融合'],
    ['behavior', 'behavior.system-prompt', 'settings.behavior.page.section.systemPrompt', 'AGENTS.md global instructions system prompt 全局 提示词 行为'],
    ['behavior', 'behavior.responseStylePreset', 'settings.behavior.page.section.responseStyle', 'response style tone concise 回复 风格 行为'],

    ['mcp-servers', 'mcp-servers.mcp', 'settings.page.mcp.title', 'mcp servers tools status 服务 工具 状态'],

    // About
    ['about', 'about.check-updates', 'settings.gcode.about.actions.checkForUpdates', 'client update 客户端 更新'],
    ['about', 'about.beta-updates', 'settings.gcode.about.betaUpdates.label', 'client beta update 测试版 更新', 'settings.gcode.about.betaUpdates.description'],
    ['about', 'about.diagnostics', 'settings.gcode.about.diagnostics.label', 'diagnostics snapshot 诊断 快照'],
    ['about', 'about.export-diagnostics', 'settings.gcode.about.diagnostics.export', 'export share diagnostics snapshot 导出 分享 诊断'],
    ['about', 'about.clear-cache', 'settings.gcode.visual.transcriptCache.label', 'clear cache local transcript 清除 缓存', 'settings.gcode.visual.transcriptCache.description'],
  ]),
];

export function searchSettingsFields(
  query: string,
  translate: (key: I18nKey) => string,
  pageTitle?: (page: SearchPage) => string,
): SettingsSearchItem[] {
  const terms = query.trim().toLocaleLowerCase().split(/\s+/).filter(Boolean);
  if (!terms.length) return [];
  return settingsSearchItems.filter(item => {
    const searchable = `${translate(item.title)} ${item.description ? translate(item.description) : ''} ${pageTitle?.(item.page) ?? ''} ${item.keywords}`.toLocaleLowerCase();
    return terms.every(term => searchable.includes(term));
  });
}

/** Keep first match order across pages and registry order within each page. */
export function groupSettingsSearchResults(matches: readonly SettingsSearchItem[]) {
  const groups = new Map<SearchPage, SettingsSearchItem[]>();
  for (const item of matches) { const rows = groups.get(item.page); if (rows) rows.push(item); else groups.set(item.page, [item]); }
  return [...groups].map(([page, rows]) => ({ page, rows }));
}

type Measurable = { measure: () => Promise<{ pagePosition: { y: number } } | null> };
type SettingsScroll = Measurable & { scrollTo: (options: { y: number; animated: boolean }) => void };
/** Layout owns the actual field offset. Never reorder controls or estimate heights for search. */
export function createSettingsTargetNavigation(scroll: () => SettingsScroll | undefined, current: () => boolean, capture?: () => () => boolean, topInset?: () => number) {
  let offset = 0, completed = false, pending = false;
  return {
    onScroll: (event: { offset: { y: number } }) => { offset = event.offset.y; },
    async reveal(target: Measurable) {
      const isCurrent = capture?.() ?? current, container = scroll();
      if (!container || completed || pending || !isCurrent()) return;
      pending = true;
      try {
        const [field, viewport] = await Promise.all([target.measure(), container.measure()]);
        if (!field || !viewport || !isCurrent()) return;
        const y = Math.max(0, offset + field.pagePosition.y - viewport.pagePosition.y - (topInset?.() ?? 0));
        if (Number.isFinite(y)) { container.scrollTo({ y, animated: false }); completed = true; }
      } finally { pending = false; }
    },
  };
}
