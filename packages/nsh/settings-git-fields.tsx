import { colorScheme } from './appearance-colors';
import { getDefaultTheme } from './shared/lib/theme/themes';
import { nativeAppearance } from './appearance';

export function gitIdentityColor(value: string) {
  const mode = colorScheme(), { colors } = nativeAppearance.current()?.webTheme?.[mode] ?? getDefaultTheme(mode === 'dark');
  return value === 'error' ? colors.status.error : (value === 'keyword' || value === 'string' || value === 'function' || value === 'type') ? colors.syntax.base[value] : undefined;
}
