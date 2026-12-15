import { expect, it } from 'vitest';
import { editModel, modelConfig, suggestModel } from './settings-model-draft';

const draft = { name: '', id: '', tools: true, vision: false, context: '', output: '' };
const match = { tools: false, vision: true, context: 8192, output: 1024 };

it('inherits capabilities when saved before or after the catalog responds', () => {
  const manual = editModel(draft, 'id', 'model');
  const suggested = suggestModel(manual, match);
  expect(suggested).toMatchObject({ tools: false, vision: true, context: '8192', output: '1024' });
  expect(modelConfig(manual)).toEqual({ capabilities: { output: ['text'] } });
  expect(modelConfig(suggested)).toEqual(modelConfig(manual));
  expect(editModel(suggested, 'id', 'other')).toEqual({ ...draft, id: 'other' });
});

it('preserves explicit choices during a delayed lookup and on save', () => {
  let manual = editModel(draft, 'id', 'model');
  manual = editModel(manual, 'tools', true);
  manual = editModel(manual, 'vision', false);
  manual = editModel(manual, 'output', '256');
  const suggested = suggestModel(manual, match);
  expect(suggested).toMatchObject({ tools: true, vision: false, output: '256', context: '8192' });
  expect(modelConfig(suggested)).toEqual({
    capabilities: { tools: true, input: ['text'], output: ['text'] }, limit: { output: 256 },
  });
  expect(modelConfig(editModel(suggested, 'tools', false)).capabilities.tools).toBe(false);
});

it('distinguishes inherited, cleared and explicitly edited limits after discovery', () => {
  const unknown = suggestModel(draft, { context: null, output: null });
  expect(unknown).toMatchObject({ context: '', output: '' });
  expect(modelConfig(unknown)).not.toHaveProperty('limit');
  const found = suggestModel(draft, match);
  const cleared = suggestModel(editModel(found, 'context', ''), match);
  expect(cleared).toMatchObject({ context: '', output: '1024' });
  expect(modelConfig(cleared).limit).toEqual({ context: null });
  expect(modelConfig(editModel(cleared, 'vision', false), cleared)).not.toHaveProperty('limit');
  expect(modelConfig(editModel(cleared, 'output', '256'), cleared).limit).toEqual({ output: 256 });
});
