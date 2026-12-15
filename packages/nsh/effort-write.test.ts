import { expect, it, vi } from 'vitest';
import { createEffortWriter, type EffortChoice } from './effort-write';

const pick = (next: string) => ({ providerId: 'p', modelId: 'm', next });
const current = () => true;

it('holds the latest choice through a slow save and skips superseded writes', async () => {
  const writes: string[] = [];
  const publish = vi.fn(), failed = vi.fn();
  let finish!: (ok: boolean) => void;
  const writer = createEffortWriter(async choice => {
    writes.push(choice.next);
    if (writes.length === 1) return new Promise<boolean>(resolve => { finish = resolve; });
    return true;
  }, publish, failed);
  const pending = writer.choose(pick('high'), current);
  writer.choose(pick('low'), current);
  expect(writer.choose(pick('medium'), current)).toBe(pending);
  expect(publish).toHaveBeenLastCalledWith(pick('medium'));
  expect(writes).toEqual(['high']);
  finish(false);
  expect(await pending).toBe(true);
  expect(writes).toEqual(['high', 'medium']);
  expect(failed).not.toHaveBeenCalled();
  expect(publish).toHaveBeenLastCalledWith(null);
  expect(writer.pending()).toBeUndefined();
});

it('clears the preview and reports a rejected final choice', async () => {
  const publish = vi.fn(), failed = vi.fn();
  const writer = createEffortWriter(async () => false, publish, failed);
  expect(await writer.choose(pick('low'), current)).toBe(false);
  expect(failed).toHaveBeenCalledTimes(1);
  expect(publish).toHaveBeenLastCalledWith(null);
});

it('does not replay queued effort after leaving its model', async () => {
  let active = true;
  const save = vi.fn(async (_choice: EffortChoice) => true);
  const writer = createEffortWriter(save, vi.fn(), vi.fn());
  const result = writer.choose(pick('medium'), () => active);
  writer.choose(pick('high'), () => active);
  active = false;
  expect(await result).toBe(false);
  expect(save).toHaveBeenCalledTimes(1);
});

it('uses the new model’s own scope when an old request finishes late', async () => {
  let firstActive = true;
  const save = vi.fn(async (_choice: EffortChoice) => true);
  const writer = createEffortWriter(save, vi.fn(), vi.fn());
  writer.choose(pick('medium'), () => firstActive);
  firstActive = false;
  const next = { ...pick('low'), modelId: 'other' };
  expect(await writer.choose(next, current)).toBe(true);
  expect(save).toHaveBeenLastCalledWith(next);
});
