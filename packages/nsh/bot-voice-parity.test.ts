import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { expect, it } from 'vitest';
import { settingsBasicFields, settingsBasicTarget } from './settings-basics-core';
import { voiceLocalModels } from './settings-voice-models-core';

const directory = path.dirname(fileURLToPath(import.meta.url));
const source = (relative: string) => readFileSync(path.join(directory, relative), 'utf8');
it('only exposes local transcription models and their settings target', () => {
  expect(voiceLocalModels.length).toBeGreaterThan(0);
  expect(voiceLocalModels.every(model => model.kind === 'stt')).toBe(true);
  const fields = settingsBasicFields('voice');
  expect(fields.find(field => field.key === 'sttLocalModel')).toMatchObject({ managed: true });
  expect(fields.filter(field => field.managed).map(field => settingsBasicTarget('voice', field))).toEqual(['voice.sttLocalModel']);
});

it('the unique native Host-storage explanation exists in all ten real dictionaries', () => {
  const locales = ['en', 'zh-CN', 'zh-TW', 'ja', 'ko', 'fr', 'es', 'pl', 'pt-BR', 'uk'];
  const values = locales.map(locale => {
    const dictionary = source(`./shared/lib/i18n/messages/${locale}.ts`);
    const matches = [...dictionary.matchAll(/['"]settings\.voice\.nativeModels\.hostStorage['"]:\s*(['"])(.+)\1,/g)];
    expect(matches).toHaveLength(1); expect(matches[0][2].length).toBeGreaterThan(20); return matches[0][2];
  });
  expect(new Set(values).size).toBe(10);
});
