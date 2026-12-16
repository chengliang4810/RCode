import { cleanup, computed, effect, keymap, platform, signal, untracked, type InputRef, type ViewStyle } from 'nsh';
import type { IconName } from './shared/components/icon/icons';
import { shouldSubmitCommandOnSelection as shouldSubmitWebCommandOnSelection } from './shared/components/chat/commandSelection';
import {
  resolveFileMentionIconName,
  resolveSessionMentionIconName,
  resolveSkillIconName,
  resolveSlashCommandIconColor,
  resolveSlashCommandIconName,
} from './shared/lib/composer-autocomplete/icons';
import { resolveComposerAutocompleteTrigger } from './shared/lib/composer-autocomplete/trigger';
import type { ComposerAutocompleteListRow } from './shared/lib/composer-autocomplete/types';
import type { I18nKey } from './shared/lib/i18n/messages/en';
import { nativeAgentPaletteTokens, nativeAppearance } from './appearance';
import { nativeWebThemeForVariant } from './appearance-core';
import { nativeAgentPalette } from './chat-identity-core';
import { compileNativePrompt, magicCommand } from './composer';
import {
  desktopGlassPopoverStyle,
} from './desktop-theme';
import {
  createNativeComposerCommandRouter,
  isNativeBtwCommand,
  type NativeCommandActions,
  type NativeCommandIntent,
  type NativeCommandNotice,
  type NativeCommandSnapshot,
} from './composer-command-router';
import {
  nativeCommandRows,
  nativeLocalAction,
  type NativeCommandContext,
  type NativeCommandRow,
  type NativeComposerAction,
  type NativeSlashCommand,
} from './composer-commands-model';
import { attachmentCitationRanges } from './composer-attachments';
import { composerSkillColor } from './composer-inline-chips';
import {
  createMixedReferenceSearch,
  editNativeReferences,
  normalizeNativeReferenceDeletion,
  replaceNativeReferenceText,
  sameReferenceScope,
  snapSelectionToChips,
  type MixedReferenceRow,
  type MixedReferenceSearchState,
  type NativeReference,
  type ReferenceCandidate,
  type ReferenceKind,
  type ReferenceScope,
  type ScopedReferenceDocument,
} from './composer-references';
import type { ReferenceKeyboardContext } from './composer-reference-keyboard';
import { t as defaultTranslate } from './i18n';
import type { Attachment, Row } from './model';
import type { SendOptions } from './state';

export type DesktopComposerInputMode = 'normal';
export type DesktopComposerPopupKind = 'slash' | 'mention' | null;

export type DesktopComposerKeyEvent = {
  key: string;
  modifiers?: {
    shift?: boolean;
    control?: boolean;
    alt?: boolean;
    platform?: boolean;
  };
};

export type DesktopComposerCommandActions = {
  new?: () => void | Promise<unknown>;
  undo?: () => void | Promise<unknown>;
  redo?: () => void | Promise<unknown>;
  fork?: () => void | Promise<unknown>;
  compact?: () => void | Promise<unknown>;
  model?: () => void | Promise<unknown>;
  timeline?: () => void | Promise<unknown>;
  btw?: (intent: NativeCommandIntent) => boolean | void;
};

export type DesktopComposerControllerOptions = {
  /** False on assistant surfaces or read-only sessions; disables popups. */
  enabled?: () => boolean;
  /** True while this chat surface is active and not covered by a modal/picker/dictation overlay. */
  keyboardActive?: () => boolean;
  /** Optional NSH keymap scope (`'window'` in secondary/mini-chat windows so shortcuts stay local to that window). */
  keymapScope?: 'window' | 'app';
  /** When true, autocomplete popups and keymap bindings require `<Input>` focus (`handleFocus`/`handleBlur`). */
  trackFocus?: boolean;
  focusedComposerHasSelection?: import('nsh').Signal<(() => boolean) | undefined>;
  /** Current session ID, excluded from `@` session mention results. */
  sessionID?: () => string | undefined;
  /** Authoritative ReferenceScope for the active draft (`chat.referenceScope`). */
  scope: () => ReferenceScope;
  /** Optional page-operation identity token (`lane.lane()`) for command router CAS. */
  owner?: () => object | null;
  /** Reactive draft getters from `chat`. */
  draft: () => string;
  draftRevision: () => number;
  references: () => readonly NativeReference[];
  referenceDocument: () => ScopedReferenceDocument;
  attachments?: () => readonly Attachment[];
  commands: () => readonly Row[];
  commandContext: () => NativeCommandContext;
  /** Load server/runtime commands (`chat.loadCommands`). */
  loadCommands: () => Promise<void>;
  /** Scoped HTTP GET helper for mixed `@` reference search & magic prompt overrides (`lane.request`). */
  request: (path: string) => Promise<unknown>;
  /** Draft mutation callbacks from `chat`. */
  setDraftText: (text: string) => void;
  nextPrompt?: { text: () => string };
  setReferenceDocument: (next: ScopedReferenceDocument, expected?: ScopedReferenceDocument) => boolean;
  insertReference: (candidate: ReferenceCandidate, start?: number, end?: number) => boolean;
  /** Atomic inline attachment citation reconciliation (matches mobile `createNativeReferenceKeyboard`). */
  editAttachmentCitations?: (next: string) => { text: string; caret: number } | null;
  /** Primary send callback (`options => chat.send(options)`). */
  send: (options?: SendOptions) => Promise<boolean>;
  /** Optional handler invoked on `mod+enter` (defaults to `submit()`). */
  onModEnter?: () => void | Promise<unknown>;
  canQueueShortcut?: () => boolean;
  onQueueShortcut?: () => void;
  /** Optional InputRef getter for focus & caret restoration after insertion. */
  inputRef?: () => InputRef | null | undefined;
  /** Called right before dispatching a prompt send (e.g., pin scroll immediately). */
  onBeforeSend?: () => void;
  /** Called on Cmd+T / Ctrl+T (or custom thinking shortcut) while the composer input owns focus. */
  onCycleThinkingVariant?: () => void | Promise<void>;
  /** Effective NSH keystrokes for `cycle_thinking_variant` (defaults to `['mod+t']`). */
  thinkingVariantCombos?: () => readonly string[];
  /** Local slash command handlers (`/new`, `/clear`, `/undo`, `/redo`, `/fork`, `/compact`, `/model`, `/timeline`, `/btw`). */
  actions?: DesktopComposerCommandActions;
  /** Toast notification callback for user feedback (errors, unavailable commands). */
  onToast?: (message: string, kind?: 'info' | 'success' | 'error') => void;
  /** Custom debounce delay for `@` mixed search (defaults to 180ms; tests may set 0). */
  searchDelayMs?: number;
  /** Optional open/recent file candidates for `@` mention ranking (aligned with Web recentFiles). */
  recentFiles?: (scope: ReferenceScope) => readonly ReferenceCandidate[];
  /** Optional local session candidates merged for fuzzy `@` session mention recall. */
  localSessions?: (scope: ReferenceScope, currentSessionID?: string) => readonly ReferenceCandidate[];
  /** Optional translator override (defaults to `t` from `./i18n`). */
  translate?: (key: I18nKey) => string;
};

export type DesktopSlashBadgeTone = 'gcode' | 'system' | 'project' | 'user' | 'skill' | 'command';

export type DesktopSlashVisual = Readonly<{
  iconName: IconName;
  iconColor: string;
  badgeTone: DesktopSlashBadgeTone;
  typeBadge: string;
  originBadge?: string;
}>;

export type DesktopMentionVisual = Readonly<{
  iconName: IconName;
  iconColor: string;
  agentName?: string;
  kindBadge?: string;
}>;

export const DESKTOP_AUTOCOMPLETE_CAPTURE_KEYS = ['up', 'down', 'enter', 'tab', 'escape', 'mod+enter'] as const;
export const DESKTOP_POPUP_DISMISS_CAPTURE_KEYS = ['escape', 'mod+enter'] as const;
export const DESKTOP_SESSION_CAPTURE_KEYS = ['tab', 'mod+enter'] as const;
export const DESKTOP_BASE_CAPTURE_KEYS = ['mod+enter'] as const;

/** Shared Liquid Glass popover surface style for `/` slash and `@` mention popups. */
export function desktopComposerPopupSurfaceStyle(): ViewStyle {
  return {
    ...desktopGlassPopoverStyle(14),
    padding: 6,
    overflow: 'hidden',
  };
}

/** Map WebView `oklch(...)` accents from `resolveSlashCommandIconColor` to exact sRGB hex for native SVG/alpha compositing. */
const OKLCH_TO_SRGB: Readonly<Record<string, { dark: string; light: string }>> = {
  'oklch(72.3% 0.219 149.579)': { dark: '#4ADE80', light: '#16A34A' }, // green (init)
  'oklch(70.5% 0.213 47.604)': { dark: '#FB923C', light: '#EA580C' }, // orange (undo/redo)
  'oklch(62.7% 0.265 303.9)': { dark: '#C084FC', light: '#9333EA' }, // purple (compact)
  'oklch(62.3% 0.214 259.815)': { dark: '#60A5FA', light: '#2563EB' }, // blue (review)
  'oklch(71.5% 0.143 215.221)': { dark: '#22D3EE', light: '#0891B2' }, // cyan (test/build/run)
  'oklch(79.5% 0.184 86.047)': { dark: '#FACC15', light: '#CA8A04' }, // amber (built-in)
};

/** Desktop-rich icon overrides for commands whose base Web resolver falls through to generic flashlight/command. */
const DESKTOP_SLASH_ICON_OVERRIDES: Readonly<Record<string, { icon?: IconName; dark: string; light: string }>> = {
  new: { icon: 'add', dark: '#34D399', light: '#059669' },
  clear: { icon: 'add', dark: '#34D399', light: '#059669' },
  fork: { icon: 'git-branch', dark: '#F472B6', light: '#DB2777' },
  timeline: { icon: 'time', dark: '#60A5FA', light: '#2563EB' },
  model: { icon: 'brain-ai-3', dark: '#22D3EE', light: '#0891B2' },
  btw: { icon: 'chat-thread', dark: '#818CF8', light: '#4F46E5' },
  goal: { icon: 'target', dark: '#FBBF24', light: '#D97706' },
  'craft-goal': { icon: 'target', dark: '#FBBF24', light: '#D97706' },
  summary: { icon: 'file', dark: '#C084FC', light: '#9333EA' },
  'workspace-review': { icon: 'search-eye', dark: '#60A5FA', light: '#2563EB' },
  'catch-up': { icon: 'time', dark: '#38BDF8', light: '#0284C7' },
  debug: { icon: 'terminal-box', dark: '#F87171', light: '#DC2626' },
  weigh: { icon: 'flashlight', dark: '#2DD4BF', light: '#0D9488' },
  explore: { icon: 'search-eye', dark: '#A78BFA', light: '#7C3AED' },
};

/** Resolve colorful icon name, sRGB accent color, and WebView-aligned badge metadata for a slash command row. */
export function resolveDesktopSlashCommandVisual(
  command: NativeSlashCommand,
  dark: boolean,
  translate: (key: I18nKey) => string = defaultTranslate,
): DesktopSlashVisual {
  const lower = command.name.toLowerCase();
  const baseIcon = resolveSlashCommandIconName(command);
  const baseColor = resolveSlashCommandIconColor(command);
  const override = DESKTOP_SLASH_ICON_OVERRIDES[lower];

  let iconName: IconName = override?.icon ?? baseIcon;
  if (lower === 'init' || lower === 'undo' || lower === 'redo' || lower === 'compact' || lower === 'reload' || lower === 'review') {
    iconName = baseIcon;
  }

  let iconColor: string;
  if (baseColor && OKLCH_TO_SRGB[baseColor]) {
    iconColor = dark ? OKLCH_TO_SRGB[baseColor].dark : OKLCH_TO_SRGB[baseColor].light;
  } else if (override) {
    iconColor = dark ? override.dark : override.light;
  } else if (command.isGCode) {
    iconColor = dark ? '#A78BFA' : '#7C3AED';
  } else if (command.isBuiltIn) {
    iconColor = dark ? '#FACC15' : '#CA8A04';
  } else {
    iconColor = dark ? '#818CF8' : '#4F46E5';
  }

  const typeBadge = translate('chat.commandAutocomplete.badge.command');
  let badgeTone: DesktopSlashBadgeTone = 'command';
  let originBadge: string | undefined;

  if (command.isGCode) {
    badgeTone = 'gcode';
    originBadge = 'GCode';
  } else if (command.isBuiltIn) {
    badgeTone = 'system';
    originBadge = translate('chat.commandAutocomplete.badge.system');
  } else if (command.scope) {
    const scopeLower = command.scope.toLowerCase();
    badgeTone = scopeLower === 'project' ? 'project' : scopeLower === 'user' ? 'user' : 'command';
    originBadge = command.scope;
  }

  return { iconName, iconColor, badgeTone, typeBadge, originBadge };
}

/** Resolve colorful icon color for file paths by extension, matching modern editor palettes. */
export function resolveDesktopFileAccentColor(pathValue: string, isDirectory: boolean, dark: boolean): string {
  if (isDirectory) return dark ? '#FBBF24' : '#D97706';
  const name = pathValue.replace(/\\/g, '/').replace(/\/$/, '').split('/').pop() ?? '';
  const ext = name.includes('.') ? name.split('.').pop()?.toLowerCase() : undefined;
  switch (ext) {
    case 'ts':
    case 'tsx':
      return dark ? '#60A5FA' : '#2563EB';
    case 'js':
    case 'jsx':
    case 'mjs':
    case 'cjs':
      return dark ? '#FACC15' : '#CA8A04';
    case 'json':
    case 'yaml':
    case 'yml':
    case 'toml':
      return dark ? '#FB923C' : '#EA580C';
    case 'md':
    case 'mdx':
      return dark ? '#38BDF8' : '#0284C7';
    case 'css':
    case 'scss':
    case 'less':
      return dark ? '#C084FC' : '#9333EA';
    case 'rs':
      return dark ? '#FB923C' : '#C2410C';
    case 'py':
      return dark ? '#34D399' : '#059669';
    case 'go':
      return dark ? '#22D3EE' : '#0891B2';
    case 'swift':
      return dark ? '#F97316' : '#EA580C';
    case 'png':
    case 'jpg':
    case 'jpeg':
    case 'gif':
    case 'svg':
    case 'webp':
      return dark ? '#F472B6' : '#DB2777';
    default:
      return dark ? '#93C5FD' : '#3B82F6';
  }
}

/** Resolve colorful icon name, sRGB color, and kind metadata for `@` mention rows and active reference chips. */
export function resolveDesktopMentionVisual(
  candidate: Pick<ReferenceCandidate, 'kind' | 'value' | 'label'>,
  dark: boolean,
  presentation?: Pick<ComposerAutocompleteListRow, 'iconName' | 'agentName'>,
  translate: (key: I18nKey) => string = defaultTranslate,
): DesktopMentionVisual {
  if (candidate.kind === 'agent') {
    const agentName = presentation?.agentName ?? candidate.value;
    const accent = nativeAgentPalette(agentName, nativeAgentPaletteTokens()).background || (dark ? '#818CF8' : '#4F46E5');
    return {
      iconName: presentation?.iconName ?? 'ai-agent',
      iconColor: accent,
      agentName,
      kindBadge: translate('chat.autocomplete.tabs.agents'),
    };
  }
  if (candidate.kind === 'skill') {
    const webTheme = nativeWebThemeForVariant(nativeAppearance.current(), dark ? 'dark' : 'light');
    const fallback = dark ? '#FBBF24' : '#D97706';
    return {
      iconName: presentation?.iconName ?? resolveSkillIconName(),
      iconColor: composerSkillColor(webTheme, dark, fallback),
      kindBadge: translate('chat.commandAutocomplete.badge.skill'),
    };
  }
  if (candidate.kind === 'session') {
    return {
      iconName: presentation?.iconName ?? resolveSessionMentionIconName(),
      iconColor: dark ? '#A78BFA' : '#7C3AED',
      kindBadge: translate('chat.fileMentionAutocomplete.sessionType'),
    };
  }
  const isDirectory = candidate.kind === 'directory';
  const name = candidate.value.replace(/\\/g, '/').replace(/\/$/, '').split('/').pop() ?? '';
  const extension = !isDirectory && name.includes('.') ? name.split('.').pop()?.toLowerCase() : undefined;
  return {
    iconName: presentation?.iconName ?? resolveFileMentionIconName({ isDirectory, extension }),
    iconColor: resolveDesktopFileAccentColor(candidate.value, isDirectory, dark),
    kindBadge: isDirectory ? translate('chat.fileMentionAutocomplete.groups.directories') : undefined,
  };
}

/** Remove an active reference chip cleanly from the draft document, collapsing any adjacent double space. */
export function removeDesktopReferenceFromDocument(
  doc: ScopedReferenceDocument,
  target: Pick<NativeReference, 'start' | 'end' | 'kind' | 'value'>,
): ScopedReferenceDocument {
  const match = doc.references.find(
    r => r.start === target.start && r.end === target.end && r.kind === target.kind && r.value === target.value,
  );
  if (!match) return doc;

  let start = match.start;
  let end = match.end;
  const beforeChar = start > 0 ? doc.text[start - 1] : '';
  const afterChar = end < doc.text.length ? doc.text[end] : '';

  if (afterChar === ' ') {
    end += 1;
  } else if (beforeChar === ' ') {
    start -= 1;
  }

  const next = replaceNativeReferenceText(doc, start, end, '');
  return { ...next, scope: { ...doc.scope } };
}

/** Strip desktop-unrendered leading reserved em-space (`/\u2003cmd` -> `/cmd`) while preserving reference offsets. */
function stripDesktopLeadingSlashSlot(doc: ScopedReferenceDocument): ScopedReferenceDocument {
  const match = /^(\s*)\/\u2003/.exec(doc.text);
  if (!match) return doc;
  const slotOffset = match[1].length + 1;
  const text = doc.text.slice(0, slotOffset) + doc.text.slice(slotOffset + 1);
  const references = doc.references.map(r =>
    r.start > slotOffset ? { ...r, start: r.start - 1, end: r.end - 1 } : r,
  );
  return { text, references, scope: { ...doc.scope } };
}

function buildClearAliasRow(scope: ReferenceScope, translate: (key: I18nKey) => string): NativeCommandRow {
  const command: NativeSlashCommand = {
    id: 'gcode:clear',
    name: 'clear',
    source: 'gcode',
    description: translate('chat.commandAutocomplete.command.newDescription'),
    isBuiltIn: true,
  };
  return {
    command,
    presentation: {
      id: command.id,
      title: '/clear',
      subtitle: command.description,
      badge: translate('chat.commandAutocomplete.badge.system'),
      iconName: resolveSlashCommandIconName({ name: 'new', isBuiltIn: true }),
      iconColor: resolveSlashCommandIconColor({ name: 'new', isBuiltIn: true }),
    },
    scope: { ...scope },
  };
}

/**
 * Self-contained desktop composer controller owning:
 * - `/` slash command popup, fuzzy ranking, keyboard nav, and local/magic/host routing (incl. `/fork`, `/clear`, `/new`, `/compact`, `/undo`, `/redo`, `/timeline`, `/model`, `/btw`, `/goal`)
 * - `@` mixed reference search (files, directories, agents, skills, sessions), keyboard nav, reference insertion/editing/removal, and `compileNativePrompt` submission prep
 */
export function createDesktopComposerController(options: DesktopComposerControllerOptions) {
  const translate = options.translate ?? defaultTranslate;
  const isEnabled = () => (options.enabled ? options.enabled() : true);
  const fallbackOwner = {};
  const currentOwner = () => (options.owner ? options.owner() : fallbackOwner);

  const inputMode = signal<DesktopComposerInputMode>('normal');
  const inputFocused = signal(options.trackFocus !== true);
  const caret = signal<{ start: number; end: number } | null>(null);
  const selectedRange = signal<{ start: number } | undefined>(undefined);
  const composing = signal(false);
  const dismissedText = signal<string | null>(null);
  const slashSelectedIndex = signal(0);
  const mentionSelectedIndex = signal(0);
  const commandsLoading = signal(false);
  const commandsFailed = signal(false);
  const commandsRetryTick = signal(0);
  const mentionRetryTick = signal(0);
  const mentionSearch = signal<MixedReferenceSearchState>({ rows: [], busy: false, failed: false });
  const isInputFocused = () => (options.trackFocus === true ? inputFocused() : inputFocused());

  let disposed = false;
  let commandsAttempted = false;
  let commandsInFlight = false;
  let previousScope: ReferenceScope | undefined;

  const mixedSearch = createMixedReferenceSearch(
    options.request,
    next => {
      if (!disposed) mentionSearch.set(next);
    },
    options.searchDelayMs ?? 180,
    options.recentFiles || options.localSessions
      ? {
          recentFiles: options.recentFiles,
          localSessions: options.localSessions,
        }
      : undefined,
  );

  cleanup(() => {
    disposed = true;
    mixedSearch.dispose();
  });

  // Reset transient popup state when switching sessions or disabling the surface.
  effect(() => {
    const enabled = isEnabled();
    const scope = options.scope();
    const scopeChanged = previousScope !== undefined && !sameReferenceScope(previousScope, scope);
    previousScope = { ...scope };
    if (!enabled || scopeChanged) {
      untracked(() => {
        if (!enabled && options.trackFocus === true) inputFocused.set(false);
        caret.set(null);
        selectedRange.set(undefined);
        composing.set(false);
        dismissedText.set(null);
        slashSelectedIndex.set(0);
        mentionSelectedIndex.set(0);
        commandsAttempted = false;
        commandsFailed.set(false);
        mixedSearch.close();
      });
    }
  });

  const activeTrigger = computed(() => {
    if (!isEnabled() || !isInputFocused() || composing()) return null;
    const textValue = options.draft();
    if (dismissedText() === textValue) return null;
    const range = caret();
    if (range && (range.start !== range.end || range.start < 0 || range.start > textValue.length)) return null;
    const cursor = range ? range.start : textValue.length;
    return resolveComposerAutocompleteTrigger({ text: textValue, cursor, inputMode: inputMode() });
  });

  const slashTrigger = computed(() => {
    const trigger = activeTrigger();
    return trigger?.kind === 'slash-command'
      ? { start: trigger.tokenStart, end: trigger.tokenEnd, query: trigger.query }
      : null;
  });

  const mentionTrigger = computed(() => {
    const trigger = activeTrigger();
    return trigger?.kind === 'mention'
      ? { start: trigger.tokenStart, end: trigger.tokenEnd, query: trigger.query }
      : null;
  });

  const slashOpen = computed(() => slashTrigger() !== null);
  const mentionOpen = computed(() => mentionTrigger() !== null);
  const activePopup = computed<DesktopComposerPopupKind>(() =>
    slashOpen() ? 'slash' : mentionOpen() ? 'mention' : null,
  );

  // Lazily load server commands when slash popup opens or retry is requested.
  effect(() => {
    commandsRetryTick();
    if (!slashOpen() || commandsAttempted || commandsInFlight) return;
    commandsAttempted = true;
    commandsInFlight = true;
    untracked(() => commandsLoading.set(true));
    void options
      .loadCommands()
      .then(
        () => {
          if (!disposed) commandsFailed.set(false);
        },
        () => {
          if (!disposed) commandsFailed.set(true);
        },
      )
      .finally(() => {
        commandsInFlight = false;
        if (!disposed) commandsLoading.set(false);
      });
  });

  // Drive debounced `@` mixed search (files, directories, agents, skills, sessions).
  effect(() => {
    mentionRetryTick();
    const open = mentionOpen();
    const trigger = mentionTrigger();
    const scope = options.scope();
    const sessionID = options.sessionID?.();
    mixedSearch.update(
      { host: scope.host, draft: scope.draft, directory: scope.directory },
      trigger?.query ?? '',
      open,
      sessionID,
    );
  });

  const slashRows = computed<readonly NativeCommandRow[]>(() => {
    const trigger = slashTrigger();
    if (!trigger) return [];
    const scope = options.scope();
    const rows = nativeCommandRows(options.commands(), trigger.query, scope, translate, options.commandContext());
    const q = trigger.query.trim().toLowerCase();
    if (
      q.length > 0 &&
      'clear'.startsWith(q) &&
      options.actions?.new &&
      !rows.some(row => row.command.name.toLowerCase() === 'clear')
    ) {
      return [buildClearAliasRow(scope, translate), ...rows];
    }
    return rows;
  });

  const mentionRows = computed<readonly MixedReferenceRow[]>(() => mentionSearch().rows);
  const mentionBusy = computed(() => mentionSearch().busy);
  const mentionFailed = computed(() => mentionSearch().failed);

  // Clamp/reset highlight index whenever the active query or result count changes.
  let prevSlashQuery = '';
  effect(() => {
    const query = slashTrigger()?.query ?? '';
    const count = slashRows().length;
    untracked(() => {
      if (query !== prevSlashQuery) {
        prevSlashQuery = query;
        slashSelectedIndex.set(0);
      } else if (count === 0 || slashSelectedIndex() >= count) {
        slashSelectedIndex.set(0);
      }
    });
  });

  let prevMentionQuery = '';
  effect(() => {
    const query = mentionTrigger()?.query ?? '';
    const count = mentionRows().length;
    untracked(() => {
      if (query !== prevMentionQuery) {
        prevMentionQuery = query;
        mentionSelectedIndex.set(0);
      } else if (count === 0 || mentionSelectedIndex() >= count) {
        mentionSelectedIndex.set(0);
      }
    });
  });

  function restoreFocusAndCaret(position = options.draft().length) {
    const clamped = Math.max(0, Math.min(position, options.draft().length));
    inputFocused.set(true);
    caret.set({ start: clamped, end: clamped });
    selectedRange.set({ start: clamped });
    const input = options.inputRef?.();
    input?.focus();
    input?.setSelection(clamped);
  }

  function runActionSafely(work: () => void | Promise<unknown>, fallbackErrorKey: I18nKey) {
    try {
      const result = work();
      if (result && typeof (result as Promise<unknown>).then === 'function') {
        void (result as Promise<unknown>).then(
          ok => {
            if (ok === false) options.onToast?.(translate(fallbackErrorKey), 'error');
          },
          cause => {
            const msg = cause instanceof Error && cause.message ? cause.message : translate(fallbackErrorKey);
            options.onToast?.(msg, 'error');
          },
        );
      }
    } catch (cause) {
      const msg = cause instanceof Error && cause.message ? cause.message : translate(fallbackErrorKey);
      options.onToast?.(msg, 'error');
    }
  }

  const notifyCommandNotice = (notice: NativeCommandNotice) => {
    const key: I18nKey =
      notice === 'plain-text-required'
        ? 'chat.btw.plainTextRequired'
        : notice === 'session-required'
          ? 'chat.btw.sessionRequired'
          : 'common.unavailable';
    options.onToast?.(translate(key), 'error');
  };

  const routerActions: NativeCommandActions = {};
  if (options.actions?.new) routerActions.new = () => runActionSafely(options.actions!.new!, 'common.unavailable');
  if (options.actions?.undo) routerActions.undo = () => runActionSafely(options.actions!.undo!, 'miniChat.actions.failed');
  if (options.actions?.redo) routerActions.redo = () => runActionSafely(options.actions!.redo!, 'miniChat.actions.failed');
  if (options.actions?.fork) routerActions.fork = () => runActionSafely(options.actions!.fork!, 'miniChat.actions.failed');
  if (options.actions?.compact) routerActions.compact = () => runActionSafely(options.actions!.compact!, 'chat.chatInput.toast.compactFailed');
  if (options.actions?.model) routerActions.model = () => runActionSafely(options.actions!.model!, 'common.unavailable');
  if (options.actions?.timeline) routerActions.timeline = () => runActionSafely(options.actions!.timeline!, 'common.unavailable');
  if (options.actions?.btw) routerActions.btw = intent => options.actions!.btw!(intent);

  const wiredActionNames = (): NativeComposerAction[] =>
    (Object.keys(routerActions) as NativeComposerAction[]).filter(k => Boolean(routerActions[k]));

  const commandRouter = createNativeComposerCommandRouter({
    read: (): NativeCommandSnapshot | null => {
      const owner = currentOwner();
      if (!isEnabled() || !owner) return null;
      return {
        owner,
        revision: options.draftRevision(),
        document: options.referenceDocument(),
        context: options.commandContext(),
        inputMode: inputMode(),
      };
    },
    write: (next, expected) => {
      const owner = currentOwner();
      if (!isEnabled() || owner !== expected.owner || options.draftRevision() !== expected.revision) return false;
      return options.setReferenceDocument(stripDesktopLeadingSlashSlot(next), expected.document);
    },
    actions: routerActions,
    notify: notifyCommandNotice,
    submitPass: () => {
      void dispatchSend();
    },
  });

  function dismissPopup() {
    dismissedText.set(options.draft());
  }

  function retryCommands() {
    if (commandsInFlight) return;
    commandsAttempted = false;
    commandsFailed.set(false);
    commandsRetryTick.set(commandsRetryTick() + 1);
  }

  function retryMentionSearch() {
    mentionRetryTick.set(mentionRetryTick() + 1);
  }

  function selectSlashCommand(row: NativeCommandRow, submit = true): boolean {
    const trigger = slashTrigger();
    if (!trigger) return false;
    const owner = currentOwner();
    if (!owner) return false;
    const doc = options.referenceDocument();

    // Desktop `/clear` alias maps directly to `/new` session action.
    if (row.command.id === 'gcode:clear') {
      if (submit && options.actions?.new) {
        if (!options.setReferenceDocument({ text: '', references: [], scope: { ...doc.scope } }, doc)) return false;
        dismissedText.set('');
        runActionSafely(options.actions.new, 'common.unavailable');
        return true;
      }
      const nextText = `/clear ${doc.text.slice(trigger.end)}`;
      const edited = editNativeReferences(doc, nextText);
      if (!options.setReferenceDocument({ ...edited, scope: { ...doc.scope } }, doc)) return false;
      dismissedText.set(nextText);
      restoreFocusAndCaret('/clear '.length);
      return true;
    }

    const localAction = nativeLocalAction(row.command);
    const context: ReferenceKeyboardContext = {
      owner,
      scope: { ...doc.scope },
      text: doc.text,
      start: trigger.start,
      end: trigger.end,
      query: trigger.query,
      editing: true,
    };

    // `/timeline` and `/model` execute immediately on desktop click/Enter when wired,
    // clearing a pure slash trigger token so the composer stays clean.
    if (submit && (localAction === 'timeline' || localAction === 'model') && routerActions[localAction]) {
      const rest = doc.text.slice(trigger.end).trim();
      const nextDoc: ScopedReferenceDocument = rest
        ? { ...editNativeReferences(doc, doc.text.slice(trigger.end).replace(/^\s+/, '')), scope: { ...doc.scope } }
        : { text: '', references: [], scope: { ...doc.scope } };
      if (!options.setReferenceDocument(nextDoc, doc)) return false;
      dismissedText.set(nextDoc.text);
      const snapshot: NativeCommandSnapshot = {
        owner,
        revision: options.draftRevision(),
        document: nextDoc,
        context: options.commandContext(),
        inputMode: inputMode(),
      };
      routerActions[localAction]!({
        action: localAction,
        argument: '',
        source: 'selection',
        snapshot,
        current: () => currentOwner() === owner && sameReferenceScope(options.scope(), doc.scope),
      });
      return true;
    }

    // Commands that take arguments (such as magic commands, host commands)
    // insert `/<name> ` and keep focus in the composer on selection.
    const wired = wiredActionNames();
    const shouldAutoSubmit =
      submit &&
      localAction !== undefined &&
      wired.includes(localAction) &&
      shouldSubmitWebCommandOnSelection(row.command, true);

    const beforeLength = doc.text.length;
    const handled = commandRouter.choose(row.command, shouldAutoSubmit, context);
    if (!handled) return false;

    const afterText = options.draft();
    dismissedText.set(afterText);
    if (!shouldAutoSubmit) {
      const nextCaret = Math.max(0, trigger.end + (afterText.length - beforeLength));
      restoreFocusAndCaret(nextCaret);
    }
    return true;
  }

  function insertDrop(candidate: ReferenceCandidate): boolean {
    if (disposed || composing() || options.enabled?.() === false) return false;
    const before = options.draft();
    const at = Math.min(caret()?.end ?? before.length, before.length);
    if (!options.insertReference(candidate, at, at)) return false;
    const after = options.draft();
    dismissedText.set(after);
    restoreFocusAndCaret(at + after.length - before.length);
    return true;
  }

  function selectMention(row: MixedReferenceRow): boolean {
    const trigger = mentionTrigger();
    if (!trigger) return false;
    const beforeText = options.draft();
    const inserted = options.insertReference(row.candidate, trigger.start, trigger.end);
    if (!inserted) return false;
    const afterText = options.draft();
    dismissedText.set(afterText);
    const nextCaret = Math.max(0, trigger.end + (afterText.length - beforeText.length));
    restoreFocusAndCaret(nextCaret);
    return true;
  }

  function removeReference(reference: NativeReference): boolean {
    const doc = options.referenceDocument();
    const next = removeDesktopReferenceFromDocument(doc, reference);
    if (next === doc) return false;
    const ok = options.setReferenceDocument(next, doc);
    if (ok) {
      dismissedText.set(null);
      const input = options.inputRef?.();
      input?.focus();
    }
    return ok;
  }

  function handleChange(nextValue: string) {
    if (!isEnabled()) {
      options.setDraftText(nextValue);
      return;
    }
    const prevDraft = options.draft();
    const refs = options.references();

    // 1. Expand partial backspace inside an `@reference` token to the entire reference run.
    let value = nextValue;
    let nextPos: number | undefined;
    if (!composing() && refs.length > 0) {
      const deletion = normalizeNativeReferenceDeletion({ text: prevDraft, references: refs }, nextValue);
      if (deletion) {
        value = deletion.text;
        nextPos = deletion.caret;
      }
    }

    // 1b. Expand partial deletion of an inline attachment citation (`[image-1.png]`) and sync attachments.
    if (!composing() && options.editAttachmentCitations) {
      const attachmentEdit = options.editAttachmentCitations(value);
      if (attachmentEdit) {
        const pos = attachmentEdit.text !== value ? attachmentEdit.caret : nextPos;
        dismissedText.set(null);
        if (pos !== undefined) {
          caret.set({ start: pos, end: pos });
          selectedRange.set({ start: pos });
        } else {
          caret.set(null);
          selectedRange.set(undefined);
        }
        return;
      }
    }

    dismissedText.set(null);
    if (nextPos !== undefined) {
      caret.set({ start: nextPos, end: nextPos });
      selectedRange.set({ start: nextPos });
    } else {
      caret.set(null);
      selectedRange.set(undefined);
    }

    // 3. Keep reference sidecars strictly synchronized with the edited text.
    if (refs.length > 0) {
      const doc = options.referenceDocument();
      const edited = editNativeReferences(doc, value);
      if (!options.setReferenceDocument({ ...edited, scope: { ...doc.scope } }, doc)) {
        options.setDraftText(value);
      }
    } else {
      options.setDraftText(value);
    }
  }

  function handleFocus() {
    inputFocused.set(true);
  }

  function handleBlur() {
    inputFocused.set(false);
    composing.set(false);
  }

  let lastThinkingCycleAt = 0;
  function triggerThinkingVariantCycle(): boolean {
    if (!options.onCycleThinkingVariant || composing()) return false;
    const now = Date.now();
    if (now - lastThinkingCycleAt < 50) return true;
    lastThinkingCycleAt = now;
    void options.onCycleThinkingVariant();
    return true;
  }

  function handleKeyPress(event: { key: string; modifiers?: { platform?: boolean; control?: boolean; alt?: boolean; shift?: boolean } }): boolean {
    if (composing()) return false;
    const mods = event.modifiers;
    if (
      mods &&
      (mods.platform || mods.control) &&
      !mods.alt &&
      !mods.shift &&
      event.key?.toLowerCase() === 't' &&
      triggerThinkingVariantCycle()
    ) {
      return true;
    }
    return false;
  }

  function handleSelectionChange(range: { start: number; end: number }) {
    selectedRange.set(undefined);
    const chips = composing() ? [] : [...options.references(), ...attachmentCitationRanges(options.draft(), options.attachments?.() ?? [])];
    const snapped = chips.length ? snapSelectionToChips(chips, range, untracked(caret)) : null;
    if (snapped) {
      caret.set(snapped);
      options.inputRef?.()?.setSelection(snapped.start, snapped.end);
      return;
    }
    caret.set(range);
  }

  function handleCompositionChange(event: { composing: boolean }) {
    composing.set(event.composing);
  }

  async function dispatchSend(intent: Pick<SendOptions, 'delivery'> = {}): Promise<boolean> {
    options.onBeforeSend?.();
    const textValue = options.draft();
    const needsPrepare = Boolean(magicCommand(textValue) || options.references().length > 0);
    return options.send({
      ...intent,
      inputMode: 'normal',
      ...(needsPrepare ? { prepare: input => compileNativePrompt(input, options.request, true) } : {}),
    });
  }

  async function submit(intent?: Pick<SendOptions, 'delivery'>): Promise<boolean> {
    if (!isEnabled()) return false;
    const textValue = options.draft();
    const attachments = options.attachments?.() ?? [];
    const references = options.references();
    if (!textValue.trim() && attachments.length === 0) return false;

    // `/clear` alias -> `/new` action.
    if (/^\s*\/clear(?:\s|$)/i.test(textValue) && options.actions?.new) {
      const doc = options.referenceDocument();
      if (!options.setReferenceDocument({ text: '', references: [], scope: { ...doc.scope } }, doc)) return false;
      dismissedText.set('');
      runActionSafely(options.actions.new, 'common.unavailable');
      return true;
    }

    // Route built-in local slash commands (`/new`, `/undo`, `/redo`, `/fork`, `/compact`, `/model`, `/timeline`, `/btw`).
    const routeResult = commandRouter.submit();
    if (routeResult === 'handled') {
      // Clear bare `/model` or `/timeline` after manual submit so the command text does not linger.
      const trimmed = options.draft().trim().toLowerCase();
      if (trimmed === '/model' || trimmed === '/timeline') {
        const doc = options.referenceDocument();
        options.setReferenceDocument({ text: '', references: [], scope: { ...doc.scope } }, doc);
      }
      return true;
    }
    if (routeResult === 'rejected') return false;

    return dispatchSend(intent);
  }

  const canAcceptNextPrompt = computed(() => !!options.nextPrompt?.text() && !options.draft() && !composing());

  function acceptNextPrompt() {
    const value = options.nextPrompt?.text();
    if (!value || options.draft() || composing() || activePopup() !== null) return false;
    options.setDraftText(value);
    restoreFocusAndCaret(value.length);
    return true;
  }
  const captureKeys = computed<readonly string[]>(() => {
    if (!isEnabled()) return DESKTOP_BASE_CAPTURE_KEYS;
    if ((slashOpen() && slashRows().length > 0) || (mentionOpen() && mentionRows().length > 0)) {
      return DESKTOP_AUTOCOMPLETE_CAPTURE_KEYS;
    }
    if (activePopup() !== null) {
      return DESKTOP_POPUP_DISMISS_CAPTURE_KEYS;
    }
    return options.commandContext().hasSession && canAcceptNextPrompt() ? DESKTOP_SESSION_CAPTURE_KEYS : DESKTOP_BASE_CAPTURE_KEYS;
  });

  function movePopupHighlight(delta: -1 | 1): boolean {
    if (slashOpen()) {
      const rows = slashRows();
      if (rows.length === 0) return false;
      slashSelectedIndex.set((slashSelectedIndex() + delta + rows.length) % rows.length);
      return true;
    }
    if (mentionOpen()) {
      const rows = mentionRows();
      if (rows.length === 0) return false;
      mentionSelectedIndex.set((mentionSelectedIndex() + delta + rows.length) % rows.length);
      return true;
    }
    return false;
  }

  function acceptPopupSelection(submitOnEnter: boolean): boolean {
    if (slashOpen()) {
      const rows = slashRows();
      const picked = rows[slashSelectedIndex()] ?? rows[0];
      if (!picked) return false;
      return selectSlashCommand(picked, submitOnEnter);
    }
    if (mentionOpen()) {
      const rows = mentionRows();
      const picked = rows[mentionSelectedIndex()] ?? rows[0];
      if (!picked) return false;
      return selectMention(picked);
    }
    return false;
  }

  const keyboardEligible = computed(
    () =>
      isEnabled() &&
      (options.keyboardActive ? options.keyboardActive() : true) &&
      isInputFocused() &&
      !composing(),
  );
  const focusedSelection = options.focusedComposerHasSelection;
  if (platform.os === 'windows' && focusedSelection) {
    const hasSelection = computed(() => {
      const range = caret();
      return range != null && range.start !== range.end;
    });
    effect(() => {
      if (!keyboardEligible()) return;
      focusedSelection.set(hasSelection);
      cleanup(() => {
        if (untracked(focusedSelection) === hasSelection) focusedSelection.set(undefined);
      });
    });
  }
  const popupHasRows = computed(
    () => (slashOpen() && slashRows().length > 0) || (mentionOpen() && mentionRows().length > 0),
  );

  const keymapBindOptions = (extra?: { repeat?: boolean }) => ({
    when: 'always' as const,
    overFocused: true,
    ...(extra?.repeat ? { repeat: true } : {}),
    ...(options.keymapScope ? { scope: options.keymapScope } : {}),
  });

  // NSH macOS ignores `captureKeys` / `onKeyDown` while a native `<Input>` owns first responder.
  // Bind navigation and popup keys through `keymap.bind(..., { when: 'always', overFocused: true })`
  // so typing, Backspace/Delete, caret movement, and IME composition stay 100% native.
  effect(() => {
    if (typeof keymap?.bind !== 'function') return;
    if (!keyboardEligible() || activePopup() === null) return;
    const hasRows = popupHasRows();
    cleanup(
      keymap.bind(
        'escape',
        () => {
          untracked(() => dismissPopup());
        },
        keymapBindOptions(),
      ),
    );
    if (!hasRows) return;
    cleanup(
      keymap.bind(
        {
          up: () => {
            untracked(() => movePopupHighlight(-1));
          },
          down: () => {
            untracked(() => movePopupHighlight(1));
          },
        },
        keymapBindOptions({ repeat: true }),
      ),
    );
    cleanup(
      keymap.bind(
        {
          enter: () => {
            untracked(() => acceptPopupSelection(true));
          },
          tab: () => {
            untracked(() => acceptPopupSelection(false));
          },
        },
        keymapBindOptions(),
      ),
    );
  });

  effect(() => {
    if (typeof keymap?.bind !== 'function') return;
    if (!keyboardEligible() || activePopup() !== null || !options.commandContext().hasSession || !canAcceptNextPrompt()) return;
    cleanup(
      keymap.bind(
        'tab',
        () => { untracked(acceptNextPrompt); },
        keymapBindOptions(),
      ),
    );
  });

  effect(() => {
    if (typeof keymap?.bind !== 'function') return;
    if (!keyboardEligible()) return;
    cleanup(
      keymap.bind(
        'mod+enter',
        () => {
          untracked(() => {
            if (options.onModEnter) void options.onModEnter();
            else void submit();
          });
        },
        keymapBindOptions(),
      ),
    );
  });

  effect(() => {
    if (typeof keymap?.bind !== 'function' || !options.onQueueShortcut) return;
    if (!keyboardEligible() || activePopup() !== null || !options.canQueueShortcut?.()) return;
    cleanup(keymap.bind('alt+enter', () => untracked(() => {
      if (keyboardEligible() && activePopup() === null && options.canQueueShortcut?.()) options.onQueueShortcut?.();
    }), keymapBindOptions()));
  });

  effect(() => {
    if (typeof keymap?.bind !== 'function') return;
    if (!keyboardEligible() || !options.onCycleThinkingVariant) return;
    const configured = options.thinkingVariantCombos?.();
    const combos = [...new Set([...(configured && configured.length > 0 ? configured : ['mod+t']), 'ctrl+t'])];
    const bindings: Record<string, () => void> = {};
    for (const combo of combos) {
      if (combo) bindings[combo] = () => { untracked(() => { triggerThinkingVariantCycle(); }); };
    }
    if (Object.keys(bindings).length === 0) return;
    try {
      cleanup(keymap.bind(bindings, keymapBindOptions()));
    } catch {
      for (const [combo, handler] of Object.entries(bindings)) {
        try {
          cleanup(keymap.bind(combo, handler, keymapBindOptions()));
        } catch {
          // Skip platform-unsupported combos individually.
        }
      }
    }
  });

  function handleKeyDown(e: DesktopComposerKeyEvent): boolean {
    if (composing()) return false;
    const mods = e.modifiers ?? {};

    if (
      (mods.platform || mods.control) &&
      !mods.alt &&
      !mods.shift &&
      e.key.toLowerCase() === 't' &&
      triggerThinkingVariantCycle()
    ) {
      return true;
    }

    if (e.key === 'Enter' && (mods.platform || mods.control)) {
      if (options.onModEnter) void options.onModEnter();
      else void submit();
      return true;
    }

    if (slashOpen()) {
      if (e.key === 'Escape') {
        dismissPopup();
        return true;
      }
      const rows = slashRows();
      if (rows.length > 0) {
        if (e.key === 'ArrowDown') {
          movePopupHighlight(1);
          return true;
        }
        if (e.key === 'ArrowUp') {
          movePopupHighlight(-1);
          return true;
        }
        if ((e.key === 'Enter' || e.key === 'Tab') && !mods.shift) {
          acceptPopupSelection(e.key === 'Enter');
          return true;
        }
      }
      return false;
    }

    if (mentionOpen()) {
      if (e.key === 'Escape') {
        dismissPopup();
        return true;
      }
      const rows = mentionRows();
      if (rows.length > 0) {
        if (e.key === 'ArrowDown') {
          movePopupHighlight(1);
          return true;
        }
        if (e.key === 'ArrowUp') {
          movePopupHighlight(-1);
          return true;
        }
        if ((e.key === 'Enter' || e.key === 'Tab') && !mods.shift) {
          acceptPopupSelection(e.key === 'Enter');
          return true;
        }
      }
      return false;
    }

    if (
      e.key === 'Tab' &&
      !mods.control &&
      !mods.platform &&
      !mods.alt &&
      !mods.shift && options.commandContext().hasSession
    ) {
      return acceptNextPrompt();
    }

    return false;
  }

  /** Safe handler for `<Input onSubmit={composer.handleInputSubmit} />`: accepts highlighted popup row if open, else submits. */
  function handleInputSubmit() {
    if (composing()) return;
    if (slashOpen()) {
      const rows = slashRows();
      const picked = rows[slashSelectedIndex()] ?? rows[0];
      if (picked) {
        selectSlashCommand(picked, true);
        return;
      }
    }
    if (mentionOpen()) {
      const rows = mentionRows();
      const picked = rows[mentionSelectedIndex()] ?? rows[0];
      if (picked) {
        selectMention(picked);
        return;
      }
    }
    void submit();
  }

  const placeholder = computed(() =>
      translate('chat.chatInput.placeholder.chat'),
  );

  const isBtwDraft = computed(() => isNativeBtwCommand(options.draft(), inputMode()));

  return {
    insertDrop,
    // Reactive state
    inputMode,
    isBtwDraft,
    activePopup,
    slashOpen,
    mentionOpen,
    slashTrigger,
    mentionTrigger,
    slashRows,
    slashSelectedIndex,
    setSlashSelectedIndex: (index: number) => slashSelectedIndex.set(index),
    commandsLoading,
    commandsFailed,
    mentionRows,
    mentionSelectedIndex,
    setMentionSelectedIndex: (index: number) => mentionSelectedIndex.set(index),
    mentionBusy,
    mentionFailed,
    references: options.references,
    selectedRange,
    inputFocused,
    composing,
    captureKeys,
    placeholder,

    // Actions & Input event adapters
    acceptNextPrompt,
    restoreFocusAndCaret,
    selectSlashCommand,
    selectMention,
    removeReference,
    dismissPopup,
    retryCommands,
    retryMentionSearch,
    handleFocus,
    handleBlur,
    handleChange,
    handleKeyDown,
    handleKeyPress,
    handleSelectionChange,
    handleCompositionChange,
    handleInputSubmit,
    submit,
  };
}

export type DesktopComposerController = ReturnType<typeof createDesktopComposerController>;
