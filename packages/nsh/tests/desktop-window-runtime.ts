import { vi } from 'vitest';

const hoisted = vi.hoisted(() => {
  type ContextImpl<T> = {
    (): T;
    Provider: (props: { value: T; children?: unknown }) => unknown;
  };

  const storageMap = new Map<string, string>();
  function signal<T>(initial: T) {
    let value = initial;
    const read = (() => value) as { (): T; set: (next: T) => void; update: (fn: (prev: T) => T) => void };
    read.set = (next: T) => {
      value = next;
    };
    read.update = (fn: (prev: T) => T) => {
      value = fn(value);
    };
    return read;
  }

  function makeContext<T>(defaultValue: T): ContextImpl<T> {
    const stack: T[] = [];
    const read = (() => (stack.length > 0 ? stack[stack.length - 1]! : defaultValue)) as ContextImpl<T>;
    read.Provider = (props: { value: T; children?: unknown }) => {
      stack.push(props.value);
      try {
        return typeof props.children === 'function' ? (props.children as () => unknown)() : props.children;
      } finally {
        stack.pop();
      }
    };
    return read;
  }

  const rt = {
    signal,
    computed: <T>(fn: () => T) => fn,
    effect: () => {},
    batch: <T>(fn: () => T) => fn(),
    untracked: <T>(fn: () => T) => fn(),
    cleanup: () => {},
    Storage: {
      _map: storageMap,
      getItem: async (key: string) => storageMap.get(key) ?? null,
      setItem: async (key: string, value: string) => {
        storageMap.set(key, value);
      },
      removeItem: async (key: string) => {
        storageMap.delete(key);
      },
    },
  };

  return {
    rt,
    resetRuntime() {
      storageMap.clear();
    },
    makeContext,
  };
});

vi.mock('nsh', () => ({
  signal: (...args: unknown[]) => (hoisted.rt.signal as any)(...args),
  computed: (...args: unknown[]) => (hoisted.rt.computed as any)(...args),
  effect: (...args: unknown[]) => (hoisted.rt.effect as any)(...args),
  batch: (...args: unknown[]) => (hoisted.rt.batch as any)(...args),
  untracked: (...args: unknown[]) => (hoisted.rt.untracked as any)(...args),
  cleanup: (...args: unknown[]) => (hoisted.rt.cleanup as any)(...args),
  context: hoisted.makeContext,
  colorScheme: () => 'dark' as const,
  locale: () => 'zh-CN',
  setColorScheme: () => {},
  token: () => '#1a1a1a',
  platform: { os: 'macos', desktop: true },
  host: { params: { desktop: true }, on: () => () => {} },
  Storage: {
    getItem: (key: string) => hoisted.rt.Storage.getItem(key),
    setItem: (key: string, value: string) => hoisted.rt.Storage.setItem(key, value),
    removeItem: (key: string) => hoisted.rt.Storage.removeItem(key),
  },
}));

vi.mock('../desktop-motion', () => ({
  desktopConfigureDisclosureLayout: () => {},
}));

export { hoisted as desktopWindowRuntime };
