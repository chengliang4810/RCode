import { Image, platform, type ViewStyle } from 'nsh';
import windowsBlack from './assets/brand/gcode-gc-mark-black.svg';
import windowsWhite from './assets/brand/gcode-gc-mark-white.svg';
import { colorScheme } from './appearance-colors';
import markBlack from './assets/brand/gcode-b-mark-black.svg';
import markWhite from './assets/brand/gcode-b-mark-white.svg';
import wordmarkBlack from './assets/brand/gcode-wordmark-black.svg';
import wordmarkWhite from './assets/brand/gcode-wordmark-white.svg';

/** Brand dimensions in native points, shared by welcome and About surfaces. */
export const gcodeBrandSizes = {
  mark: { compact: 32, standard: 64, hero: 96 },
  wordmark: { compact: 80, standard: 112, hero: 160 },
} as const;

export interface GCodeBrandProps {
  size?: keyof typeof gcodeBrandSizes.mark; pixelSize?: number; pixelWidth?: number; opacity?: number; style?: ViewStyle;
  /** Optional explicit dark-mode override (e.g. when a custom desktop theme differs from system colorScheme). */
  dark?: boolean;
  /** Hide a repeated decorative mark when the nearby wordmark already names GCode. */
  decorative?: boolean; testID?: string;
}

function BrandImage(props: GCodeBrandProps & { src: () => typeof markBlack; width: () => number; height: () => number }) {
  return <Image src={props.src()} testID={props.testID} accessible={!props.decorative} accessibilityLabel={props.decorative ? undefined : 'GCode'}
    style={{ width: props.width(), height: props.height(), objectFit: 'contain', ...(props.opacity !== undefined ? { opacity: props.opacity } : {}), ...props.style }} />;
}

/** The symbol follows the rendering window's appearance. */
export function GCodeMark(props: GCodeBrandProps) {
  const [light, dark] = platform.os === 'windows' ? [windowsBlack, windowsWhite] : [markBlack, markWhite];
  const dimension = () => props.pixelSize ?? gcodeBrandSizes.mark[props.size ?? 'standard'];
  const isDark = () => props.dark ?? (colorScheme() === 'dark');
  return <BrandImage {...props} src={() => isDark() ? dark : light} width={dimension} height={dimension} />;
}

/** The approved outlined wordmark, preserving its original aspect ratio. */
export function GCodeWordmark(props: GCodeBrandProps) {
  const width = () => props.pixelWidth ?? gcodeBrandSizes.wordmark[props.size ?? 'standard'];
  const isDark = () => props.dark ?? (colorScheme() === 'dark');
  return <BrandImage {...props} src={() => isDark() ? wordmarkWhite : wordmarkBlack} width={width} height={() => width() * wordmarkBlack.size.height / wordmarkBlack.size.width} />;
}
