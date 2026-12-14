export const customProviderProtocols: ReadonlyArray<{ label: string; package: string; version: string; path: string }>;
export function resolveCustomProviderURL(value: string, pkg: string): {
  baseURL: string; requestURL: string; modelsURL: string | null; inferredVersion: boolean;
} | null;
