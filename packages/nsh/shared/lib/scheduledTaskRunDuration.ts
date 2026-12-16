import { formatDuration, type ClockTranslate } from './formatDuration';
type RunDurationSource = { status: string; startedAt: number; finishedAt?: number | null; durationMs?: number | null };

/** Prefer wall-clock span when finished; live elapsed while running. */
export const resolveRunDurationMs = (run: RunDurationSource, nowMs: number): number | null => {
  if (run.status === 'running') {
    return Math.max(0, nowMs - run.startedAt);
  }
  if (typeof run.finishedAt === 'number' && Number.isFinite(run.finishedAt)) {
    const wallMs = Math.max(0, run.finishedAt - run.startedAt);
    if (typeof run.durationMs === 'number' && Number.isFinite(run.durationMs) && run.durationMs >= 0) {
      // Prefer the longer span so a short dispatch sample never under-reports
      // a later finishAt from state/history convergence.
      return Math.max(run.durationMs, wallMs);
    }
    return wallMs;
  }
  if (typeof run.durationMs === 'number' && Number.isFinite(run.durationMs) && run.durationMs >= 0) {
    return run.durationMs;
  }
  return null;
};

/**
 * Compact wall-clock duration beside status (e.g. 12s, 2m 50s, 1h 2m).
 * Units are symbols shared with goal-strip duration; no prose labels.
 */
export const formatCompactRunDuration = (durationMs: number | null, t: ClockTranslate): string | null => {
  if (durationMs === null || !Number.isFinite(durationMs) || durationMs < 0) return null;
  if (durationMs < 1_000) return '<1' + t('chat.goal.clock.second');
  return formatDuration(durationMs, t);
};
