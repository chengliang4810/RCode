import { createFeaturePicker } from '../features-picker-core';
import type { ModelRef } from '../chat-models-helpers';

export function featurePickerFixture(request: (path: string, method?: string, body?: unknown) => Promise<unknown>) {
  const selected = { providerID: 'p', modelID: 'm', variant: 'high' };
  const selections: ModelRef[] = [];
  let alive = true;
  const picker = createFeaturePicker({
    current: () => alive,
    request,
    select: value => selections.push(value),
    changed() {},
    close() {},
  });
  return { picker, selected, selections, retire: () => { alive = false; } };
}
