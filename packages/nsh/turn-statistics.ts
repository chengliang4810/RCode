import type { TurnRecord } from './shared/components/chat/lib/turns/types';

function counters() {
  return { input: 0, output: 0, cached: 0, cacheInput: 0, hasCache: false, hasInput: false, hasOutput: false };
}

export function turnStatistics(turn: TurnRecord) {
  const total = counters(), models = new Map<string, ReturnType<typeof counters>>();
  let requests = 0, requestMs = 0, firstMs = 0, firstCount = 0, decodeMs = 0, decoded = 0, timed = 0;
  const spans: [number, number][] = [];
  for (const { info, parts } of turn.assistantMessages) {
    if (info.nativeType === 'synthetic' || info.clientRole === 'compaction') continue;
    requests++;
    const model = [info.providerID, info.modelID].filter(Boolean).join(' / ') || '—';
    const bucket = models.get(model) ?? counters();
    models.set(model, bucket);
    const tokens = info.tokens, read = tokens?.cache?.read, write = tokens?.cache?.write;
    // The runtime reports uncached input and separates reasoning from visible output.
    const input = (tokens?.input ?? 0) + (read ?? 0) + (write ?? 0);
    const output = (tokens?.output ?? 0) + (tokens?.reasoning ?? 0);
    for (const c of [total, bucket]) {
      c.hasInput ||= tokens?.input !== undefined || input > 0;
      c.hasOutput ||= tokens?.output !== undefined || output > 0;
      c.input += input;
      c.output += output;
      if (read !== undefined && tokens?.input !== undefined) {
        c.hasCache = true;
        c.cached += read;
        c.cacheInput += input;
      }
    }
    const { requestMs: elapsed, firstTokenMs: first } = info.time;
    if (elapsed !== undefined) {
      timed++;
      requestMs += elapsed;
      if (first !== undefined && first <= elapsed) {
        firstMs += first;
        firstCount++;
        if (elapsed > first && tokens?.output !== undefined) {
          decodeMs += elapsed - first;
          decoded += output;
        }
      }
    }
    for (const part of parts) {
      if (part.type !== 'tool') continue;
      const { start, end } = part.state.time ?? {};
      if (typeof start === 'number' && typeof end === 'number' && end >= start) spans.push([start, end]);
    }
  }
  // Calls from one model response can overlap. Count wall time only once.
  let toolMs = 0, edge = 0;
  for (const [start, end] of spans.sort((a, b) => a[0] - b[0])) {
    toolMs += Math.max(0, end - Math.max(start, edge));
    edge = Math.max(edge, end);
  }
  return { total, models: [...models.entries()], requests, duration: turn.durationMs, toolMs,
    requestMs: timed ? requestMs : undefined, firstMs: firstCount ? firstMs / firstCount : undefined,
    decodeMs: decodeMs || undefined, speed: decodeMs ? decoded * 1000 / decodeMs : undefined };
}

export function metricNumber(n: number, chinese: boolean) {
  const units: [number, string][] = chinese ? [[1e8, '亿'], [1e4, '万'], [1e3, '千']] : [[1e9, 'B'], [1e6, 'M'], [1e3, 'K']];
  const unit = units.find(([scale]) => n >= scale);
  return unit ? Number((n / unit[0]).toFixed(1)) + unit[1] : String(n);
}
