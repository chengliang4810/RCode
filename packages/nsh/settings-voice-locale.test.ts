import { expect, test } from 'vitest';
import { dict as en } from './shared/lib/i18n/messages/en';
import { dict as zhCN } from './shared/lib/i18n/messages/zh-CN';
import { dict as zhTW } from './shared/lib/i18n/messages/zh-TW';
import { dict as ja } from './shared/lib/i18n/messages/ja';
import { dict as ko } from './shared/lib/i18n/messages/ko';
import { dict as fr } from './shared/lib/i18n/messages/fr';
import { dict as es } from './shared/lib/i18n/messages/es';
import { dict as pl } from './shared/lib/i18n/messages/pl';
import { dict as ptBR } from './shared/lib/i18n/messages/pt-BR';
import { dict as uk } from './shared/lib/i18n/messages/uk';

test('voice settings and message actions retain dictation without read-aloud controls', () => {
  const inputKeys = [
    'chat.dictation.start', 'chat.dictation.insert', 'chat.dictation.cancel',
    'settings.voice.page.section.speechRecognition', 'settings.voice.page.field.enableVoiceInput',
    'settings.voice.page.provider.local', 'settings.voice.page.provider.server',
    'settings.voice.page.field.serverUrl', 'settings.voice.page.field.apiKey',
    'settings.voice.page.field.model', 'settings.voice.page.field.language', 'settings.voice.page.field.auto',
    'settings.voice.volcengine.asrResource', 'settings.voice.volcengine.asrContext',
    'settings.voice.volcengine.startRecording', 'settings.voice.volcengine.finishRecording',
    'settings.voice.nativeModels.languageUnavailable', 'settings.voice.nativeModels.notInstalled',
  ] as const;
  const removed = /^(?:mobile\.menu\.autoRead|(?:chat\.messageBody|filesView)\.tts\.|voice\.status\.speaking|settings\.voice\.(?:volcengine\.(?:speaker|resource)$|page\.(?:section\.playbackAndSummary|preview\.|actions\.preview|tooltip\.localTts|field\.(?:ttsInputMode|messageReadAloud|summarizeBeforePlayback|speechRate|speechPitch|speechVolume))))/;
  for (const dict of [en, zhCN, zhTW, ja, ko, fr, es, pl, ptBR, uk]) {
    expect(Object.keys(dict).filter(key => removed.test(key))).toEqual([]);
    for (const key of inputKeys) expect(dict[key].trim(), key).not.toBe('');
    for (const key of ['settings.gcode.visual.field.showSplitAssistantMessageActionsTooltip', 'settings.notifications.page.summary.modelTooltip'] as const) {
      expect(dict[key].trim()).not.toBe('');
      expect(dict[key]).not.toMatch(/朗[读讀]|read aloud|voice summaries|読み上げ|소리 내어 읽기|à haute voix|en voz alta|na głos|em voz alta|озвучення/i);
    }
  }
});
