import { expect, it } from 'vitest';
import { effortWheel, snapEase } from './effort-slider';

it('maps wheel notches and trackpad movement to one level per step', () => {
  expect(effortWheel(-3, 'lines', 0).step).toBe(1);
  expect(effortWheel(1, 'lines', 0).step).toBe(-1);
  expect(effortWheel(-25, 'points', 0)).toEqual({ step: 0, remainder: -25 });
  expect(effortWheel(-25, 'points', -25)).toEqual({ step: 1, remainder: -2 });
  expect(effortWheel(12, 'points', -25)).toEqual({ step: 0, remainder: 12 });
});

it('follows V1 ease-out without overshooting either stop', () => {
  expect(snapEase(0)).toBe(0);
  expect(snapEase(.5)).toBeCloseTo(.68464, 4);
  expect(snapEase(1)).toBe(1);
  for (let i = 1; i <= 100; i++) expect(snapEase(i / 100)).toBeGreaterThan(snapEase((i - 1) / 100));
});
