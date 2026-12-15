import { describe, expect, it, vi } from 'vitest';

const storageMap = vi.hoisted(() => new Map<string, string>());

const nshStub = vi.hoisted(() => {
  const makeSignal = <T>(initial: T) => {
    let value = initial;
    const fn = (() => value) as (() => T) & {
      set: (next: T) => void;
      update: (updater: (prev: T) => T) => void;
    };
    fn.set = (next: T) => {
      value = next;
    };
    fn.update = (updater: (prev: T) => T) => {
      value = updater(value);
    };
    return fn;
  };
  return {
    signal: makeSignal,
    computed: <T>(fn: () => T) => fn,
    effect: () => {},
    cleanup: () => {},
    untracked: <T>(fn: () => T) => fn(),
    batch: (fn: () => void) => fn(),
    colorScheme: () => 'dark' as const,
    locale: () => 'zh-CN',
    setColorScheme: () => {},
    token: () => '#1a1a1a',
    platform: { os: 'macos', desktop: true },
    host: { params: { desktop: true }, on: () => () => {} },
    Storage: {
      getItem: async (key: string) => storageMap.get(key) ?? null,
      setItem: async (key: string, value: string) => {
        storageMap.set(key, value);
      },
    },
  };
});

vi.mock('nsh', () => nshStub);
vi.mock('./desktop-motion', () => ({
  desktopConfigureDisclosureLayout: () => {},
}));

import {
  desktopState,
  desktopToggleWorkStatus,
} from './desktop-state';

describe('desktop work status layout', () => {
  it('toggles only the overview overlay', () => {
    const width = desktopState.sidebarWidth();
    expect(desktopState.workStatusOverlayOpen()).toBe(false);
    desktopToggleWorkStatus();
    expect(desktopState.workStatusOverlayOpen()).toBe(true);
    desktopToggleWorkStatus();
    expect(desktopState.workStatusOverlayOpen()).toBe(false);
    expect(desktopState.sidebarWidth()).toBe(width);
  });
});
