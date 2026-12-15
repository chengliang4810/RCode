import { desktopColorWithAlpha, desktopPalette, mixDesktopColor } from './desktop-theme';
import type { EffortTheme } from './device-appearance-core';

// V1 internal/design/efforttheme.go, in appearance-page order.
const colors = {
  purple: ['#8050ed', '#9b6df5', '#7143da'],
  terracotta: ['#b95a3e', '#d7805e', '#ca6947'],
  deepBlue: ['#3152d9', '#637dfa', '#394bcb'],
  skyBlue: ['#006bd9', '#168df0', '#3aa4f2'],
  aurora: ['#4285f4', '#9b72cc', '#d96670'],
  silver: ['#ffffff', '#e8e8ef', '#c9ccd8'],
  gold: ['#c78c18', '#f1bc45', '#e3a324'],
} as const;

export function effortPalette(theme: EffortTheme = 'purple') {
  const accent = theme === 'accent' ? desktopPalette().primary : '';
  const strong = accent ? mixDesktopColor(accent, '#000000', .82) : '';
  const [start, middle, end] = theme === 'accent' ? [strong, accent, strong] : colors[theme];
  return {
    gradient: `linear-gradient(90deg, ${start}, ${middle}, ${end})`,
    glow: desktopColorWithAlpha(middle, .32),
    tint: desktopColorWithAlpha(end, .16),
    halo: desktopColorWithAlpha(end, .52),
    sheen: desktopColorWithAlpha(middle, .08),
    ink: theme === 'silver' ? 'rgba(0,0,0,0.45)' : 'rgba(255,255,255,0.55)',
  };
}
