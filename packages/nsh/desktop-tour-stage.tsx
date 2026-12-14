import { Canvas, cleanup, effect, lifecycle, platform, reduceMotion, signal, Text, untracked, View, type JSX, type ViewStyle } from 'nsh';
import { hasMacGlass } from './glass-surface';
import { Button, Tab, Tabs } from 'nsh/base';
import claudeIcon from './assets/model-icons/claude.svg';
import deepseekIcon from './assets/model-icons/deepseek.svg';
import geminiIcon from './assets/model-icons/gemini.svg';
import gptIcon from './assets/model-icons/gpt.svg';
import kimiIcon from './assets/model-icons/kimi.svg';
import qwenIcon from './assets/model-icons/qwen.svg';
import { GCodeMark } from './branding';
import { Icon } from './Icon';
import { t } from './i18n';
import type { I18nKey } from './shared/lib/i18n/messages/en';
import {
  DESKTOP_GLASS_PILL_ACTIVE_STYLE,
  DesktopSpinner,
  desktopGlassPillHoverStyle,
  desktopIconSpringHoverStyle,
  desktopSpringTransition,
} from './desktop-motion';
import { desktopGlassActiveFill, desktopGlassInsetFill, desktopPalette } from './desktop-theme';

type TourIconName = Parameters<typeof Icon>[0]['name'];

/**
 * Sampled vector contour of `assets/brand/gcode-b-mark-white.svg` (0..100 viewBox).
 * Drives both particle-to-contour gathering and the luminous aurora outline trace.
 */
const GCODE_CONTOUR_SUBPATHS: ReadonlyArray<ReadonlyArray<readonly [number, number]>> = [
  [
    [63.4, 23.1], [61.5, 20.4], [59.2, 18.1], [56.7, 15.9], [54, 14.1], [51.1, 12.6], [48, 11.4], [44.8, 10.5],
    [41.5, 10], [38.2, 9.8], [34.8, 10], [31.8, 10.5], [28.8, 11.2], [26.3, 12.2], [23.2, 13.5], [20.3, 15.2],
    [17.6, 17], [15.1, 19.1], [12.8, 21.4], [10.7, 23.9], [8.8, 26.6], [7.1, 29.5], [5.7, 32.5], [4.4, 35.6],
    [3.5, 38.9], [2.7, 42.3], [2.3, 45.2], [2.1, 48.3], [2, 50.3], [2.1, 53.8], [2.4, 57.1], [2.9, 60.3],
    [3.6, 63.4], [4.5, 66.4], [5.5, 69.2], [7, 72.4], [8.7, 75.4], [10.6, 78.1], [12.8, 80.6], [15.1, 82.8],
    [17.7, 84.8], [20.5, 86.5], [23.4, 87.9], [26.5, 88.9], [29.8, 89.7], [33.2, 90.1], [35.6, 90.2], [38.7, 90.1],
    [41.7, 89.7], [44.8, 89.1], [47.7, 88.3], [50.6, 87.1], [53.3, 85.6], [55.8, 83.9], [57.1, 82.9], [55.6, 80.2],
    [54.1, 77.5], [52.6, 74.9], [51, 72.2], [50.5, 71.2], [48.1, 73.1], [45.4, 74.6], [42.6, 75.8], [39.7, 76.5],
    [36.6, 76.9], [35.6, 76.9], [32.3, 76.6], [29.2, 75.9], [26.5, 74.7], [23.7, 72.8], [21.6, 70.7], [19.7, 68.1],
    [18.2, 65.2], [17, 62.4], [16.2, 59.2], [15.6, 55.8], [15.4, 52.7], [15.3, 50.3], [15.5, 47.1], [16, 43.9],
    [16.7, 40.8], [17.8, 37.9], [19.1, 35.2], [20.9, 32.4], [23, 30], [25.3, 27.9], [27.8, 26.2], [30.8, 24.8],
    [31.9, 24.4], [34.9, 23.8], [38, 23.6], [41.1, 23.8], [44.2, 24.6], [47.1, 25.9], [49.6, 27.6], [51.9, 29.8],
    [53.2, 31.4], [55.6, 33.2], [58.7, 33.5], [61.5, 32.3], [63.6, 30.1], [64.6, 27.2], [64, 24.2], [63.4, 23.1],
    [63.4, 23.1],
  ],
  [
    [31.9, 42.4], [35, 42.4], [38, 42.4], [41.1, 42.4], [44.1, 42.4], [47.2, 42.4], [50.3, 42.5], [53.5, 43],
    [56.5, 44], [59.2, 45.6], [61.4, 47.7], [63.1, 50.3], [64.2, 53.1], [64.9, 56.3], [65.1, 59.6], [65.1, 60.3],
    [65.3, 63.3], [65.7, 66.4], [66.7, 69.2], [68.2, 72.1], [70.3, 74.2], [73, 75.9], [76, 76.7], [78.4, 76.9],
    [81.4, 76.6], [84.4, 75.7], [87, 74.1], [89, 72.2], [91.7, 70.7], [94.7, 71.2], [96.9, 73.2], [98, 76],
    [97.6, 79], [96, 81.5], [93.8, 83.9], [91.5, 85.9], [88.8, 87.6], [86, 88.9], [83, 89.7], [79.8, 90.1],
    [78.1, 90.2], [74.9, 90], [71.8, 89.5], [68.5, 88.5], [65.5, 87.1], [62.7, 85.3], [60.2, 83.1], [58, 80.7],
    [56.1, 77.9], [54.7, 75.2], [53.6, 72.4], [52.7, 69.3], [52.1, 66.1], [51.9, 62.8], [51.8, 61.3], [51.4, 58.3],
    [49.3, 56.1], [46.3, 55.6], [45.9, 55.6], [42.8, 55.6], [39.7, 55.6], [36.6, 55.6], [33.6, 55.6], [31.9, 55.6],
    [29, 54.7], [27.1, 52.3], [26.4, 49.2], [26.9, 46.1], [28.7, 43.5], [31.5, 42.4], [31.9, 42.4], [31.9, 42.4],
  ],
  [
    [69.8, 44.7], [72.5, 43.3], [75.4, 42.3], [78.5, 41.7], [81.7, 41.6], [84.9, 42], [87.9, 42.8], [90.8, 44.1],
    [93.4, 45.8], [95.7, 48], [96.3, 48.7], [97.7, 51.4], [97.4, 54.4], [95.6, 56.8], [92.9, 58.1], [89.8, 57.8],
    [87.7, 56.3], [85.3, 54.4], [82.3, 53.4], [79.3, 53.4], [76.3, 54.4], [73.7, 56], [69.8, 44.7],
  ],
];

const GCODE_CONTOUR_FLAT: ReadonlyArray<readonly [number, number]> = GCODE_CONTOUR_SUBPATHS.flat();

/** Adaptive Liquid Glass aurora palette shared across all onboarding scenes. */
export function desktopTourPalette() {
  const p = desktopPalette();
  const dark = p.dark;
  return {
    dark,
    cyan: dark ? '#38bdf8' : '#0284c7',
    cyanSoft: dark ? '#7dd3fc' : '#38bdf8',
    aqua: dark ? '#22e1c9' : '#0d9488',
    indigo: dark ? '#818cf8' : '#4f46e5',
    violet: dark ? '#c084fc' : '#9333ea',
    pink: dark ? '#f472b6' : '#db2777',
    emerald: dark ? '#34d399' : '#059669',
    emeraldSoft: dark ? '#6ee7b7' : '#10b981',
    rose: dark ? '#fb7185' : '#e11d48',
    deepseek: '#4d6bfe',
    fg: p.foreground,
    connectPanel: p.background,
    connectNode: p.elevated,
    fgMuted: p.mutedForeground,
    fgSubtle: dark ? 'rgba(255, 255, 255, 0.44)' : 'rgba(15, 23, 42, 0.46)',
    border: dark ? 'rgba(255, 255, 255, 0.10)' : 'rgba(15, 23, 42, 0.08)',
    borderStrong: dark ? 'rgba(125, 211, 252, 0.34)' : 'rgba(2, 132, 199, 0.30)',
    cardBg: dark ? 'rgba(22, 25, 36, 0.62)' : 'rgba(255, 255, 255, 0.74)',
    cardBgHover: dark ? 'rgba(30, 35, 50, 0.76)' : 'rgba(255, 255, 255, 0.88)',
    cardBgSelected: dark ? 'rgba(24, 38, 56, 0.74)' : 'rgba(240, 249, 255, 0.88)',
    glassTintSelected: dark ? 'rgba(56, 189, 248, 0.14)' : 'rgba(14, 165, 233, 0.10)',
    glassTintEmerald: dark ? 'rgba(52, 211, 153, 0.14)' : 'rgba(16, 185, 129, 0.11)',
    glassTintIndigo: dark ? 'rgba(129, 140, 248, 0.14)' : 'rgba(79, 70, 229, 0.09)',
    glassTintHover: dark ? 'rgba(255, 255, 255, 0.07)' : 'rgba(255, 255, 255, 0.34)',
    cardSheen: dark
      ? 'linear-gradient(155deg, rgba(255, 255, 255, 0.08) 0%, rgba(255, 255, 255, 0.015) 48%, rgba(56, 189, 248, 0.025) 100%)'
      : 'linear-gradient(155deg, rgba(255, 255, 255, 0.90) 0%, rgba(255, 255, 255, 0.60) 55%, rgba(224, 242, 254, 0.32) 100%)',
    cardSelectedSheen: dark
      ? 'linear-gradient(155deg, rgba(56, 189, 248, 0.15) 0%, rgba(129, 140, 248, 0.07) 56%, rgba(15, 23, 42, 0.14) 100%)'
      : 'linear-gradient(155deg, rgba(224, 242, 254, 0.86) 0%, rgba(255, 255, 255, 0.80) 58%, rgba(238, 242, 255, 0.74) 100%)',
    cardShadow: dark
      ? '0 8px 24px rgba(0, 0, 0, 0.24)'
      : '0 6px 20px rgba(15, 23, 42, 0.06)',
    cardSelectedShadow: dark
      ? '0 12px 30px rgba(0, 0, 0, 0.30), 0 0 22px rgba(56, 189, 248, 0.12)'
      : '0 10px 24px rgba(2, 132, 199, 0.10)',
    ctaBg: dark ? '#FFFFFF' : '#0F172A',
    ctaFg: dark ? '#050810' : '#FFFFFF',
    ctaHoverBg: dark ? '#E8F4FF' : '#1E293B',
    fxColors: dark
      ? ['#FFFFFF', '#38BDF8', '#818CF8', '#22E1C9', '#C084FC', '#F472B6']
      : ['#0284C7', '#4F46E5', '#0D9488', '#9333EA', '#EC4899', '#38BDF8'],
  };
}

/** Canonical compact yet spacious golden bounds for standalone onboarding windows. */
export const DESKTOP_ONBOARDING_WINDOW_SIZE = Object.freeze({ width: 680, height: 588 });
export const DESKTOP_ONBOARDING_WINDOW_MIN_SIZE = Object.freeze({ width: 640, height: 560 });

/**
 * Translucent atmospheric window stage behind native macOS 26 Liquid Glass cards.
 * Relies on `<Window backdrop="window">` rather than painting a heavy opaque sheet over the root,
 * so the desktop vibrancy and underlying aurora field genuinely refract through foreground glass controls.
 */
export function desktopTourWindowSurfaceStyle(): ViewStyle {
  const tp = desktopTourPalette();
  return platform.os === 'macos'
    ? {
        flex: 1,
        width: '100%',
        height: '100%',
        backgroundColor: tp.dark ? 'rgba(8, 11, 19, 0.44)' : 'rgba(246, 249, 255, 0.48)',
        overflow: 'hidden',
        position: 'relative',
        flexDirection: 'column',
      }
    : {
        flex: 1,
        width: '100%',
        height: '100%',
        backgroundColor: desktopPalette().background,
        overflow: 'hidden',
        position: 'relative',
        flexDirection: 'column',
      };
}

/**
 * Native macOS 26 Liquid Glass (`NSGlassEffectView`) card surface used across all onboarding acts.
 * Omits opaque borders on macOS so Apple's native refracted specular rim shines cleanly over the aurora field.
 */
export function desktopTourGlassCardStyle(options?: {
  selected?: boolean;
  radius?: number;
  variant?: 'regular' | 'clear';
  accent?: 'cyan' | 'emerald' | 'indigo' | 'none';
}): ViewStyle {
  const tp = desktopTourPalette();
  const radius = options?.radius ?? 16;
  const selected = options?.selected === true;
  const variant = options?.variant ?? (selected ? 'regular' : 'clear');
  const tint =
    options?.accent === 'emerald'
      ? tp.glassTintEmerald
      : options?.accent === 'indigo'
        ? tp.glassTintIndigo
        : selected || options?.accent === 'cyan'
          ? tp.glassTintSelected
          : undefined;
  const accentBorder =
    options?.accent === 'emerald'
      ? (tp.dark ? 'rgba(52, 211, 153, 0.36)' : 'rgba(5, 150, 105, 0.30)')
      : options?.accent === 'indigo'
        ? (tp.dark ? 'rgba(129, 140, 248, 0.36)' : 'rgba(79, 70, 229, 0.26)')
        : selected
          ? tp.borderStrong
          : tp.border;

  return hasMacGlass()
    ? {
        borderRadius: radius,
        borderCurve: 'continuous',
        borderWidth: 0,
        backgroundColor: 'transparent',
        glassEffect: variant,
        ...(tint ? { glassTintColor: tint } : {}),
        backdropFilter: variant === 'regular' ? 'blur(26px) saturate(1.5)' : 'blur(18px) saturate(1.4)',
        boxShadow: selected ? tp.cardSelectedShadow : tp.cardShadow,
      }
    : {
        borderRadius: radius,
        borderWidth: 0.75,
        borderColor: accentBorder,
        backgroundColor: selected ? tp.cardBgSelected : tp.cardBg,
        backgroundImage: selected ? tp.cardSelectedSheen : tp.cardSheen,
        ...(platform.os !== 'android'
          ? { boxShadow: selected ? tp.cardSelectedShadow : tp.cardShadow }
          : {}),
      };
}

/** Native macOS 26 Liquid Glass pill / capsule surface (floating step nav, chips, secondary actions). */
export function desktopTourGlassCapsuleStyle(options?: {
  variant?: 'regular' | 'clear';
  tint?: string;
  radius?: number;
}): ViewStyle {
  const tp = desktopTourPalette();
  const radius = options?.radius ?? 999;
  const variant = options?.variant ?? 'clear';

  return hasMacGlass()
    ? {
        borderRadius: radius,
        ...(radius < 999 ? { borderCurve: 'continuous' as const } : {}),
        borderWidth: 0,
        backgroundColor: 'transparent',
        glassEffect: variant,
        ...(options?.tint ? { glassTintColor: options.tint } : {}),
        backdropFilter: variant === 'regular' ? 'blur(24px) saturate(1.5)' : 'blur(16px) saturate(1.35)',
        boxShadow: variant === 'regular'
          ? (tp.dark ? '0 8px 24px rgba(0, 0, 0, 0.28)' : '0 6px 20px rgba(15, 23, 42, 0.09)')
          : (tp.dark ? '0 4px 14px rgba(0, 0, 0, 0.18)' : '0 4px 12px rgba(15, 23, 42, 0.05)'),
      }
    : {
        borderRadius: radius,
        borderWidth: 0.5,
        borderColor: tp.border,
        backgroundColor: options?.tint ?? desktopGlassInsetFill(),
      };
}

/** Hover highlight for interactive Liquid Glass tour cards (preserves native refracted rim on macOS without transform op-list snap). */
export function desktopTourGlassCardHoverStyle(selected = false): ViewStyle {
  const tp = desktopTourPalette();
  if (hasMacGlass()) {
    return {
      glassTintColor: selected ? tp.glassTintSelected : tp.glassTintHover,
    };
  }
  return {
    backgroundColor: selected ? tp.cardBgSelected : tp.cardBgHover,
    borderColor: selected
      ? (tp.dark ? 'rgba(125, 211, 252, 0.50)' : 'rgba(2, 132, 199, 0.44)')
      : (tp.dark ? 'rgba(255, 255, 255, 0.20)' : 'rgba(15, 23, 42, 0.16)'),
  };
}

const isDesktopPlatform = () =>
  platform.os === 'macos' || platform.os === 'windows' || platform.os === 'linux';

/** Smooth 60fps animation clock that pauses when inactive, reduced-motion, or mobile-backgrounded. */
function createAnimationClock(active: () => boolean) {
  const tick = signal(0);
  let rafId: number | undefined;
  let startedAt = Date.now();
  let lastFrameAt = startedAt;
  let elapsedMs = 0;

  const stop = () => {
    if (rafId !== undefined && typeof cancelAnimationFrame === 'function') {
      cancelAnimationFrame(rafId);
    }
    rafId = undefined;
  };

  effect(() => {
    const lifecycleOk = isDesktopPlatform() ? true : lifecycle() === 'active';
    const running = active() && lifecycleOk && !reduceMotion();
    stop();
    if (!running || typeof requestAnimationFrame !== 'function') return;
    lastFrameAt = Date.now();
    const step = () => {
      const now = Date.now();
      const dt = Math.min(48, Math.max(4, now - lastFrameAt));
      lastFrameAt = now;
      elapsedMs += dt;
      tick.set(elapsedMs);
      rafId = requestAnimationFrame(step);
    };
    rafId = requestAnimationFrame(step);
    return stop;
  });

  cleanup(stop);
  return {
    elapsed: () => tick(),
    reset() {
      elapsedMs = 0;
      startedAt = Date.now();
      lastFrameAt = startedAt;
      tick.set(0);
    },
    startedAt: () => startedAt,
  };
}

/** Cubic Bezier evaluation helper for photon packet animation along curves. */
function cubicPoint(
  tNorm: number,
  x0: number,
  y0: number,
  x1: number,
  y1: number,
  x2: number,
  y2: number,
  x3: number,
  y3: number,
): [number, number] {
  const u = 1 - tNorm;
  const tt = tNorm * tNorm;
  const uu = u * u;
  const uuu = uu * u;
  const ttt = tt * tNorm;
  return [
    uuu * x0 + 3 * uu * tNorm * x1 + 3 * u * tt * x2 + ttt * x3,
    uuu * y0 + 3 * uu * tNorm * y1 + 3 * u * tt * y2 + ttt * y3,
  ];
}

// ============================================================================
// 1. DesktopTourStageCanvas — Full-Stage Aurora, Silk Ribbons & Particle Engine
// ============================================================================

export interface DesktopTourStageFx {
  gather: (rx?: number, ry?: number, emblemSize?: number) => void;
  burst: (rx?: number, ry?: number, count?: number, emerald?: boolean) => void;
  confetti: () => void;
  stepPulse: (stepRatio: number) => void;
}

interface StageParticle {
  kind: 'ambient' | 'gather' | 'burst' | 'confetti';
  x: number;
  y: number;
  px: number;
  py: number;
  tx: number;
  ty: number;
  vx: number;
  vy: number;
  r: number;
  len: number;
  rot: number;
  vrot: number;
  age: number;
  life: number;
  delay: number;
  colorIndex: number;
  emerald?: boolean;
  shape: 'dot' | 'streak' | 'ring';
}

interface Shockwave {
  x: number;
  y: number;
  radius: number;
  maxRadius: number;
  alpha: number;
  color: string;
}

export function createDesktopTourStageFx(): {
  fx: DesktopTourStageFx;
  bind: (impl: DesktopTourStageFx | null) => void;
} {
  let current: DesktopTourStageFx | null = null;
  let queued: Array<() => void> = [];
  const dispatch = (fn: (impl: DesktopTourStageFx) => void) => {
    if (current) fn(current);
    else queued.push(() => { if (current) fn(current); });
  };
  return {
    fx: {
      gather: (rx, ry, emblemSize) => dispatch(i => i.gather(rx, ry, emblemSize)),
      burst: (rx, ry, count, emerald) => dispatch(i => i.burst(rx, ry, count, emerald)),
      confetti: () => dispatch(i => i.confetti()),
      stepPulse: ratio => dispatch(i => i.stepPulse(ratio)),
    },
    bind(impl) {
      current = impl;
      if (impl && queued.length > 0) {
        const pending = queued;
        queued = [];
        for (const run of pending) run();
      }
    },
  };
}

export function DesktopTourStageCanvas(props: {
  active: () => boolean;
  showRibbons?: () => boolean;
  bindFx?: (impl: DesktopTourStageFx | null) => void;
}) {
  const clock = createAnimationClock(props.active);
  const particles: StageParticle[] = [];
  const waves: Shockwave[] = [];
  let lastSize = { width: 680, height: 588 };
  let seeded = false;
  let lastTick = 0;
  let gatherBurstTimer: ReturnType<typeof setTimeout> | undefined;

  const clearGatherTimer = () => {
    if (gatherBurstTimer !== undefined) {
      clearTimeout(gatherBurstTimer);
      gatherBurstTimer = undefined;
    }
  };
  cleanup(clearGatherTimer);

  const seedAmbient = (w: number, h: number) => {
    for (let i = particles.length - 1; i >= 0; i--) {
      if (particles[i]!.kind === 'ambient') particles.splice(i, 1);
    }
    for (let i = 0; i < 22; i++) {
      const x = Math.random() * w;
      const y = Math.random() * h;
      particles.push({
        kind: 'ambient',
        x,
        y,
        px: x,
        py: y,
        tx: x,
        ty: y,
        vx: (Math.random() - 0.5) * 0.22,
        vy: -0.10 - Math.random() * 0.20,
        r: 0.9 + Math.random() * 1.25,
        len: 4,
        rot: Math.random() * Math.PI * 2,
        vrot: 0.01,
        age: Math.random() * 200,
        life: 99999,
        delay: 0,
        colorIndex: i % 6,
        shape: 'dot',
      });
    }
    seeded = true;
  };

  const impl: DesktopTourStageFx = {
    gather(rx = 0.5, ry = 0.40, emblemSize = 92) {
      if (reduceMotion()) return;
      clearGatherTimer();
      const { width: w, height: h } = lastSize;
      const cx = w * rx;
      const cy = h * ry;
      const scale = (emblemSize * 0.70) / 100;
      const count = 96;
      for (let i = 0; i < count; i++) {
        const pt = GCODE_CONTOUR_FLAT[Math.floor((i / count) * GCODE_CONTOUR_FLAT.length)]!;
        const tx = cx + (pt[0] - 50) * scale;
        const ty = cy + (pt[1] - 50) * scale;
        const angle = (i / count) * Math.PI * 2 + (Math.random() - 0.5) * 0.4;
        const dist = 120 + Math.random() * 110;
        const sx = cx + Math.cos(angle) * dist;
        const sy = cy + Math.sin(angle) * dist;
        particles.push({
          kind: 'gather',
          x: sx,
          y: sy,
          px: sx,
          py: sy,
          tx,
          ty,
          vx: 0,
          vy: 0,
          r: 1.0 + Math.random() * 0.9,
          len: 6,
          rot: angle,
          vrot: 0,
          age: 0,
          life: 72 + Math.floor(Math.random() * 18),
          delay: Math.floor(Math.random() * 14),
          colorIndex: i % 6,
          shape: 'dot',
        });
      }
      gatherBurstTimer = setTimeout(() => {
        if (!untracked(props.active) || reduceMotion()) return;
        impl.burst(rx, ry, 28);
      }, 820);
    },
    burst(rx = 0.5, ry = 0.38, count = 54, emerald = false) {
      if (reduceMotion()) return;
      const { width: w, height: h } = lastSize;
      const cx = w * rx;
      const cy = h * ry;
      waves.push({
        x: cx,
        y: cy,
        radius: 16,
        maxRadius: Math.min(w, h) * 0.34,
        alpha: 0.52,
        color: emerald ? '#34d399' : '#38bdf8',
      });
      for (let i = 0; i < count; i++) {
        const angle = Math.random() * Math.PI * 2;
        const speed = 2.4 + Math.random() * 5.2;
        particles.push({
          kind: 'burst',
          x: cx,
          y: cy,
          px: cx,
          py: cy,
          tx: cx,
          ty: cy,
          vx: Math.cos(angle) * speed,
          vy: Math.sin(angle) * speed,
          r: 1.4 + Math.random() * 1.5,
          len: 8 + Math.random() * 8,
          rot: angle,
          vrot: (Math.random() - 0.5) * 0.14,
          age: 0,
          life: 44 + Math.floor(Math.random() * 32),
          delay: Math.floor(Math.random() * 4),
          colorIndex: i % 6,
          emerald,
          shape: i % 4 === 0 ? 'ring' : i % 2 === 0 ? 'streak' : 'dot',
        });
      }
    },
    confetti() {
      if (reduceMotion()) return;
      const { width: w, height: h } = lastSize;
      for (const side of [0, 1]) {
        for (let i = 0; i < 58; i++) {
          const deg = 48 + Math.random() * 32;
          const rad = (deg * Math.PI) / 180;
          const speed = 8.5 + Math.random() * 7.5;
          const sx = side === 0 ? 6 : w - 6;
          const sy = h - 24;
          particles.push({
            kind: 'confetti',
            x: sx,
            y: sy,
            px: sx,
            py: sy,
            tx: sx,
            ty: sy,
            vx: (side === 0 ? 1 : -1) * Math.cos(rad) * speed,
            vy: -Math.sin(rad) * speed,
            r: 1.8 + Math.random() * 1.6,
            len: 9 + Math.random() * 8,
            rot: Math.random() * Math.PI * 2,
            vrot: (Math.random() - 0.5) * 0.24,
            age: 0,
            life: 102 + Math.floor(Math.random() * 44),
            delay: Math.floor(Math.random() * 14),
            colorIndex: i % 6,
            shape: i % 2 === 0 ? 'streak' : i % 4 === 1 ? 'ring' : 'dot',
          });
        }
      }
    },
    stepPulse(stepRatio: number) {
      if (reduceMotion()) return;
      const { width: w } = lastSize;
      waves.push({
        x: w * Math.max(0.1, Math.min(0.9, stepRatio)),
        y: 34,
        radius: 8,
        maxRadius: 210,
        alpha: 0.34,
        color: '#38bdf8',
      });
    },
  };

  props.bindFx?.(impl);
  cleanup(() => props.bindFx?.(null));

  return (
    <Canvas
      accessible={false}
      style={{
        position: 'absolute',
        top: 0,
        left: 0,
        right: 0,
        bottom: 0,
        pointerEvents: 'none',
      }}
      draw={(cx, { width: w, height: h }) => {
        if (w <= 0 || h <= 0) return;
        const elapsed = clock.elapsed();
        const tp = desktopTourPalette();
        const dark = tp.dark;
        const reduced = reduceMotion();

        if (!seeded || Math.abs(lastSize.width - w) > 80 || Math.abs(lastSize.height - h) > 80) {
          lastSize = { width: w, height: h };
          seedAmbient(w, h);
        } else {
          lastSize = { width: w, height: h };
        }

        const dtScale = reduced ? 0 : Math.min(2.2, Math.max(0.25, (elapsed - lastTick) / 16.67 || 1));
        lastTick = elapsed;
        const sec = elapsed / 1000;

        cx.clearRect(0, 0, w, h);

        // 1. Drifting Liquid Glass Aurora Orbs (crafted to refract gently through NSGlassEffectView cards)
        const orb1x = w * (0.24 + Math.sin(sec * 0.30) * 0.07);
        const orb1y = h * (0.16 + Math.cos(sec * 0.24) * 0.05);
        const orb1r = Math.max(w, h) * 0.48;
        const g1 = cx.createRadialGradient(orb1x, orb1y, 0, orb1x, orb1y, orb1r);
        g1.addColorStop(0, dark ? 'rgba(56, 189, 248, 0.22)' : 'rgba(14, 165, 233, 0.16)');
        g1.addColorStop(0.5, dark ? 'rgba(129, 140, 248, 0.09)' : 'rgba(99, 102, 241, 0.07)');
        g1.addColorStop(1, 'rgba(56, 189, 248, 0)');
        cx.fillStyle = g1;
        cx.fillRect(0, 0, w, h);

        const orb2x = w * (0.78 + Math.cos(sec * 0.26) * 0.08);
        const orb2y = h * (0.76 + Math.sin(sec * 0.21) * 0.06);
        const orb2r = Math.max(w, h) * 0.46;
        const g2 = cx.createRadialGradient(orb2x, orb2y, 0, orb2x, orb2y, orb2r);
        g2.addColorStop(0, dark ? 'rgba(192, 132, 252, 0.18)' : 'rgba(168, 85, 247, 0.12)');
        g2.addColorStop(0.52, dark ? 'rgba(34, 225, 201, 0.07)' : 'rgba(13, 148, 136, 0.05)');
        g2.addColorStop(1, 'rgba(192, 132, 252, 0)');
        cx.fillStyle = g2;
        cx.fillRect(0, 0, w, h);

        // 2. Flowing Optical Fiber Silk Ribbons
        if (props.showRibbons?.() !== false) {
          const swayA = Math.sin(sec * 0.50) * 20;
          const swayB = Math.cos(sec * 0.40) * 18;
          const ribGradA = cx.createLinearGradient(0, 0, w, 0);
          ribGradA.addColorStop(0, 'rgba(56, 189, 248, 0)');
          ribGradA.addColorStop(0.28, dark ? 'rgba(56, 189, 248, 0.28)' : 'rgba(2, 132, 199, 0.18)');
          ribGradA.addColorStop(0.68, dark ? 'rgba(129, 140, 248, 0.24)' : 'rgba(79, 70, 229, 0.16)');
          ribGradA.addColorStop(1, 'rgba(192, 132, 252, 0)');

          cx.save();
          cx.beginPath();
          cx.moveTo(-20, h * 0.25 + swayA * 0.4);
          cx.bezierCurveTo(
            w * 0.28,
            h * 0.12 - swayA,
            w * 0.66,
            h * 0.40 + swayA,
            w + 20,
            h * 0.22 - swayA * 0.4,
          );
          cx.strokeStyle = ribGradA;
          cx.lineWidth = 1.25;
          cx.stroke();

          // Soft halo ribbon shadow
          cx.lineWidth = 6;
          cx.globalAlpha = dark ? 0.12 : 0.08;
          cx.stroke();
          cx.restore();

          // Fiber bead gliding along ribbon A
          if (!reduced) {
            const pNorm = (sec * 0.13) % 1;
            const [bx, by] = cubicPoint(
              pNorm,
              -20,
              h * 0.25 + swayA * 0.4,
              w * 0.28,
              h * 0.12 - swayA,
              w * 0.66,
              h * 0.40 + swayA,
              w + 20,
              h * 0.22 - swayA * 0.4,
            );
            const fade = Math.sin(pNorm * Math.PI);
            cx.save();
            cx.globalAlpha = fade * (dark ? 0.78 : 0.56);
            cx.fillStyle = tp.cyanSoft;
            cx.beginPath();
            cx.arc(bx, by, 2.2, 0, Math.PI * 2);
            cx.fill();
            cx.globalAlpha = fade * 0.22;
            cx.beginPath();
            cx.arc(bx, by, 6.5, 0, Math.PI * 2);
            cx.fill();
            cx.restore();
          }

          const ribGradB = cx.createLinearGradient(0, h, w, 0);
          ribGradB.addColorStop(0, 'rgba(129, 140, 248, 0)');
          ribGradB.addColorStop(0.45, dark ? 'rgba(255, 255, 255, 0.18)' : 'rgba(99, 102, 241, 0.15)');
          ribGradB.addColorStop(0.75, dark ? 'rgba(34, 225, 201, 0.20)' : 'rgba(13, 148, 136, 0.14)');
          ribGradB.addColorStop(1, 'rgba(56, 189, 248, 0)');
          cx.save();
          cx.beginPath();
          cx.moveTo(-20, h * 0.78 - swayB * 0.5);
          cx.bezierCurveTo(
            w * 0.34,
            h * 0.87 + swayB,
            w * 0.68,
            h * 0.66 - swayB,
            w + 20,
            h * 0.75 + swayB * 0.5,
          );
          cx.strokeStyle = ribGradB;
          cx.lineWidth = 1.1;
          cx.stroke();
          cx.restore();
        }

        // 3. Expanding Aurora Shockwaves
        for (let i = waves.length - 1; i >= 0; i--) {
          const wave = waves[i]!;
          wave.radius += (wave.maxRadius - wave.radius) * 0.08 * dtScale;
          wave.alpha *= Math.pow(0.92, dtScale);
          if (wave.alpha < 0.015) {
            waves.splice(i, 1);
            continue;
          }
          cx.save();
          cx.beginPath();
          cx.arc(wave.x, wave.y, wave.radius, 0, Math.PI * 2);
          cx.strokeStyle = wave.color;
          cx.globalAlpha = wave.alpha * (dark ? 0.85 : 0.6);
          cx.lineWidth = 1.6;
          cx.stroke();
          cx.restore();
        }

        // 4. Particles (Ambient Stardust + Gather + Burst + Confetti)
        const colors = tp.fxColors;
        for (let i = particles.length - 1; i >= 0; i--) {
          const pt = particles[i]!;
          if (pt.delay > 0) {
            pt.delay -= dtScale;
            continue;
          }
          pt.px = pt.x;
          pt.py = pt.y;
          pt.age += dtScale;

          if (pt.kind === 'ambient') {
            pt.x += pt.vx * dtScale;
            pt.y += pt.vy * dtScale;
            if (pt.y < -12) {
              pt.y = h + 10;
              pt.x = Math.random() * w;
            }
            if (pt.x < -12) pt.x = w + 10;
            if (pt.x > w + 12) pt.x = -10;
            const twinkle = 0.24 + 0.36 * (0.5 + 0.5 * Math.sin(sec * 1.8 + pt.age * 0.07));
            cx.save();
            cx.globalAlpha = twinkle * (dark ? 0.72 : 0.45);
            cx.fillStyle = colors[pt.colorIndex % colors.length]!;
            cx.beginPath();
            cx.arc(pt.x, pt.y, pt.r, 0, Math.PI * 2);
            cx.fill();
            cx.restore();
            continue;
          }

          if (pt.age >= pt.life) {
            particles.splice(i, 1);
            continue;
          }

          const progress = pt.age / pt.life;
          let alpha = 1 - progress;

          if (pt.kind === 'gather') {
            const easeStep = 1 - Math.pow(1 - 0.092, dtScale);
            pt.x += (pt.tx - pt.x) * easeStep;
            pt.y += (pt.ty - pt.y) * easeStep;
            alpha = progress < 0.14 ? progress / 0.14 : progress > 0.72 ? (1 - progress) / 0.28 : 1;
          } else if (pt.kind === 'burst') {
            pt.vx *= Math.pow(0.945, dtScale);
            pt.vy = pt.vy * Math.pow(0.945, dtScale) + 0.025 * dtScale;
            pt.x += pt.vx * dtScale;
            pt.y += pt.vy * dtScale;
            pt.rot += pt.vrot * dtScale;
          } else if (pt.kind === 'confetti') {
            pt.vx *= Math.pow(0.985, dtScale);
            pt.vy = pt.vy * Math.pow(0.985, dtScale) + 0.20 * dtScale;
            pt.x += pt.vx * dtScale;
            pt.y += pt.vy * dtScale;
            pt.rot += pt.vrot * dtScale;
          }

          const fillColor = pt.emerald
            ? (pt.colorIndex % 2 === 0 ? tp.emerald : tp.emeraldSoft)
            : colors[pt.colorIndex % colors.length]!;

          cx.save();
          const peakAlpha = pt.kind === 'confetti' ? (dark ? 0.72 : 0.56) : (dark ? 0.86 : 0.66);
          cx.globalAlpha = Math.max(0, Math.min(1, alpha * peakAlpha));
          if (pt.kind === 'gather') {
            const sdx = pt.x - pt.px;
            const sdy = pt.y - pt.py;
            if (sdx * sdx + sdy * sdy > 1.8) {
              cx.strokeStyle = fillColor;
              cx.lineWidth = Math.max(1.0, pt.r * 0.9);
              cx.lineCap = 'round';
              cx.globalAlpha = Math.max(0, Math.min(1, alpha * peakAlpha * 0.55));
              cx.beginPath();
              cx.moveTo(pt.px, pt.py);
              cx.lineTo(pt.x, pt.y);
              cx.stroke();
            }
            cx.globalAlpha = Math.max(0, Math.min(1, alpha * peakAlpha));
            cx.fillStyle = fillColor;
            cx.beginPath();
            cx.arc(pt.x, pt.y, pt.r, 0, Math.PI * 2);
            cx.fill();
          } else if (pt.shape === 'ring') {
            cx.strokeStyle = fillColor;
            cx.lineWidth = 1.25;
            cx.beginPath();
            cx.arc(pt.x, pt.y, pt.r + 1.1, 0, Math.PI * 2);
            cx.stroke();
          } else if (pt.shape === 'streak') {
            cx.translate(pt.x, pt.y);
            cx.rotate(pt.rot);
            cx.strokeStyle = fillColor;
            cx.lineWidth = 1.65;
            cx.lineCap = 'round';
            cx.beginPath();
            cx.moveTo(-pt.len * 0.42, 0);
            cx.lineTo(pt.len * 0.42, 0);
            cx.stroke();
          } else {
            cx.fillStyle = fillColor;
            cx.beginPath();
            cx.arc(pt.x, pt.y, pt.r, 0, Math.PI * 2);
            cx.fill();
          }
          cx.restore();
        }
      }}
    />
  );
}

// ============================================================================
// 2. DesktopTourEmblem — Liquid Glass Orb, Dual 3D Orbits & Aurora Contour Trace
// ============================================================================

const EMBLEM_ASSEMBLE_COLORS = ['#38bdf8', '#7dd3fc', '#a5b4fc', '#e0f2fe', '#ffffff'] as const;

interface EmblemGatherDot {
  x: number;
  y: number;
  px: number;
  py: number;
  tx: number;
  ty: number;
  r: number;
  delayMs: number;
  lifeMs: number;
  colorIndex: number;
}

interface EmblemBurstDot {
  x: number;
  y: number;
  vx: number;
  vy: number;
  r: number;
  lifeMs: number;
  colorIndex: number;
}

export function DesktopTourEmblem(props: {
  size?: number;
  orbit?: boolean;
  pulse?: boolean;
  assemble?: boolean;
  emeraldReady?: boolean;
  active?: () => boolean;
}) {
  const size = props.size ?? 92;
  const logoSize = Math.round(size * 0.70);
  const canvasW = Math.round(size * 1.96);
  const layoutH = Math.round(size * 1.54);
  // Concentric self-contained canvas (never relies on negative-offset overflow) so assemble stardust & lens share exact (w/2, h/2).
  const boxW = props.assemble ? Math.max(canvasW, 360) : canvasW;
  // The rotating major axis and its beads need the same clearance vertically as horizontally.
  const canvasH = props.orbit ? canvasW : layoutH;
  const boxH = props.assemble ? Math.max(canvasH, 224) : canvasH;
  const vTrim = (boxH - layoutH) / 2;
  const isActive = () => props.active?.() ?? true;
  const clock = createAnimationClock(isActive);

  // Build refined concentric stardust assembly locked strictly around (boxW/2, boxH/2)
  const gatherDots: EmblemGatherDot[] = [];
  const burstDots: EmblemBurstDot[] = [];
  let lastDrawElapsed = 0;
  let burstSpawned = false;

  if (props.assemble && !reduceMotion()) {
    const midX = boxW / 2;
    const midY = boxH / 2;
    const scale = logoSize / 100;
    const count = 84;
    for (let i = 0; i < count; i++) {
      const pt = GCODE_CONTOUR_FLAT[Math.floor((i / count) * GCODE_CONTOUR_FLAT.length)]!;
      const tx = midX + (pt[0] - 50) * scale;
      const ty = midY + (pt[1] - 50) * scale;
      // Symmetric elliptical halo strictly inside boxW x boxH so convergence is calm, centered, and unclipped
      const angle = (i / count) * Math.PI * 2 + (Math.random() - 0.5) * 0.22;
      const ring = 0.62 + Math.random() * 0.34;
      const sx = midX + Math.cos(angle) * (midX - 16) * ring;
      const sy = midY + Math.sin(angle) * (midY - 12) * ring;
      gatherDots.push({
        x: sx,
        y: sy,
        px: sx,
        py: sy,
        tx,
        ty,
        r: 0.95 + Math.random() * 0.6,
        delayMs: (i % 14) * 14,
        lifeMs: 840 + Math.random() * 140,
        colorIndex: i % EMBLEM_ASSEMBLE_COLORS.length,
      });
    }
  }

  // Guaranteed-visible spring ignition state (never gets stuck at opacity 0)
  const ignited = signal(!props.assemble || reduceMotion());
  let igniteTimer: ReturnType<typeof setTimeout> | undefined;
  if (props.assemble && !reduceMotion()) {
    igniteTimer = setTimeout(() => {
      igniteTimer = undefined;
      ignited.set(true);
    }, 780);
  }
  cleanup(() => {
    if (igniteTimer !== undefined) {
      clearTimeout(igniteTimer);
      igniteTimer = undefined;
    }
  });

  return (
    <View
      style={{
        width: boxW,
        height: boxH,
        ...(vTrim > 0 ? { marginTop: -vTrim, marginBottom: -vTrim } : {}),
        alignItems: 'center',
        justifyContent: 'center',
        position: 'relative',
        flexShrink: 0,
      }}
    >
      {/* Concentric gather stardust, orbit rings, traveling photon beads, ripples & contour trace */}
      <Canvas
        accessible={false}
        style={{
          position: 'absolute',
          top: 0,
          left: 0,
          width: boxW,
          height: boxH,
          pointerEvents: 'none',
        }}
        draw={(cx, { width: w, height: h }) => {
          const elapsed = clock.elapsed();
          const dtMs = Math.min(48, Math.max(0, elapsed - lastDrawElapsed));
          lastDrawElapsed = elapsed;
          const dtScale = dtMs > 0 ? dtMs / 16.67 : 0;
          const sec = elapsed / 1000;
          const tp = desktopTourPalette();
          const reduced = reduceMotion();
          const midX = w / 2;
          const midY = h / 2;

          cx.clearRect(0, 0, w, h);

          // 0. Calm, symmetric concentric stardust convergence (zero overshoot, fine optical trails)
          if (props.assemble && !reduced && gatherDots.length > 0 && elapsed < 1260) {
            const easeStep = dtScale > 0 ? 1 - Math.pow(1 - 0.088, dtScale) : 0;
            for (const dot of gatherDots) {
              const local = elapsed - dot.delayMs;
              if (local <= 0 || local >= dot.lifeMs) continue;
              if (easeStep > 0) {
                dot.px = dot.x;
                dot.py = dot.y;
                dot.x += (dot.tx - dot.x) * easeStep;
                dot.y += (dot.ty - dot.y) * easeStep;
              }
              const p = local / dot.lifeMs;
              const alpha = p < 0.16 ? p / 0.16 : p > 0.66 ? (1 - p) / 0.34 : 1;
              const color = tp.dark
                ? EMBLEM_ASSEMBLE_COLORS[dot.colorIndex]!
                : tp.fxColors[dot.colorIndex % tp.fxColors.length]!;
              const dx = dot.x - dot.px;
              const dy = dot.y - dot.py;
              cx.save();
              if (dx * dx + dy * dy > 1.4) {
                cx.strokeStyle = color;
                cx.lineWidth = 0.9;
                cx.lineCap = 'round';
                cx.globalAlpha = alpha * (tp.dark ? 0.30 : 0.24);
                cx.beginPath();
                cx.moveTo(dot.px, dot.py);
                cx.lineTo(dot.x, dot.y);
                cx.stroke();
              }
              cx.fillStyle = color;
              cx.globalAlpha = alpha * (tp.dark ? 0.85 : 0.65);
              cx.beginPath();
              cx.arc(dot.x, dot.y, dot.r, 0, Math.PI * 2);
              cx.fill();
              cx.restore();
            }
          }

          // Concentric soft micro-sparkle shimmer at ignition (780ms) — fine dots only, never harsh sticks
          if (props.assemble && !reduced && elapsed >= 780) {
            if (!burstSpawned) {
              burstSpawned = true;
              for (let i = 0; i < 18; i++) {
                const a = (i / 18) * Math.PI * 2 + (Math.random() - 0.5) * 0.16;
                const spd = 1.1 + Math.random() * 1.4;
                burstDots.push({
                  x: midX + Math.cos(a) * (size * 0.38),
                  y: midY + Math.sin(a) * (size * 0.38),
                  vx: Math.cos(a) * spd,
                  vy: Math.sin(a) * spd,
                  r: 0.9 + Math.random() * 0.65,
                  lifeMs: 540 + Math.random() * 200,
                  colorIndex: i % EMBLEM_ASSEMBLE_COLORS.length,
                });
              }
            }
            const sinceBurst = elapsed - 780;
            if (sinceBurst < 820) {
              for (const b of burstDots) {
                if (sinceBurst >= b.lifeMs) continue;
                if (dtScale > 0) {
                  b.x += b.vx * dtScale;
                  b.y += b.vy * dtScale;
                  b.vx *= Math.pow(0.93, dtScale);
                  b.vy *= Math.pow(0.93, dtScale);
                }
                const alpha = Math.max(0, 1 - sinceBurst / b.lifeMs);
                const color = tp.dark
                  ? EMBLEM_ASSEMBLE_COLORS[b.colorIndex]!
                  : tp.fxColors[b.colorIndex % tp.fxColors.length]!;
                cx.save();
                cx.globalAlpha = alpha * (tp.dark ? 0.72 : 0.56);
                cx.fillStyle = color;
                cx.beginPath();
                cx.arc(b.x, b.y, b.r, 0, Math.PI * 2);
                cx.fill();
                cx.restore();
              }
            }
          }

          // Soft luminous halo behind glass lens
          const haloR = size * 0.82;
          const halo = cx.createRadialGradient(midX, midY, size * 0.14, midX, midY, haloR);
          if (props.emeraldReady) {
            halo.addColorStop(0, tp.dark ? 'rgba(52, 211, 153, 0.32)' : 'rgba(16, 185, 129, 0.22)');
            halo.addColorStop(0.55, tp.dark ? 'rgba(56, 189, 248, 0.10)' : 'rgba(14, 165, 233, 0.08)');
            halo.addColorStop(1, 'rgba(52, 211, 153, 0)');
          } else {
            halo.addColorStop(0, tp.dark ? 'rgba(56, 189, 248, 0.26)' : 'rgba(14, 165, 233, 0.16)');
            halo.addColorStop(0.48, tp.dark ? 'rgba(129, 140, 248, 0.12)' : 'rgba(99, 102, 241, 0.08)');
            halo.addColorStop(1, 'rgba(56, 189, 248, 0)');
          }
          cx.fillStyle = halo;
          cx.fillRect(0, 0, w, h);

          // Orbit reveal alpha (ramps in right as contour completes during assemble)
          const orbitReveal = props.assemble && !reduced
            ? Math.max(0, Math.min(1, (elapsed - 720) / 520))
            : 1;

          // Dual tilted 3D elliptical orbits + dashed inner track + traveling optical beads
          if (props.orbit && orbitReveal > 0.01) {
            const rx = size * 0.88;
            const ry = size * 0.42;

            // Inner dashed tracking circle
            cx.save();
            cx.translate(midX, midY);
            cx.rotate(-sec * 0.18);
            cx.globalAlpha = orbitReveal * (tp.dark ? 0.16 : 0.18);
            cx.setLineDash([3, 6]);
            cx.strokeStyle = tp.dark ? '#FFFFFF' : tp.indigo;
            cx.lineWidth = 1;
            cx.beginPath();
            cx.arc(0, 0, size * 0.68, 0, Math.PI * 2);
            cx.stroke();
            cx.restore();

            // Orbit 1
            const tilt1 = -0.32 + sec * 0.34;
            cx.save();
            cx.translate(midX, midY);
            cx.rotate(tilt1);
            cx.globalAlpha = orbitReveal;
            const grad1 = cx.createLinearGradient(-rx, -ry, rx, ry);
            grad1.addColorStop(0, tp.cyan);
            grad1.addColorStop(0.5, tp.dark ? 'rgba(129, 140, 248, 0.22)' : 'rgba(99, 102, 241, 0.20)');
            grad1.addColorStop(1, tp.pink);
            cx.strokeStyle = grad1;
            cx.lineWidth = 1.3;
            cx.beginPath();
            cx.ellipse(0, 0, rx, ry, 0, 0, Math.PI * 2);
            cx.stroke();

            if (!reduced) {
              // Traveling photon bead 1 + fading tail
              for (let k = 5; k >= 0; k--) {
                const a = sec * 1.45 - k * 0.09;
                const px = Math.cos(a) * rx;
                const py = Math.sin(a) * ry;
                cx.fillStyle = tp.cyanSoft;
                cx.globalAlpha = orbitReveal * (k === 0 ? 0.96 : (0.36 * (6 - k)) / 6);
                cx.beginPath();
                cx.arc(px, py, k === 0 ? 3.2 : 2.1, 0, Math.PI * 2);
                cx.fill();
              }
            }
            cx.restore();

            // Orbit 2 (counter-rotating tilted ring)
            const tilt2 = 0.86 - sec * 0.25;
            cx.save();
            cx.translate(midX, midY);
            cx.rotate(tilt2);
            cx.globalAlpha = orbitReveal * 0.85;
            const grad2 = cx.createLinearGradient(rx, -ry, -rx, ry);
            grad2.addColorStop(0, tp.violet);
            grad2.addColorStop(0.5, tp.dark ? 'rgba(56, 189, 248, 0.16)' : 'rgba(14, 165, 233, 0.16)');
            grad2.addColorStop(1, tp.aqua);
            cx.strokeStyle = grad2;
            cx.lineWidth = 1.1;
            cx.beginPath();
            cx.ellipse(0, 0, rx, ry, 0, 0, Math.PI * 2);
            cx.stroke();

            if (!reduced) {
              const a2 = -sec * 1.1 + 1.8;
              const px2 = Math.cos(a2) * rx;
              const py2 = Math.sin(a2) * ry;
              cx.fillStyle = tp.violet;
              cx.globalAlpha = orbitReveal * 0.88;
              cx.beginPath();
              cx.arc(px2, py2, 2.5, 0, Math.PI * 2);
              cx.fill();
            }
            cx.restore();
          }

          // Expanding pulse ripples (Assemble ignition / Awake / runtime Ready)
          if ((props.pulse || props.assemble || props.emeraldReady) && !reduced) {
            const rippleStart = props.assemble ? 780 : 80;
            const period = props.emeraldReady ? 1400 : 2100;
            for (const offset of [0, 360]) {
              const local = elapsed - rippleStart - offset;
              if (local < 0) continue;
              const tNorm = props.assemble && !props.pulse && !props.emeraldReady
                ? Math.min(1, local / 1350)
                : (local % period) / period;
              if (props.assemble && !props.pulse && !props.emeraldReady && local > 1350) continue;
              const ease = 1 - Math.pow(1 - tNorm, 3);
              const rad = size * (0.46 + ease * 0.68);
              const alpha = (1 - tNorm) * 0.44;
              cx.save();
              cx.beginPath();
              cx.arc(midX, midY, rad, 0, Math.PI * 2);
              cx.strokeStyle = props.emeraldReady
                ? tp.emerald
                : offset === 0
                  ? tp.cyanSoft
                  : tp.indigo;
              cx.globalAlpha = alpha;
              cx.lineWidth = 1.15;
              cx.stroke();
              cx.restore();
            }
          }

          // Welcome Aurora Luminous Contour Trace along actual GCode B path (220ms..1260ms)
          if (props.assemble && !reduced && elapsed >= 220 && elapsed <= 1320) {
            const drawProgress = Math.max(0, Math.min(1, (elapsed - 220) / 680));
            const fadeOut = elapsed > 860 ? Math.max(0, 1 - (elapsed - 860) / 420) : 1;
            const s = logoSize / 100;
            const ox = midX - logoSize / 2;
            const oy = midY - logoSize / 2;
            const traceGrad = cx.createLinearGradient(ox, oy, ox + logoSize, oy + logoSize);
            traceGrad.addColorStop(0, tp.aqua);
            traceGrad.addColorStop(0.45, tp.cyan);
            traceGrad.addColorStop(0.78, tp.indigo);
            traceGrad.addColorStop(1, tp.violet);

            cx.save();
            cx.strokeStyle = traceGrad;
            cx.lineCap = 'round';
            cx.lineJoin = 'round';
            cx.globalAlpha = fadeOut * 0.90;

            for (const sub of GCODE_CONTOUR_SUBPATHS) {
              const limit = Math.max(2, Math.floor(sub.length * drawProgress));
              cx.beginPath();
              cx.moveTo(ox + sub[0]![0] * s, oy + sub[0]![1] * s);
              for (let k = 1; k < limit; k++) {
                cx.lineTo(ox + sub[k]![0] * s, oy + sub[k]![1] * s);
              }
              cx.lineWidth = 1.65;
              cx.stroke();
              // Soft bloom
              cx.globalAlpha = fadeOut * 0.22;
              cx.lineWidth = 4.6;
              cx.stroke();
              cx.globalAlpha = fadeOut * 0.90;

              // Bright moving pen tip spark
              if (drawProgress < 0.99 && limit < sub.length) {
                const tip = sub[limit - 1]!;
                cx.fillStyle = '#FFFFFF';
                cx.beginPath();
                cx.arc(ox + tip[0] * s, oy + tip[1] * s, 2.0, 0, Math.PI * 2);
                cx.fill();
              }
            }
            cx.restore();
          }
        }}
      />

      {/* Native macOS 26 Liquid Glass Lens Core holding GCodeMark (always intact after ignition) */}
      <View
        style={{
          width: size,
          height: size,
          borderRadius: size / 2,
          ...(hasMacGlass()
            ? {
                borderWidth: 0,
                backgroundColor: 'transparent',
                glassEffect: 'clear' as const,
                ...(props.emeraldReady ? { glassTintColor: desktopTourPalette().glassTintEmerald } : {}),
                backdropFilter: 'blur(20px) saturate(1.5)',
                boxShadow: desktopTourPalette().dark
                  ? '0 14px 36px rgba(0, 0, 0, 0.34), 0 0 28px rgba(56, 189, 248, 0.14)'
                  : '0 10px 26px rgba(15, 23, 42, 0.10)',
              }
            : {
                borderWidth: 0.75,
                borderColor: props.emeraldReady
                  ? (desktopTourPalette().dark ? 'rgba(52, 211, 153, 0.45)' : 'rgba(5, 150, 105, 0.34)')
                  : (desktopTourPalette().dark ? 'rgba(186, 230, 253, 0.28)' : 'rgba(255, 255, 255, 0.85)'),
                backgroundColor: desktopTourPalette().dark
                  ? 'rgba(18, 24, 38, 0.56)'
                  : 'rgba(255, 255, 255, 0.78)',
                backgroundImage: desktopTourPalette().dark
                  ? 'linear-gradient(145deg, rgba(255, 255, 255, 0.14) 0%, rgba(56, 189, 248, 0.08) 46%, rgba(15, 23, 42, 0.26) 100%)'
                  : 'linear-gradient(145deg, rgba(255, 255, 255, 0.96) 0%, rgba(224, 242, 254, 0.56) 55%, rgba(238, 242, 255, 0.70) 100%)',
                ...(platform.os !== 'android'
                  ? {
                      boxShadow: desktopTourPalette().dark
                        ? '0 14px 36px rgba(0, 0, 0, 0.38)'
                        : '0 10px 26px rgba(15, 23, 42, 0.10)',
                    }
                  : {}),
              }),
          alignItems: 'center',
          justifyContent: 'center',
          position: 'relative',
          opacity: ignited() ? 1 : 0.45,
          transform: [{ scale: ignited() ? 1 : 0.90 }],
          ...(reduceMotion()
            ? {}
            : {
                transitionProperty: 'opacity, transform',
                transitionTimingFunction: 'spring(290, 21)',
              }),
        }}
      >
        <View
          testID="desktop-tour-emblem-logo"
          style={{
            opacity: ignited() ? 1 : 0,
            transform: [{ scale: ignited() ? 1 : 0.72 }],
            ...(reduceMotion()
              ? {}
              : {
                  transitionProperty: 'opacity, transform',
                  transitionTimingFunction: 'spring(280, 20)',
                }),
          }}
        >
          <GCodeMark pixelSize={logoSize} decorative />
        </View>
        <If when={props.emeraldReady === true}>
          <View
            style={{
              position: 'absolute',
              right: 2,
              bottom: 2,
              width: 28,
              height: 28,
              borderRadius: 14,
              backgroundColor: desktopTourPalette().emerald,
              borderWidth: 2,
              borderColor: desktopTourPalette().dark ? '#0B101C' : '#FFFFFF',
              alignItems: 'center',
              justifyContent: 'center',
              ...(platform.os !== 'android' ? { boxShadow: '0 4px 14px rgba(16, 185, 129, 0.45)' } : {}),
            }}
          >
            <Icon name="check" size={14} color="#FFFFFF" />
          </View>
        </If>
      </View>
    </View>
  );
}

// ============================================================================
// 3. DesktopTourRise — Staggered Spring Entrance Wrapper
// ============================================================================

export function DesktopTourRise(props: {
  delay?: number;
  distance?: number;
  style?: ViewStyle;
  children: JSX.Element | JSX.Element[];
}) {
  const dist = props.distance ?? 14;
  const shown = signal(reduceMotion());
  let timer: ReturnType<typeof setTimeout> | undefined;
  if (!reduceMotion()) {
    const wait = Math.max(16, props.delay ?? 0);
    timer = setTimeout(() => {
      timer = undefined;
      shown.set(true);
    }, wait);
  }
  cleanup(() => {
    if (timer !== undefined) {
      clearTimeout(timer);
      timer = undefined;
    }
  });

  return (
    <View
      style={{
        ...props.style,
        opacity: shown() ? 1 : 0,
        transform: shown()
          ? [{ translateY: 0 }, { scale: 1 }]
          : [{ translateY: dist }, { scale: 0.985 }],
        ...(reduceMotion()
          ? {}
          : {
              transitionProperty: 'opacity, transform',
              transitionTimingFunction: 'spring(310, 26)',
            }),
      }}
    >
      {props.children}
    </View>
  );
}

// ============================================================================
// 5. DesktopTourCapabilitiesTheater — Live 3-Act Fiber Optics Theater
// ============================================================================

type TheaterCardState = 'idle' | 'run' | 'done';
interface TheaterFrame {
  act: 0 | 1 | 2;
  captionKey: I18nKey;
  pulse: 'a' | 'b' | 'c' | 'bc';
  cards: readonly [
    { state: TheaterCardState; taskKey: I18nKey },
    { state: TheaterCardState; taskKey: I18nKey },
    { state: TheaterCardState; taskKey: I18nKey },
  ];
}

const THEATER_ACTS: ReadonlyArray<{ act: 0 | 1 | 2; labelKey: I18nKey; startIdx: number }> = [
  { act: 0, labelKey: 'tour.theaterActMessages', startIdx: 0 },
  { act: 1, labelKey: 'tour.theaterActBrowser', startIdx: 2 },
  { act: 2, labelKey: 'tour.theaterActVoice', startIdx: 3 },
];

const THEATER_FRAMES: readonly TheaterFrame[] = [
  {
    act: 0,
    captionKey: 'tour.theaterCaption0',
    pulse: 'b',
    cards: [
      { state: 'done', taskKey: 'tour.connectNodePhoneSub' },
      { state: 'run', taskKey: 'tour.profileDesc' },
      { state: 'idle', taskKey: 'tour.egoLiteDesc' },
    ],
  },
  {
    act: 0,
    captionKey: 'tour.cueDesc',
    pulse: 'a',
    cards: [
      { state: 'done', taskKey: 'tour.cueDesc' },
      { state: 'done', taskKey: 'tour.eficyDesc' },
      { state: 'idle', taskKey: 'tour.egoLiteDesc' },
    ],
  },
  {
    act: 1,
    captionKey: 'tour.theaterCaption2',
    pulse: 'c',
    cards: [
      { state: 'done', taskKey: 'tour.connectNodePhone' },
      { state: 'run', taskKey: 'tour.connectNodeLocal' },
      { state: 'run', taskKey: 'tour.egoLiteDesc' },
    ],
  },
  {
    act: 2,
    captionKey: 'tour.dictationDescription',
    pulse: 'bc',
    cards: [
      { state: 'done', taskKey: 'tour.voiceCardTitle' },
      { state: 'done', taskKey: 'tour.connectNodeLocal' },
      { state: 'run', taskKey: 'tour.voiceCardDesc' },
    ],
  },
];

const THEATER_CARD_SLOTS: ReadonlyArray<{ icon: TourIconName; titleKey: I18nKey }> = [
  { icon: 'chat-4', titleKey: 'tour.theaterActMessages' },
  { icon: 'folder', titleKey: 'tour.connectNodeLocal' },
  { icon: 'compass-3', titleKey: 'tour.theaterActBrowser' },
];

export function DesktopTourCapabilitiesTheater(props: { active: () => boolean }) {
  const frameIdx = signal(0);
  const userPaused = signal(false);
  const shouldTick = () => props.active() && !userPaused() && !reduceMotion() && (isDesktopPlatform() || lifecycle() === 'active');
  const clock = createAnimationClock(shouldTick);

  effect(() => {
    if (!shouldTick()) return;
    const timer = setInterval(() => {
      frameIdx.set((untracked(frameIdx) + 1) % THEATER_FRAMES.length);
    }, 2600);
    return () => clearInterval(timer);
  });

  const frame = () => THEATER_FRAMES[frameIdx() % THEATER_FRAMES.length]!;
  const tp = () => desktopTourPalette();

  return (
    <View
      testID="desktop-tour-capabilities-theater"
      style={{
        ...desktopTourGlassCardStyle({ variant: 'regular', radius: 18 }),
        padding: 12,
        gap: 6,
        overflow: 'hidden',
      }}
    >
      {/* Top Act Switcher + Live Demo Pause Control */}
      <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', gap: 10 }}>
        <Tabs
          orientation="horizontal"
          style={{
            flexDirection: 'row',
            backgroundColor: desktopGlassInsetFill(),
            borderRadius: 999,
            padding: 2,
            gap: 2,
          }}
          indicatorClass="inset-y-[2px]"
          indicatorStyle={{
            borderRadius: 999,
            backgroundColor: desktopGlassActiveFill(),
          }}
        >
          {THEATER_ACTS.map(item => {
            const isSelected = () => frame().act === item.act;
            return (
              <Tab
                selected={isSelected()}
                style={{
                  height: 22,
                  paddingHorizontal: 9,
                  borderRadius: 999,
                  alignItems: 'center',
                  justifyContent: 'center',
                  backgroundColor: 'transparent',
                  ...desktopSpringTransition(),
                }}
                onPress={() => frameIdx.set(item.startIdx)}
              >
                <Text
                  style={{
                    fontSize: 10.5,
                    fontWeight: isSelected() ? '600' : '500',
                    color: isSelected() ? tp().fg : tp().fgMuted,
                  }}
                >
                  {t(item.labelKey)}
                </Text>
              </Tab>
            );
          })}
        </Tabs>

        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 6 }}>
          <View
            style={{
              width: 5,
              height: 5,
              borderRadius: 2.5,
              backgroundColor: userPaused() ? tp().fgSubtle : tp().cyan,
            }}
          />
          <Text style={{ fontSize: 10.5, color: tp().fgSubtle }}>{t('tour.theaterDemo')}</Text>
          <Button
            testID="desktop-tour-theater-pause"
            accessibilityLabel={t(userPaused() ? 'chat.goal.action.resume' : 'chat.goal.action.pause')}
            style={{
              width: 22,
              height: 22,
              borderRadius: 11,
              backgroundColor: desktopGlassInsetFill(),
              alignItems: 'center',
              justifyContent: 'center',
              ...desktopSpringTransition(),
            }}
            hoverStyle={desktopIconSpringHoverStyle(desktopGlassActiveFill())}
            activeStyle={DESKTOP_GLASS_PILL_ACTIVE_STYLE}
            onPress={() => userPaused.set(!userPaused())}
          >
            <Icon name={userPaused() ? 'play' : 'pause'} size={10} color={tp().fgMuted} />
          </Button>
        </View>
      </View>

      {/* GCode Hub Caption Capsule */}
      <View
        style={{
          ...desktopTourGlassCapsuleStyle({ variant: 'clear', tint: tp().glassTintSelected }),
          alignSelf: 'center',
          flexDirection: 'row',
          alignItems: 'center',
          gap: 7,
          paddingHorizontal: 11,
          paddingVertical: 4.5,
        }}
      >
        <GCodeMark pixelSize={13} decorative />
        <Text style={{ fontSize: 11.5, fontWeight: '500', color: tp().fg }}>
          {t(frame().captionKey)}
        </Text>
      </View>

      {/* Animated 3-Way Optical Fiber Conduits */}
      <Canvas
        accessible={false}
        style={{ width: '100%', height: 24, pointerEvents: 'none' }}
        draw={(cx, { width: w, height: h }) => {
          if (w <= 0 || h <= 0) return;
          const sec = clock.elapsed() / 1000;
          const cur = frame();
          const p = tp();
          const mid = w / 2;
          const leftEnd = w * 0.165;
          const rightEnd = w * 0.835;
          const hotA = cur.pulse === 'a';
          const hotB = cur.pulse === 'b' || cur.pulse === 'bc';
          const hotC = cur.pulse === 'c' || cur.pulse === 'bc';

          cx.clearRect(0, 0, w, h);

          const drawWire = (
            x0: number,
            y0: number,
            x1: number,
            y1: number,
            x2: number,
            y2: number,
            x3: number,
            y3: number,
            hot: boolean,
            color: string,
            speed: number,
          ) => {
            cx.save();
            cx.beginPath();
            cx.moveTo(x0, y0);
            cx.bezierCurveTo(x1, y1, x2, y2, x3, y3);
            if (hot) {
              const g = cx.createLinearGradient(mid, 0, x3, h);
              g.addColorStop(0, p.cyan);
              g.addColorStop(0.6, p.indigo);
              g.addColorStop(1, color);
              cx.strokeStyle = g;
              cx.lineWidth = 2;
              cx.stroke();
              cx.globalAlpha = 0.22;
              cx.lineWidth = 6;
              cx.stroke();
            } else {
              cx.strokeStyle = p.dark ? 'rgba(255, 255, 255, 0.12)' : 'rgba(15, 23, 42, 0.12)';
              cx.lineWidth = 1.1;
              cx.stroke();
            }
            cx.restore();

            if (hot && shouldTick()) {
              const tNorm = (sec * speed) % 1;
              const [px, py] = cubicPoint(tNorm, x0, y0, x1, y1, x2, y2, x3, y3);
              cx.save();
              cx.fillStyle = color;
              cx.beginPath();
              cx.arc(px, py, 3.1, 0, Math.PI * 2);
              cx.fill();
              cx.globalAlpha = 0.32;
              cx.beginPath();
              cx.arc(px, py, 7, 0, Math.PI * 2);
              cx.fill();
              cx.restore();
            }
          };

          drawWire(mid - 14, 2, mid - 46, h * 0.56, leftEnd + 36, h * 0.44, leftEnd, h - 2, hotA, p.cyan, 1.05);
          drawWire(mid, 2, mid, h * 0.45, mid, h * 0.65, mid, h - 2, hotB, p.cyanSoft, 1.18);
          drawWire(mid + 14, 2, mid + 46, h * 0.56, rightEnd - 36, h * 0.44, rightEnd, h - 2, hotC, p.violet, 1.02);
        }}
      />

      {/* 3 Live Status Mini-Cards with Running Scan Beam */}
      <View style={{ flexDirection: 'row', gap: 8 }}>
        {[0, 1, 2].map(idx => {
          const card = () => frame().cards[idx]!;
          const slot = THEATER_CARD_SLOTS[idx]!;
          const iconName = (): TourIconName => (idx === 2 && frame().act === 2 ? 'mic' : slot.icon);
          const titleKey = (): I18nKey =>
            idx === 2 && frame().act === 2 ? 'tour.theaterActVoice' : slot.titleKey;
          const isRun = () => card().state === 'run';
          const isDone = () => card().state === 'done';
          const statusLabel = () =>
            isRun()
              ? t('sessions.scheduledTasks.dialog.status.running')
              : isDone()
                ? t('gitView.common.done')
                : t('sessions.scheduledTasks.dialog.status.idle');

          return (
            <View
              style={{
                flex: 1,
                minWidth: 0,
                borderRadius: 11,
                ...(platform.os !== 'android' && platform.os === 'macos' ? { borderCurve: 'continuous' as const } : {}),
                paddingHorizontal: 9,
                paddingVertical: 7,
                gap: 3,
                position: 'relative',
                overflow: 'hidden',
                backgroundColor: isRun()
                  ? (tp().dark ? 'rgba(56, 189, 248, 0.12)' : 'rgba(14, 165, 233, 0.10)')
                  : isDone()
                    ? (tp().dark ? 'rgba(52, 211, 153, 0.08)' : 'rgba(16, 185, 129, 0.08)')
                    : desktopGlassInsetFill(),
                ...(reduceMotion() ? {} : { transform: [{ translateY: isRun() ? -1 : 0 }] }),
                ...desktopSpringTransition(),
              }}
            >
              {/* Animated horizontal scan beam inside Running cards */}
              <If when={isRun() && shouldTick()}>
                <Canvas
                  accessible={false}
                  style={{
                    position: 'absolute',
                    top: 0,
                    left: 0,
                    right: 0,
                    bottom: 0,
                    pointerEvents: 'none',
                  }}
                  draw={(cx, { width: w, height: h }) => {
                    if (w <= 0 || h <= 0) return;
                    const sec = clock.elapsed() / 1000;
                    const xPos = ((sec * 0.72) % 1.4 - 0.2) * w;
                    cx.clearRect(0, 0, w, h);
                    const beam = cx.createLinearGradient(xPos - 36, 0, xPos + 36, 0);
                    beam.addColorStop(0, 'rgba(56, 189, 248, 0)');
                    beam.addColorStop(0.5, tp().dark ? 'rgba(125, 211, 252, 0.18)' : 'rgba(14, 165, 233, 0.14)');
                    beam.addColorStop(1, 'rgba(56, 189, 248, 0)');
                    cx.fillStyle = beam;
                    cx.fillRect(0, 0, w, h);
                  }}
                />
              </If>

              <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', gap: 6 }}>
                <View style={{ flexDirection: 'row', alignItems: 'center', gap: 5, minWidth: 0, flex: 1 }}>
                  <Icon
                    name={iconName()}
                    size={13}
                    color={isRun() ? tp().cyan : isDone() ? tp().emerald : tp().fgMuted}
                  />
                  <Text
                    style={{
                      fontSize: 11.5,
                      fontWeight: '600',
                      color: tp().fg,
                      numberOfLines: 1,
                      textOverflow: 'ellipsis',
                    }}
                  >
                    {t(titleKey())}
                  </Text>
                </View>
                <View style={{ flexDirection: 'row', alignItems: 'center', gap: 3, flexShrink: 0 }}>
                  <If when={isRun()}>
                    <DesktopSpinner size={10} color={tp().cyan} />
                  </If>
                  <If when={isDone()}>
                    <Icon name="check" size={10} color={tp().emerald} />
                  </If>
                  <Text
                    style={{
                      fontSize: 10,
                      fontWeight: '500',
                      color: isRun() ? tp().cyan : isDone() ? tp().emerald : tp().fgSubtle,
                    }}
                  >
                    {statusLabel()}
                  </Text>
                </View>
              </View>
              <Text
                style={{
                  fontSize: 10.5,
                  lineHeight: 14,
                  color: tp().fgMuted,
                  numberOfLines: 1,
                  textOverflow: 'ellipsis',
                }}
              >
                {t(card().taskKey)}
              </Text>
            </View>
          );
        })}
      </View>
    </View>
  );
}

// ============================================================================
// 6. DesktopTourConnectTopology — Multi-Device E2EE Fiber Optics Topology
// ============================================================================

type TopologyNodeId = 'phone' | 'local';

export function DesktopTourConnectTopology(props: {
  active: () => boolean;
  pairedDevice: () => string | null;
  onOpenPairing: () => void;
}) {
  const shouldTick = () => props.active() && !reduceMotion() && (isDesktopPlatform() || lifecycle() === 'active');
  const clock = createAnimationClock(shouldTick);

  const tp = () => desktopTourPalette();

  const nodeW = 152;
  const padX = 14;
  const coreRadius = 28;
  const haloRadius = 46;

  return (
    <View
      testID="desktop-tour-connect-topology"
      style={{
        ...desktopTourGlassCardStyle({ variant: 'regular', radius: 18 }),
        backgroundColor: tp().connectPanel,
        backgroundImage: tp().cardSheen,
        height: 192,
        position: 'relative',
        flexDirection: 'row',
        alignItems: 'center',
        justifyContent: 'space-between',
        paddingHorizontal: padX,
        overflow: 'hidden',
      }}
    >
      {/* Animated Waveguide Fiber Paths + Bidirectional Encrypted Light Packets + Core Rings */}
      <Canvas
        accessible={false}
        style={{
          position: 'absolute',
          top: 0,
          left: 0,
          right: 0,
          bottom: 0,
          pointerEvents: 'none',
        }}
        draw={(cx, { width: w, height: h }) => {
          if (w <= 0 || h <= 0) return;
          const sec = clock.elapsed() / 1000;
          const p = tp();
          const midX = w / 2;
          const midY = h / 2;
          const leftPortX = padX + nodeW;
          const rightPortX = w - padX - nodeW;
          const ports: Record<TopologyNodeId, { x: number; y: number; side: 'left' | 'right' }> = {
            phone: { x: leftPortX, y: midY, side: 'left' },
            local: { x: rightPortX, y: midY, side: 'right' },
          };

          const drawBranch = (node: TopologyNodeId) => {
            const pt = ports[node];
            const c1x = pt.side === 'left' ? pt.x + 42 : pt.x - 42;
            const c2x = pt.side === 'left' ? midX - 54 : midX + 54;
            cx.save();
            cx.beginPath();
            cx.moveTo(pt.x, pt.y);
            cx.bezierCurveTo(c1x, pt.y, c2x, midY, midX, midY);
            const g = cx.createLinearGradient(pt.x, pt.y, midX, midY);
            g.addColorStop(0, p.cyan);
            g.addColorStop(0.55, p.indigo);
            g.addColorStop(1, p.emerald);
            cx.strokeStyle = g;
            cx.lineWidth = 2;
            cx.stroke();
            cx.globalAlpha = 0.22;
            cx.lineWidth = 7.5;
            cx.stroke();
            cx.restore();

            // Endpoint port anchor
            cx.save();
            cx.strokeStyle = p.cyan;
            cx.globalAlpha = 0.42;
            cx.lineWidth = 1.2;
            cx.beginPath();
            cx.arc(pt.x, pt.y, 6.5, 0, Math.PI * 2);
            cx.stroke();
            cx.globalAlpha = 1;
            cx.fillStyle = p.cyanSoft;
            cx.beginPath();
            cx.arc(pt.x, pt.y, 3.5, 0, Math.PI * 2);
            cx.fill();
            cx.restore();
          };

          cx.clearRect(0, 0, w, h);

          const fromId = 'phone', toId = 'local';
          drawBranch(fromId);
          drawBranch(toId);

          // Bidirectional encrypted packets flowing from -> E2EE core -> to and back
          if (shouldTick()) {
            const evalRoute = (a: TopologyNodeId, b: TopologyNodeId, progress: number): [number, number] => {
              const pa = ports[a];
              const pb = ports[b];
              if (progress < 0.5) {
                const tHalf = progress * 2;
                const c1x = pa.side === 'left' ? pa.x + 42 : pa.x - 42;
                const c2x = pa.side === 'left' ? midX - 54 : midX + 54;
                return cubicPoint(tHalf, pa.x, pa.y, c1x, pa.y, c2x, midY, midX, midY);
              }
              const tHalf = (progress - 0.5) * 2;
              const c1x = pb.side === 'left' ? midX - 54 : midX + 54;
              const c2x = pb.side === 'left' ? pb.x + 42 : pb.x - 42;
              return cubicPoint(tHalf, midX, midY, c1x, midY, c2x, pb.y, pb.x, pb.y);
            };

            const drawPacket = (progress: number, color: string, radius: number, reverse: boolean) => {
              const from = reverse ? toId : fromId;
              const to = reverse ? fromId : toId;
              for (let tail = 4; tail >= 0; tail--) {
                const pVal = (progress - tail * 0.018 + 1) % 1;
                const [px, py] = evalRoute(from, to, pVal);
                cx.save();
                cx.fillStyle = color;
                cx.globalAlpha = tail === 0 ? 0.96 : (0.34 * (5 - tail)) / 5;
                cx.beginPath();
                cx.arc(px, py, tail === 0 ? radius : radius * 0.65, 0, Math.PI * 2);
                cx.fill();
                cx.restore();
              }
            };

            drawPacket((sec * 0.56) % 1, p.cyanSoft, 3.6, false);
            drawPacket((sec * 0.42 + 0.38) % 1, p.emeraldSoft, 2.9, true);
          }

          // Central E2EE Core Rotating Dual Halo Rings
          cx.save();
          cx.translate(midX, midY);
          const glow = cx.createRadialGradient(0, 0, 8, 0, 0, 56);
          glow.addColorStop(0, p.dark ? 'rgba(56, 189, 248, 0.28)' : 'rgba(14, 165, 233, 0.18)');
          glow.addColorStop(0.6, p.dark ? 'rgba(52, 211, 153, 0.10)' : 'rgba(16, 185, 129, 0.08)');
          glow.addColorStop(1, 'rgba(56, 189, 248, 0)');
          cx.fillStyle = glow;
          cx.beginPath();
          cx.arc(0, 0, 56, 0, Math.PI * 2);
          cx.fill();

          cx.rotate(sec * 0.45);
          cx.strokeStyle = p.dark ? 'rgba(125, 211, 252, 0.34)' : 'rgba(2, 132, 199, 0.30)';
          cx.lineWidth = 1.2;
          cx.setLineDash([12, 10]);
          cx.beginPath();
          cx.arc(0, 0, 38, 0, Math.PI * 2);
          cx.stroke();

          cx.rotate(-sec * 0.85);
          cx.strokeStyle = p.dark ? 'rgba(52, 211, 153, 0.34)' : 'rgba(5, 150, 105, 0.28)';
          cx.setLineDash([6, 12]);
          cx.beginPath();
          cx.arc(0, 0, haloRadius, 0, Math.PI * 2);
          cx.stroke();
          cx.restore();
        }}
      />

      <View style={{ width: nodeW, gap: 14, zIndex: 2 }}>
        <Button
          testID="desktop-tour-node-phone"
          style={{
            ...desktopTourGlassCardStyle({ selected: true, radius: 13 }),
            minHeight: 54,
            paddingHorizontal: 10,
            paddingVertical: 9,
            flexDirection: 'row',
            alignItems: 'center',
            gap: 8,
            ...desktopSpringTransition(),
          }}
          hoverStyle={desktopTourGlassCardHoverStyle(true)}
          activeStyle={DESKTOP_GLASS_PILL_ACTIVE_STYLE}
          onPress={() => props.onOpenPairing()}
        >
          {/* Mini Phone Bezel */}
          <View
            style={{
              width: 24,
              height: 36,
              borderRadius: 6,
              borderWidth: 1.2,
              borderColor: props.pairedDevice()
                ? tp().emerald
                : (tp().dark ? 'rgba(125, 211, 252, 0.46)' : 'rgba(2, 132, 199, 0.38)'),
              backgroundColor: tp().dark ? 'rgba(15, 23, 42, 0.88)' : 'rgba(240, 249, 255, 0.92)',
              alignItems: 'center',
              justifyContent: 'center',
              position: 'relative',
              flexShrink: 0,
            }}
          >
            <View
              style={{
                position: 'absolute',
                top: 3,
                width: 8,
                height: 2,
                borderRadius: 1,
                backgroundColor: tp().dark ? 'rgba(255, 255, 255, 0.32)' : 'rgba(15, 23, 42, 0.24)',
              }}
            />
            <Icon
              name={props.pairedDevice() ? 'check' : 'scan-2'}
              size={11}
              color={props.pairedDevice() ? tp().emerald : tp().cyan}
            />
          </View>
          <View style={{ flex: 1, minWidth: 0, gap: 2 }}>
            <Text style={{ fontSize: 12, fontWeight: '600', color: tp().fg, numberOfLines: 1, textOverflow: 'ellipsis' }}>
              {props.pairedDevice() ?? t('tour.connectNodePhone')}
            </Text>
            <Text style={{ fontSize: 10.5, color: tp().fgMuted, numberOfLines: 1, textOverflow: 'ellipsis' }}>
              {props.pairedDevice() ? t('tour.connectNodePairedSub') : t('tour.connectNodePhoneSub')}
            </Text>
          </View>
          <Icon name="arrow-right-s" size={14} color={tp().fgSubtle} />
        </Button>
      </View>

      {/* Center E2EE Core Glass Lens */}
      <View style={{ flex: 1, position: 'relative', alignItems: 'center', justifyContent: 'center', alignSelf: 'stretch', zIndex: 2 }}>
        <View
          style={{
            width: coreRadius * 2,
            height: coreRadius * 2,
            borderRadius: coreRadius,
            backgroundColor: tp().connectNode,
            backgroundImage: tp().cardSelectedSheen,
            borderColor: tp().borderStrong,
            borderWidth: 1,
            boxShadow: tp().cardSelectedShadow,
            alignItems: 'center',
            justifyContent: 'center',
          }}
        >
          <GCodeMark pixelSize={28} decorative />
        </View>
        <View
          style={{
            position: 'absolute',
            top: '50%',
            marginTop: haloRadius + 8,
            borderRadius: 999,
            backgroundColor: tp().connectNode,
            backgroundImage: tp().cardSheen,
            borderColor: tp().glassTintEmerald,
            borderWidth: 1,
            boxShadow: tp().cardShadow,
            paddingHorizontal: 10,
            paddingVertical: 4,
            flexDirection: 'row',
            alignItems: 'center',
            gap: 4,
          }}
        >
          <Icon name="shield-check" size={12} color={tp().emerald} />
          <Text style={{ fontSize: 11, fontWeight: '600', color: tp().emerald }}>
            {t('tour.connectTunnelLabel')}
          </Text>
        </View>
      </View>

      <View style={{ width: nodeW, gap: 14, zIndex: 2 }}>
        <View
          testID="desktop-tour-node-local"
          style={{
            ...desktopTourGlassCardStyle({ selected: true, radius: 13 }),
            minHeight: 54,
            paddingHorizontal: 10,
            paddingVertical: 9,
            flexDirection: 'row',
            alignItems: 'center',
            gap: 8,
            ...desktopSpringTransition(),
          }}
        >
          <View
            style={{
              width: 30,
              height: 30,
              borderRadius: 9,
              backgroundColor: tp().dark ? 'rgba(56, 189, 248, 0.16)' : 'rgba(14, 165, 233, 0.12)',
              alignItems: 'center',
              justifyContent: 'center',
              flexShrink: 0,
            }}
          >
            <Icon name="computer" size={15} color={tp().cyan} />
          </View>
          <View style={{ flex: 1, minWidth: 0, gap: 2 }}>
            <Text style={{ fontSize: 12, fontWeight: '600', color: tp().fg, numberOfLines: 1, textOverflow: 'ellipsis' }}>
              {t('tour.connectNodeLocal')}
            </Text>
            <Text style={{ fontSize: 10.5, color: tp().fgMuted, numberOfLines: 1, textOverflow: 'ellipsis' }}>
              Host · LAN / Relay
            </Text>
          </View>
        </View>
      </View>
    </View>
  );
}

/** Shared Liquid Glass primary pill CTA button with tactile spring hover & press. */
export function DesktopTourPrimaryCta(props: {
  testID?: string;
  label: string;
  icon?: TourIconName;
  trailingIcon?: TourIconName;
  large?: boolean;
  busy?: boolean;
  disabled?: boolean;
  onPress: () => void;
}) {
  const tp = () => desktopTourPalette();
  const isDisabled = () => Boolean(props.disabled || props.busy);
  return (
    <Button
      testID={props.testID}
      disabled={isDisabled()}
      style={{
        height: props.large ? 38 : 32,
        minWidth: props.large ? 124 : 80,
        paddingHorizontal: props.large ? 22 : 16,
        borderRadius: 999,
        backgroundColor: tp().ctaBg,
        flexDirection: 'row',
        alignItems: 'center',
        justifyContent: 'center',
        gap: 6,
        flexShrink: 0,
        opacity: isDisabled() ? 0.56 : 1,
        ...(platform.os !== 'android'
          ? {
              boxShadow: tp().dark
                ? '0 6px 20px rgba(56, 189, 248, 0.18), 0 2px 6px rgba(0, 0, 0, 0.24)'
                : '0 6px 18px rgba(15, 23, 42, 0.16), 0 2px 5px rgba(15, 23, 42, 0.08)',
            }
          : {}),
        ...desktopSpringTransition(),
      }}
      hoverStyle={
        isDisabled()
          ? undefined
          : {
              backgroundColor: tp().ctaHoverBg,
            }
      }
      activeStyle={isDisabled() ? undefined : DESKTOP_GLASS_PILL_ACTIVE_STYLE}
      onPress={props.onPress}
    >
      <If when={props.busy === true}>
        <DesktopSpinner size={12} color={tp().ctaFg} />
      </If>
      <If when={!props.busy && Boolean(props.icon)}>
        <Icon name={props.icon!} size={props.large ? 15 : 13} color={tp().ctaFg} />
      </If>
      <Text
        style={{
          fontSize: props.large ? 13.5 : 12.5,
          fontWeight: '600',
          color: tp().ctaFg,
          flexShrink: 0,
        }}
      >
        {props.label}
      </Text>
      <If when={!props.busy && Boolean(props.trailingIcon)}>
        <Icon name={props.trailingIcon!} size={props.large ? 15 : 13} color={tp().ctaFg} />
      </If>
    </Button>
  );
}

/** Shared Liquid Glass secondary / ghost pill button for tour navigation & actions. */
export function DesktopTourGhostCta(props: {
  testID?: string;
  label: string;
  icon?: TourIconName;
  bordered?: boolean;
  disabled?: boolean;
  onPress: () => void;
}) {
  const tp = () => desktopTourPalette();
  return (
    <Button
      testID={props.testID}
      disabled={props.disabled}
      style={{
        ...(props.bordered
          ? desktopTourGlassCapsuleStyle({ variant: 'clear' })
          : { borderRadius: 999, backgroundColor: 'transparent' }),
        height: 32,
        paddingHorizontal: props.bordered ? 14 : 11,
        flexDirection: 'row',
        alignItems: 'center',
        justifyContent: 'center',
        gap: 5,
        flexShrink: 0,
        opacity: props.disabled ? 0.45 : 1,
        ...desktopSpringTransition(),
      }}
      hoverStyle={
        props.disabled
          ? undefined
          : props.bordered && hasMacGlass()
            ? {
                glassTintColor: tp().glassTintHover,
              }
            : desktopGlassPillHoverStyle({ prominent: props.bordered })
      }
      activeStyle={props.disabled ? undefined : DESKTOP_GLASS_PILL_ACTIVE_STYLE}
      onPress={props.onPress}
    >
      <If when={Boolean(props.icon)}>
        <Icon name={props.icon!} size={13.5} color={props.bordered ? tp().fg : tp().fgMuted} />
      </If>
      <Text style={{ fontSize: 12.5, fontWeight: '500', color: props.bordered ? tp().fg : tp().fgMuted, flexShrink: 0 }}>
        {props.label}
      </Text>
    </Button>
  );
}
