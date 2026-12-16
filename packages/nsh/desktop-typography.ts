import type { Row } from './model';
import { CODE_FONT_OPTIONS, DEFAULT_MONO_FONT, DEFAULT_UI_FONT } from './shared/lib/fontOptions';

export const typographyRows = [
  { role: 'ui', key: 'uiFont', size: 'fontSize', target: 'font-size', fallback: DEFAULT_UI_FONT, line: 0 },
  { role: 'chat', key: 'chatFont', size: 'chatFontSize', target: 'chat-font-size', fallback: 'ui', line: 1.625 },
  { role: 'composer', key: 'composerFont', size: 'composerFontSize', target: 'composer-font-size', fallback: 'chat', line: 0 },
  { role: 'code', key: 'monoFont', size: 'codeFontSize', target: 'code-font-size', fallback: DEFAULT_MONO_FONT, line: 0 },
  { role: 'editor', key: 'editorFont', size: 'editorFontSize', target: 'editor-font-size', fallback: 'code', line: 1.4 },
  { role: 'terminal', key: 'terminalFont', size: 'terminalFontSize', target: 'terminal-font-size', fallback: 'code', line: 1.55 },
] as const;
export type TypographyRow = typeof typographyRows[number];
type Role = TypographyRow['role'];
export type DesktopTypography = Record<Role, { fontFamily: string; size: number; line: number }>;
export const typographyFields = typographyRows.flatMap(({ key, size, line }) =>
  [key, size, key + 'Cjk', ...(line ? [key + 'Line'] : [])]);
export function sizeLimits(role: Role) {
  if (role === 'editor' || role === 'terminal') return { min: 9, max: role === 'editor' ? 32 : 52, base: 13 };
  return { min: 50, max: 200, base: 100 };
}
export function fontChoice(prefs: Row, row: TypographyRow) {
  const value = prefs[row.key];
  if (typeof value !== 'string') return row.fallback;
  const preset = row.role === 'code' && CODE_FONT_OPTIONS.find(o => o.id === value);
  return preset && preset.source ? 'local:' + preset.source.family : value;
}
export function resolveTypography(prefs: Row, available?: ReadonlySet<string>): DesktopTypography {
  const font = (value: unknown) => {
    if (typeof value !== 'string' || !value.startsWith('local:')) return '';
    const name = value.slice(6);
    return name && !/[,\\'"]/.test(name) && (!available || available.has(name)) ? name : '';
  };
  const resolved = {} as DesktopTypography;
  const pairs = {} as Record<Role, [string, string]>;
  for (const row of typographyRows) {
    const { role, key, size, fallback, line } = row;
    const choice = fontChoice(prefs, row);
    const mono = role === 'code' || role === 'editor' || role === 'terminal';
    const parent = choice === fallback && (fallback === 'ui' || fallback === 'chat' || fallback === 'code') ? pairs[fallback] : undefined;
    const first = parent?.[0] || font(choice) || (mono ? 'monospace' : 'system-ui');
    const second = font(prefs[key + 'Cjk']) || parent?.[1] || '';
    pairs[role] = [first, second];
    const { base, min, max } = sizeLimits(role);
    const n = prefs[size], height = prefs[key + 'Line'];
    resolved[role] = {
      fontFamily: second && second !== first ? first + ', ' + second : first,
      size: typeof n === 'number' && Number.isInteger(n) && n >= min && n <= max ? n : base,
      line: line && typeof height === 'number' && height >= 1 && height <= 3 ? height : line,
    };
  }
  return resolved;
}

