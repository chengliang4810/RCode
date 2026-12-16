import { formatDuration, type ClockTranslate } from '../../../lib/formatDuration';

export const formatTurnDuration = (durationMs: number, t?: ClockTranslate): string =>
  formatDuration(durationMs, t, 'full');
