import { formatDuration, type ClockTranslate } from '../../../../lib/formatDuration';

/**
 * Settled activity-header duration label (ProgressiveGroup completed turns).
 * Live elapsed while working is owned only by WorkingPlaceholder.
 * Live non-compaction Activity omits the Working disclosure header.
 */
export const formatActivityDuration = (durationMs: number, t: ClockTranslate): string =>
  formatDuration(Math.round(durationMs / 1000) * 1000, t);
