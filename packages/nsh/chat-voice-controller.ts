import { batch, cleanup, effect, host, keyboardFrame, lifecycle, platform, signal, untracked, type Accessor, type Signal } from 'nsh';
import { Haptics } from 'nsh/mobile';
import type { SpeechSettings } from './settings-voice-schema';
import { displayedRoute, nav, retainedChatRoute, type Route } from './app-navigation';
import { createAttachmentPick } from './attachment-pick';
import { createChatHoldToTalk } from './chat-hold-to-talk';
import { t } from './i18n';
import type { ChatTarget } from './model';
import type { NewSessionAdmissionState } from './new-session-admission';
import type { createPageOperations, PageOperation } from './page-operations';
import { native } from './runtime';
import { sameRuntimeScope } from './runtime-scope';
import { createSettingsVoiceRecognitionAdapter } from './settings-voice-recognition';
import { reportOwnedError, run, type createChat } from './state';
import { nextVoiceRecognitionOwner, observeNativeVoiceSettings } from './voice-settings';

type ChatErrorKey = Parameters<typeof t>[0];
export type ChatVoiceDeps = {
  route: Extract<Route, { kind: 'chat' }>; target: ChatTarget; chat: ReturnType<typeof createChat>; operations: ReturnType<typeof createPageOperations>;
  statusCurrent: () => boolean; readOnlyPrompt: Accessor<boolean>; recording: Signal<boolean>; tapRecording: Signal<boolean>; attaching: Signal<boolean>;
  inputMode: Accessor<'normal'>; admissionState: Accessor<NewSessionAdmissionState>;
  displayingSubmittedDraft: () => boolean; displayedDraft: () => string; composerComposing: () => boolean; sendDisabled: () => boolean;
  sendDraft: () => void; cancelSendDispatch: () => void; editCompactDraft: () => void; canEditDraft: () => boolean;
  focusEditor: (caret?: number) => void; referenceSelection: () => { start: number; end: number } | undefined;
  showChatError: (key: ChatErrorKey) => void;
  /** Called inside the read-only transition effect so Chat can close sibling overlays/chrome. */
  onReadOnlyPrompt?: () => void;
};

const draftWithTranscript = (draft: string, transcript: string) => transcript ? `${draft}${draft && !/\s$/.test(draft) ? ' ' : ''}${transcript}` : draft;
const attachmentErrors: ReadonlyArray<[RegExp, ChatErrorKey]> = [
  [/attachment_original_authorization_unavailable/, 'chat.attachments.originalAuthorizationUnavailable'],
  [/attachment_upload_pending_capacity/, 'chat.attachments.pendingCapacity'],
  [/attachment_receipt_storage_failed/, 'chat.attachments.receiptStorageFailed'],
  [/attachment_(capture|upload)_not_dispatched/, 'chat.attachments.notDispatched'],
];
const attachmentFailureKey = (phase: string, code: string): ChatErrorKey =>
  attachmentErrors.find(([pattern]) => pattern.test(code))?.[1] ?? (phase === 'cancel' ? 'chat.attachments.retirementPending' : /attachment_upload_unknown|networkConnectionLost|lost ACK/.test(code) ? 'chat.attachments.receiptPending' : 'common.unavailable');

/**
 * Facade controller for Chat message voice dictation
 * (hold-to-talk + tap dictation), attachment picking, and route sync/active binding.
 */
export function createChatVoiceController(deps: ChatVoiceDeps) {
  const { target, chat, operations } = deps, isSession = target.kind === 'session', current = operations.displayCurrent;
  const voiceSettings = observeNativeVoiceSettings(() => operations.operation()?.scope);

  const stopReply = () => { if (isSession) deps.cancelSendDispatch(); void run(chat.stop); };
  const voiceProvider = signal<SpeechSettings['sttProvider'] | null>(null);
  const voiceEnabled = () => voiceProvider() !== null;
  const voiceCanStart = (hold: boolean) => voiceEnabled() && !deps.readOnlyPrompt() && deps.statusCurrent() && operations.current() && chat.canSend() && !chat.sending() && !deps.attaching() && !deps.displayingSubmittedDraft() && chat.draftStatus() === 'ready' && deps.admissionState() === 'complete' && !chat.historyBusy() && !chat.historyRepairPending() && !chat.queueEdit() && !chat.pendingSend() && (!hold || (chat.draft() === '' && !deps.composerComposing() && keyboardFrame().height === 0));

  let speechDraftRev = 0, speechAttachments: ReturnType<typeof chat.attachments>;
  const holdToTalk = createChatHoldToTalk({
    canStart: voiceCanStart, haptic: style => Haptics.impact(style), focus: deps.editCompactDraft,
    active: (active, held) => {
      if (active) { speechDraftRev = chat.draftRevision(); speechAttachments = chat.attachments(); }
      batch(() => { deps.recording.set(active); deps.tapRecording.set(active && !held); });
    },
    async start(capture) {
      const lane = operations.capture(), provider = voiceProvider();
      const currentCapture = () => capture.current() && lane.current() && deps.statusCurrent() && !deps.readOnlyPrompt() && voiceProvider() === provider;
      if (!provider || !currentCapture()) throw new Error('voice_capture_stale');
      const adapter = await createSettingsVoiceRecognitionAdapter({ expectedHost: lane.scope, call: native, on: (n, cb) => host.on(n, cb), current: currentCapture, invalidated: capture.invalidated, level: capture.level, streaming: true });
      let disposal: Promise<void> | undefined;
      const dispose = () => disposal ??= adapter.dispose().catch(async () => adapter.dispose());
      if (!currentCapture()) { await dispose(); throw new Error('voice_capture_stale'); }
      capture.onCancel(dispose);
      return adapter.start({ owner: `chat-voice:${nextVoiceRecognitionOwner()}`, revision: 1, provider, partial: capture.partial });
    },
    complete: (intent, transcript) => {
      if (!deps.statusCurrent() || !operations.current() || deps.readOnlyPrompt() || !voiceEnabled() || chat.draftStatus() !== 'ready') return;
      const sameDraft = chat.draftRevision() === speechDraftRev && chat.attachments() === speechAttachments;
      if (isSession && intent === 'send' && !sameDraft) return;
      chat.setDraftText(draftWithTranscript(chat.draft(), transcript));
      if (intent === 'send' && sameDraft && !deps.sendDisabled()) deps.sendDraft(); else if (intent === 'edit') deps.editCompactDraft();
    },
    failed: () => { if (deps.statusCurrent()) deps.showChatError('chat.dictation.failed'); },
  });

  effect(() => { if (platform.os !== 'ios' && platform.os !== 'android') return; const next = voiceSettings()?.dictation ?? null; untracked(() => { if (voiceProvider() !== next) { holdToTalk.cancel(); voiceProvider.set(next); } }); });
  effect(() => { const top = displayedRoute(nav.routes().at(-1)); batch(() => { chat.syncActive.set(top !== deps.route && retainedChatRoute() === deps.route && current()); chat.active.set(top === deps.route); }); });
  effect(() => { voiceProvider(); if (!deps.statusCurrent() || deps.readOnlyPrompt() || !voiceEnabled()) untracked(holdToTalk.cancel); });
  cleanup(holdToTalk.cancel);

  const attachmentPicker = createAttachmentPick({
    target, current: () => !deps.readOnlyPrompt() && current() && chat.active() && lifecycle() === 'active', call: native,
    // Keep the NSH signal receiver bound via closure; passing attaching.set directly fails in the native engine.
    busy: value => deps.attaching.set(value),
    failed: (phase, failure, retirement) => { if (phase === 'cancel' && retirement) reportOwnedError(failure, retirement, 'chat.attachments.retirementPending'); else if (current() && chat.active()) deps.showChatError(attachmentFailureKey(phase, String(failure ?? ''))); },
  });
  effect(() => { deps.readOnlyPrompt(); chat.active(); lifecycle(); operations.operation(); untracked(attachmentPicker.sync); });
  effect(() => { if (deps.readOnlyPrompt()) untracked(() => { holdToTalk.cancel(); deps.onReadOnlyPrompt?.(); }); });
  cleanup(attachmentPicker.dispose);
  operations.onRetire(() => { holdToTalk.cancel(); voiceProvider.set(null); void attachmentPicker.cancel(); });

  async function attach(kind: 'files' | 'images', lane: PageOperation = operations.capture()) {
    if (deps.readOnlyPrompt() || deps.attaching() || !lane.current() || !chat.active()) return;
    const selection = chat.captureAttachment(lane, deps.referenceSelection());
    if (!selection.expectedHost || !sameRuntimeScope(selection.expectedHost, lane.scope) || selection.target.kind !== target.kind || selection.target.id !== target.id) { selection.retire(); deps.showChatError('common.unavailable'); return; }
    const added = await attachmentPicker.pick(lane, kind, selection);
    if (added && lane.current() && deps.canEditDraft() && !deps.recording()) deps.focusEditor(selection.caret());
  }

  return {
    voiceProvider, voiceEnabled, voiceCanStart, holdToTalk,
    voiceTouchVisible: () => holdToTalk.held() || (!deps.recording() && voiceCanStart(true)),
    voiceOverlayVisible: () => deps.recording() && !deps.tapRecording(),
    composerText: () => deps.tapRecording() ? draftWithTranscript(deps.displayedDraft(), holdToTalk.caption().trim()) : deps.displayedDraft(),
    voiceReadonly: () => deps.tapRecording() || (deps.recording() && holdToTalk.phase() !== 'processing'),
    composerPlaceholder: () => t('chat.dictation.inputPlaceholder'),
    sessionComposerPlaceholder: () => t('chat.dictation.inputPlaceholder'),
    pressDictation: () => holdToTalk.toggle(),
    attachmentPicker, chooseAttachment: (kind: 'images' | 'files') => { void run(() => attach(kind)); }, attach, stopReply,
  };
}
export type ChatVoiceController = ReturnType<typeof createChatVoiceController>;
