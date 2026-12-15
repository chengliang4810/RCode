import { createMotion, effect, Image, Text, View } from 'nsh';
import { token } from './appearance-colors';

export function EffortCaption(props: { text: string; index: number; animate: boolean }) {
  const motion = createMotion();
  let previous = props.index;
  effect(() => {
    const next = props.index;
    if (props.animate && next !== previous) {
      void motion.play({ keyframes: [{ translateY: next > previous ? 8 : -8, opacity: .25 }, { translateY: 0, opacity: 1 }],
        duration: 120, easing: 'easeOut' });
    }
    previous = next;
  });
  return <View class="my-1 overflow-hidden" style={{ height: 20 }}>
    <View style={motion.style}>
      <Text style={{ fontSize: 14, lineHeight: 20, fontWeight: '500', color: token('foreground'), numberOfLines: 1, textOverflow: 'ellipsis' }}>{props.text}</Text>
    </View>
  </View>;
}

// Each streak has a native animation clock. No frame callbacks or timers for idle effects.
function Stream(props: { seed: number; particle: boolean; speed: number; ink: string }) {
  const motion = createMotion();
  const i = props.seed;
  const y = props.particle ? 5 + (i * 11.7) % 18 : 6 + (i * 7) % 16;
  effect(() => {
    const duration = (props.particle ? 1850 : 1150) * (1 + (i * .37) % 1) / props.speed;
    void motion.play({
      keyframes: [{ translateX: -20, opacity: 0 }, { offset: .16, translateX: 12, opacity: .85 },
        { offset: .72, translateX: 148, opacity: .55 }, { translateX: 230, opacity: 0 }],
      duration, iterations: 'infinite', easing: 'linear',
    });
    return () => motion.stop();
  });
  return <View style={{ position: 'absolute', top: y, borderRadius: 1, ...motion.style,
    ...(props.particle ? { width: 2, height: 2, backgroundColor: props.ink }
      : { width: 10 + i % 3 * 4, height: 1.2, backgroundImage: `linear-gradient(90deg, transparent, ${props.ink})` }) }} />;
}

const bolt = 'data:image/svg+xml,' + encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="9" height="18" viewBox="0 0 9 18"><path d="M8 1 2 9h5l-6 8" fill="none" stroke="white" stroke-width="1.4" stroke-linejoin="round"/></svg>');
const seeds = Array.from({ length: 12 }, (_, i) => i);
function MaximumCharge(props: { ink: string }) {
  const flash = createMotion();
  effect(() => {
    void flash.play({ keyframes: [{ opacity: 0 }, { offset: .06, opacity: .9 }, { offset: .16, opacity: 0 }, { opacity: 0 }],
      duration: 1850, iterations: 'infinite', easing: 'linear' });
    return () => flash.stop();
  });
  return <View class="absolute inset-0">
    <Each of={seeds}>{i => <Stream seed={i()} particle speed={1} ink={props.ink} />}</Each>
    <View style={{ position: 'absolute', left: '59%', top: 5, ...flash.style }}>
      <Image src={bolt} fadeDuration={0} style={{ width: 9, height: 18, tintColor: props.ink }} />
    </View>
  </View>;
}

export function EffortFlow(props: { strength: number; ink: string }) {
  const wave = createMotion();
  effect(() => {
    void wave.play({ keyframes: [{ translateX: -90, opacity: 0 }, { offset: .3, translateX: 0, opacity: .52 },
      { offset: .78, translateX: 152, opacity: .72 }, { translateX: 230, opacity: 0 }],
      duration: 3400 - props.strength * 1900, iterations: 'infinite', easing: 'linear' });
    return () => wave.stop();
  });
  return <View class="absolute inset-0">
    <View style={{ position: 'absolute', width: 90, height: 28, ...wave.style,
      backgroundImage: `linear-gradient(105deg, transparent, ${props.ink}, transparent, ${props.ink}, transparent)` }} />
    <Each of={seeds.slice(0, Math.ceil(props.strength * 6))}>{i =>
      <Stream seed={i()} particle={false} speed={.55 + props.strength * .65} ink={props.ink} />
    }</Each>
    <If when={props.strength === 1}><MaximumCharge ink={props.ink} /></If>
  </View>;
}

export function StopRipple(props: { ink: string }) {
  const motion = createMotion({ enter: { keyframes: [{ opacity: .8, scale: .4 }, { opacity: 0, scale: 2.7 }], duration: 240, easing: 'easeOut' } });
  return <View style={{ position: 'absolute', top: -7, left: -7, width: 18, height: 18, borderRadius: 9,
    borderWidth: 1, borderColor: props.ink, ...motion.style }} />;
}
