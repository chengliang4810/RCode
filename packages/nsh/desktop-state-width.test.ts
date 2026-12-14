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
  desktopWorkStatusFits,
} from './desktop-state';

describe('desktop work status layout', () => {
  it('reacts to available logical width and yields to the context panel', ({ onTestFinished }) => {
    const open = desktopState.sidebarOpen();
    const width = desktopState.sidebarWidth();
    const context = desktopState.contextPanelOpen();
    const os = nshStub.platform.os;
    onTestFinished(() => {
      nshStub.platform.os = os;
      desktopState.sidebarOpen.set(open);
      desktopState.sidebarWidth.set(width);
      desktopState.contextPanelOpen.set(context);
    });
    desktopState.sidebarOpen.set(true);
    desktopState.sidebarWidth.set(260);
    expect(desktopWorkStatusFits(1280)).toBe(false);
    nshStub.platform.os = 'windows';
    expect(desktopWorkStatusFits(1280)).toBe(true);
    desktopState.sidebarWidth.set(400);
    expect(desktopWorkStatusFits(1280)).toBe(false);
    desktopState.sidebarOpen.set(false);
    expect(desktopWorkStatusFits(1010)).toBe(true);
    expect(desktopWorkStatusFits(1009)).toBe(false);
    desktopState.contextPanelOpen.set(true);
    expect(desktopWorkStatusFits(1920)).toBe(false);
  });
});
