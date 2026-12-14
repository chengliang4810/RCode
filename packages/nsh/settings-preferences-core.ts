import type { I18nKey } from './shared/lib/i18n/messages/en';
import type { Row } from './model';
import { CODE_FONT_OPTIONS } from './shared/lib/fontOptions';

type Option = { value: string; title: I18nKey };
type SettingsPreferenceField = {
  key: string; id: string; page: 'appearance' | 'chat'; title: I18nKey; description?: I18nKey;
  kind: 'boolean' | 'number' | 'text'; options?: readonly Option[];
  min?: number; max?: number; initial?: unknown; consumer: 'appearance' | 'skills-editor' | 'device-preference' | 'device-chat' | 'host-runtime' | 'host-only' | 'device-cache' | 'unconnected';
  /** Device/browser-local fields have no Host write contract. */
  local?: boolean;
};
const visual = 'settings.gcode.visual.';
const field = (page: SettingsPreferenceField['page'], key: string, id: string, title: I18nKey, kind: SettingsPreferenceField['kind'], consumer: SettingsPreferenceField['consumer'], extra: Partial<SettingsPreferenceField> = {}): SettingsPreferenceField => ({ page, key, id: `${page}.${id}`, title, kind, consumer, ...extra });
const choices = (namespace: string, values: string[]): Option[] => values.map(value => ({ value, title: `${visual}option.${namespace}.${value}.label` as I18nKey }));
export const settingsPreferenceFields: readonly SettingsPreferenceField[] = [
  field('appearance', 'fontSize', 'font-size', 'settings.gcode.visual.field.interfaceFontSize', 'number', 'appearance', { min: 50, max: 200, initial: 100 }),
  field('appearance', 'monoFont', 'code-font', 'settings.gcode.visual.field.codeFont', 'text', 'appearance'),
  field('appearance', 'codeFontSize', 'code-font-size', 'settings.gcode.visual.field.codeFontSize', 'number', 'appearance', { min: 50, max: 200, initial: 100, local: true }),
  field('appearance', 'terminalFontSize', 'terminal-font-size', 'settings.gcode.visual.field.terminalFontSize', 'number', 'host-only', { min: 9, max: 52, initial: 13, description: 'settings.preferences.native.terminalDescription' }),
  field('appearance', 'editorFontSize', 'editor-font-size', 'settings.gcode.visual.field.editorFontSize', 'number', 'skills-editor', { min: 9, max: 32, initial: 13, local: true }),
  field('appearance', 'padding', 'spacing-density', 'settings.gcode.visual.field.spacingDensity', 'number', 'appearance', { min: 50, max: 200, initial: 100 }),
  field('appearance', 'inputBarOffset', 'input-bar-offset', 'settings.gcode.visual.field.inputBarOffset', 'number', 'host-only', { min: 0, max: 100, initial: 0, description: 'settings.preferences.native.inputOffsetDescription' }),
  field('appearance', 'fileEditorKeymap', 'file-editor-keymap', 'settings.gcode.visual.field.fileEditorKeymap', 'text', 'device-preference', { local: true, initial: 'default', options: [{ value: 'default', title: 'settings.gcode.visual.option.fileEditorKeymap.default' }, { value: 'vim', title: 'settings.gcode.visual.option.fileEditorKeymap.vim' }] }),
  field('appearance', 'timeFormatPreference', 'time-format', 'settings.gcode.visual.field.timeFormat', 'text', 'appearance', { options: choices('timeFormat', ['auto', '12h', '24h']), initial: 'auto' }),
  field('appearance', 'weekStartPreference', 'week-start', 'settings.gcode.visual.field.weekStartsOn', 'text', 'appearance', { options: choices('weekStart', ['auto', 'sunday', 'monday']), initial: 'auto' }),
  field('appearance', 'mobileKeyboardMode', 'mobile-keyboard-mode', 'settings.gcode.visual.field.mobileKeyboardMode', 'text', 'host-only', { initial: 'native', description: 'settings.gcode.visual.field.mobileKeyboardModeHint', options: [{ value: 'native', title: 'settings.gcode.visual.option.mobileKeyboardMode.native.label' }, { value: 'resize-content', title: 'settings.gcode.visual.option.mobileKeyboardMode.resizeContent.label' }] }),
  field('appearance', 'iosNativeUiEnabled', 'ios-native-ui', 'settings.gcode.visual.field.iosNativeUi', 'boolean', 'device-preference', { local: true, initial: false, description: 'settings.preferences.native.iosCompatibilityDescription' }),
  field('appearance', 'reportUsage', 'usage-reports', 'settings.gcode.visual.field.sendAnonymousUsageReports', 'boolean', 'unconnected', { initial: false, description: 'settings.preferences.native.usageDescription' }),
  field('appearance', 'transcriptCache', 'transcript-cache', 'settings.gcode.visual.transcriptCache.label', 'text', 'device-cache', { local: true }),
  field('chat', 'chatRenderMode', 'render-mode', 'settings.gcode.visual.section.chatRenderMode', 'text', 'appearance', { options: choices('chatRenderMode', ['sorted', 'live']), initial: 'sorted' }),
  field('chat', 'messageStreamTransport', 'message-transport', 'settings.gcode.visual.section.messageStreamTransport', 'text', 'appearance', { options: choices('messageTransport', ['auto', 'ws', 'sse']), initial: 'auto' }),
  field('chat', 'diffLayoutPreference', 'diff-layout', 'settings.gcode.visual.section.diffLayout', 'text', 'appearance', { initial: 'inline', options: [{ value: 'dynamic', title: 'settings.gcode.visual.option.diffLayout.auto.label' }, { value: 'inline', title: 'settings.gcode.visual.option.diffLayout.inline.label' }, { value: 'side-by-side', title: 'settings.gcode.visual.option.diffLayout.sideBySide.label' }] }),
  field('chat', 'sessionGoalEnabled', 'session-goal', 'settings.gcode.visual.field.sessionGoal', 'boolean', 'appearance', { initial: true }),
  field('chat', 'sessionTitleRefreshEnabled', 'session-title-refresh', 'settings.gcode.visual.field.sessionTitleRefresh', 'boolean', 'host-runtime', { initial: true }),
   field('chat', 'allowPromptingSubagentSessions', 'subagent-read-only-banner', 'settings.gcode.visual.field.allowPromptingSubagentSessions', 'boolean', 'device-chat', { local: true, initial: false }),
  field('chat', 'questionAutoDelegateEnabled', 'question-auto-delegate', 'settings.chat.questionDelegate.label', 'boolean', 'host-runtime', { initial: true, description: 'settings.chat.questionDelegate.description' }),
  field('chat', 'showReasoningTraces', 'reasoning-traces', 'settings.gcode.visual.field.showReasoningTraces', 'boolean', 'appearance', { initial: false, description: 'settings.gcode.visual.field.showReasoningTracesHint' }),
  field('chat', 'collapsibleThinkingBlocks', 'collapsible-thinking', 'settings.gcode.visual.field.collapsibleThinkingBlocks', 'boolean', 'appearance', { initial: true }),
  field('chat', 'collapsibleUserMessages', 'collapsible-user-messages', 'settings.gcode.visual.field.collapsibleUserMessages', 'boolean', 'device-chat', { initial: true, local: true }),
  field('chat', 'showAssistantTps', 'assistant-tps', 'settings.gcode.visual.field.showAssistantTps', 'boolean', 'appearance', { initial: true }),
  field('chat', 'followUpBehavior', 'follow-up-behavior', 'settings.gcode.visual.field.followUpBehavior', 'text', 'appearance', { options: choices('followUpBehavior', ['steer', 'queue']), initial: 'steer', description: 'settings.gcode.visual.field.followUpBehaviorDescription' }),
   field('chat', 'persistChatDraft', 'persist-drafts', 'settings.gcode.visual.field.persistDraftMessages', 'boolean', 'device-chat', { local: true, initial: true }),
];
export function settingsPreferencePatch(changes: Row): Row {
  const patch: Row = {};
  for (const [key, value] of Object.entries(changes)) {
    const spec = settingsPreferenceFields.find(item => item.key === key);
    if (!spec || spec.local) throw new Error(`No Host preference contract: ${key}`);
    if (spec.kind === 'number') {
      if (value === '' || typeof value === 'boolean' || value === null) throw new Error(key);
      const number = Number(value);
      if (!Number.isFinite(number) || number < spec.min! || number > spec.max!) throw new Error(key);
      patch[key] = Math.round(number);
    } else {
      if (typeof value !== (spec.kind === 'boolean' ? 'boolean' : 'string')) throw new Error(key);
      if (spec.options && !spec.options.some(option => option.value === value)) throw new Error(key);
      if (key === 'monoFont' && !CODE_FONT_OPTIONS.some(option => option.id === value)) throw new Error(key);
      patch[key] = value;
    }
  }
  return patch;
}

/** Compare an ACKed operation with GET, never use equality to manufacture an ACK. */
export function settingsPreferenceReadbackMatches(patch: Row, snapshot: Row): boolean {
  if (!Object.keys(patch).length) return false;
  for (const [key, value] of Object.entries(patch)) {
    let expected: unknown;
    if (['themeId', 'lightThemeId', 'darkThemeId'].includes(key)) {
      if (typeof value !== 'string' || !value.trim()) return false;
      expected = value;
    } else if (key === 'themeVariant') {
      if (value !== 'light' && value !== 'dark') return false;
      expected = value;
    } else if (key === 'useSystemTheme') {
      if (typeof value !== 'boolean') return false;
      expected = value;
    } else {
      try { expected = settingsPreferencePatch({ [key]: value })[key]; }
      catch { return false; }
    }
    if (snapshot[key] === undefined && (key === 'mobileKeyboardMode' && expected === 'native')) continue;
    if (snapshot[key] !== expected) return false;
  }
  if ('themeId' in patch && 'themeVariant' in patch) {
    const selected = patch.themeVariant === 'light' ? 'lightThemeId' : 'darkThemeId';
    if (selected in patch && patch.themeId !== patch[selected]) return false;
  }
  return true;
}
