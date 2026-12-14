import type { I18nKey } from './shared/lib/i18n/messages/en';
import type { VoiceTestError, VoiceTestState } from './settings-voice-test-core';

export const voiceTestErrorLabels: Record<VoiceTestError, I18nKey> = {
  'save-failed': 'settings.voice.volcengine.saveFailed', changed: 'filesView.unsaved.title',
  'not-configured': 'settings.providers.page.toast.apiKeyRequired',
  'asr-failed': 'chat.dictation.failed', 'cleanup-failed': 'common.unavailable',
};
export const voiceTestAsrAction = (state: VoiceTestState): I18nKey =>
  state.asr === 'failed' ? 'chat.dictation.retry' : state.asr === 'recording' ? 'settings.voice.volcengine.finishRecording'
    : state.asr === 'processing' ? 'chat.dictation.processing' : 'settings.voice.volcengine.startRecording';

/** Existing shared keys, all shipped in the ten dictionaries; no English-only native copy. */
export const voiceTestLabels: readonly I18nKey[] = [
  ...Object.values(voiceTestErrorLabels),
  'settings.voice.volcengine.asrTest', 'settings.voice.volcengine.testHelp', 'settings.voice.volcengine.silence',
  'settings.voice.volcengine.finishRecording', 'settings.voice.volcengine.startRecording', 'chat.dictation.processing',
  'chat.dictation.retry', 'settings.common.actions.cancel',
];
