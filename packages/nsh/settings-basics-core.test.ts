import { expect, it } from 'vitest';
import { settingsBasicFields, settingsBasicFieldVisible } from './settings-basics-core';

const visible = (data: Record<string, unknown>) => settingsBasicFields('voice').filter(field => !field.managed && settingsBasicFieldVisible(field, data)).map(field => field.key);
it('shows only the fields of the selected recognition provider', () => {
  const common = ['dictationEnabled', 'sttProvider'];
  expect(visible({})).toEqual(common);
  expect(visible({ sttProvider: 'local' })).toEqual(common);
  expect(visible({ sttProvider: 'volcengine' })).toEqual([...common, 'asrResourceId', 'asrContext', 'apiKey']);
  expect(visible({ sttProvider: 'openai-compatible' })).toEqual([...common, 'sttServerUrl', 'sttApiKey', 'sttModel', 'sttLanguage']);
});
