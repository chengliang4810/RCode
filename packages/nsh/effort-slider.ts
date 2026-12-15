// CSS ease-out (0, 0, .58, 1), shared by the moving fill and native thumb.
export function snapEase(time: number) {
  let t = Math.sqrt(time);
  for (let i = 0; i < 4 && t > 0; i++) {
    t -= (t * t * (1.74 - .74 * t) - time) / (t * (3.48 - 2.22 * t));
  }
  return t * t * (3 - 2 * t);
}

// Notches advance one level. Accumulate small trackpad movements without
// carrying a partial gesture across a reversal.
export function effortWheel(delta: number, mode: 'points' | 'lines', remainder: number) {
  if (mode === 'lines') return { step: -Math.sign(delta), remainder: 0 };
  const total = (remainder * delta < 0 ? 0 : remainder) + delta;
  return Math.abs(total) < 48
    ? { step: 0, remainder: total }
    : { step: -Math.sign(total), remainder: total % 48 };
}
