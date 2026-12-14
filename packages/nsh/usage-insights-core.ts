import type { UsageAnalyticsBucket, UsageAnalyticsCurrency, UsageAnalyticsGroupBy, UsageAnalyticsRange, UsageAnalyticsResponse, UsageAnalyticsSeriesItem } from './shared/types/usageAnalytics';
import { createLaneOwner, createQueryClient, createStore, createTimeout } from './kit';
import type { SettingsRequest, SettingsRequestLane } from './settings-protocol';

const USD_TO_CNY_RATE = 7.25, ANALYTICS_STALE_MS = 60_000;
export const USAGE_HERO_CACHE_TTL_MS = 60_000;
const clampNum = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));
const fin = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v);
const currencyScale = (usd: number, currency: UsageAnalyticsCurrency, nonNeg = false) => ({ amount: (fin(usd) ? (nonNeg ? Math.max(0, usd) : usd) : 0) * (currency === 'CNY' ? USD_TO_CNY_RATE : 1), sym: currency === 'CNY' ? '¥' : '$' });

export type UsageOrbTone = 'idle' | 'calm' | 'active' | 'warm' | 'peak';
export type UsageInsightsState = {
  range: UsageAnalyticsRange; groupBy: UsageAnalyticsGroupBy;
  provider: string | null; model: string | null; modelProvider: string | null; project: string | null;
  currency: UsageAnalyticsCurrency;
  analytics: UsageAnalyticsResponse | null; analyticsLoading: boolean; analyticsRefreshing: boolean;
  analyticsError: boolean;
};
export type UsageHeroSummary = { identityKey: string; startTs: number; generatedAt: number; fetchedAt: number; hasAnalytics: boolean; unpricedCalls?: number; costUsd: number; totalTokens: number };
export interface UsageInsightsCache {
  readAnalytics(requestKey: string): UsageAnalyticsResponse | null; writeAnalytics(requestKey: string, analytics: UsageAnalyticsResponse): void;
}
export interface UsageInsightsDependencies {
  initialRange?: 'today' | '7d';
  send: SettingsRequest; current: () => boolean; directory?: string; changed?: (next: UsageInsightsState) => void;
  tzOffsetMinutes?: number; identityKey?: string; defaultCurrency?: UsageAnalyticsCurrency; now?: () => number;
  /** Last successful answers for this Host, painted first and then revalidated. */
  cache?: UsageInsightsCache;
}
export type UsageSeriesShare = { key: string; label: string; costUsd: number; share: number };

export const localeDefaultUsageCurrency = (activeLocale: string): UsageAnalyticsCurrency => (/^zh\b/i.test(activeLocale) ? 'CNY' : 'USD');
/** An explicit in-page currency choice wins over the language default everywhere usage spend is shown. */
export const resolveUsageDisplayCurrency = (activeLocale: string, pref: UsageAnalyticsCurrency | null | undefined): UsageAnalyticsCurrency =>
  (pref === 'USD' || pref === 'CNY' ? pref : localeDefaultUsageCurrency(activeLocale));

export function usagePeakCost(cells: readonly { costUsd: number; unpricedCalls?: number }[]) {
  let costUsd = 0, unpricedCalls = 0;
  for (const cell of cells) {
    costUsd = Math.max(costUsd, cell.costUsd);
    unpricedCalls += cell.unpricedCalls ?? 0;
  }
  return { costUsd, unpricedCalls };
}

function lowerBound(amount: number, digits: number): string {
  const rounded = amount.toFixed(digits);
  if (Number(rounded) <= amount) return rounded;
  const factor = 10 ** digits;
  return (Math.floor(amount * factor) / factor).toFixed(digits);
}

export function formatInsightsCurrency(usd: number, currency: UsageAnalyticsCurrency, unpricedCalls = 0): string {
  const { amount, sym } = currencyScale(usd, currency);
  if (amount > 0 && amount < 0.0001) return unpricedCalls > 0 ? `>${sym}0` : `<${sym}0.0001`;
  if (amount === 0) return unpricedCalls > 0 ? '—' : `${sym}0.00`;
  const digits = amount >= 100 ? 1 : amount >= 0.01 ? 2 : 4;
  if (unpricedCalls > 0) return `≥${sym}${amount >= 1000 ? Math.floor(amount).toLocaleString() : lowerBound(amount, digits)}`;
  return amount >= 1000 ? `${sym}${Math.round(amount).toLocaleString()}` : `${sym}${amount.toFixed(digits)}`;
}

/** Ultra-compact spend label (<=5 chars) sized cleanly for the 62pt circular Usage Tab orb. */
export function formatInsightsCompactOrbCurrency(usd: number, currency: UsageAnalyticsCurrency, unpricedCalls = 0): string {
  const { amount, sym } = currencyScale(usd, currency, true), trim = (v: number) => v.toFixed(1).replace(/\.0$/, '');
  if (amount > 0 && amount < 0.05) return unpricedCalls > 0 ? `>${sym}0` : `<${sym}0.1`;
  if (unpricedCalls > 0) {
    if (amount === 0) return '—';
    if (amount < 0.1) return `>${sym}0`;
    const [unit, suffix] = amount >= 1e6 ? [1e6, 'M'] as const : amount >= 1000 ? [1000, 'K'] as const : [1, ''] as const;
    const value = amount / unit;
    return `≥${sym}${lowerBound(value, value < 10 ? 1 : 0).replace(/\.0$/, '')}${suffix}`;
  }
  return amount >= 1e6 ? `${sym}${trim(amount / 1e6)}M` : amount >= 9_950 ? `${sym}${Math.round(amount / 1000)}K`
    : amount >= 999.5 ? `${sym}${trim(amount / 1000)}K` : amount >= 9.95 ? `${sym}${Math.round(amount)}` : amount >= 0.05 ? `${sym}${trim(amount)}` : `${sym}0`;
}

/** Maps today's USD spend to a semantic chromatic glass temperature tier for the circular Usage Tab orb. */
export const resolveUsageOrbTone = (costUsd: number | null | undefined, hasAnalytics: boolean): UsageOrbTone =>
  (!hasAnalytics || !fin(costUsd) ? 'idle' : costUsd >= 650 ? 'peak' : costUsd >= 250 ? 'warm' : costUsd >= 50 ? 'active' : 'calm');

export function formatInsightsCompact(value: number): string {
  const n = fin(value) ? value : 0;
  return n >= 1e9 ? `${(n / 1e9).toFixed(2)}B` : n >= 1e6 ? `${(n / 1e6).toFixed(n >= 1e8 ? 0 : 1)}M` : n >= 1e3 ? `${(n / 1e3).toFixed(n >= 1e5 ? 0 : 1)}K` : Math.round(n).toLocaleString();
}

export function formatInsightsDelta(delta: number | null | undefined): string | null {
  if (!fin(delta)) return null;
  if (delta === 0) return '0%';
  const r = Math.abs(delta) >= 100 ? Math.round(delta) : Number(delta.toFixed(1));
  return `${r > 0 ? '+' : ''}${r}%`;
}

export function zeroUsageLabel(
  buckets: readonly UsageAnalyticsBucket[], empty: string,
  format: (value: number, unpricedCalls?: number) => string, series?: string | null,
): string {
  let active = false;
  for (const bucket of buckets) {
    const row = series ? bucket.breakdown?.[series] : bucket;
    if (!row) continue;
    if (row.unpricedCalls) return format(0, row.unpricedCalls);
    if (row.sessions > 0 || row.turns > 0 || ('tokens' in row ? row.tokens : row.totalTokens) > 0) active = true;
  }
  return active ? format(0) : empty;
}

export function hasSpendShares(total: { costUsd: number; unpricedCalls?: number } | undefined): boolean {
  return !!total && total.costUsd > 0 && !total.unpricedCalls;
}

export function formatInsightsShare(share: number | null): string {
  if (share === null) return '—';
  const pct = clampNum((fin(share) ? share : 0) * 100, 0, 100);
  return pct === 0 ? '0%' : pct < 1 ? '<1%' : `${Math.round(pct)}%`;
}

export function desktopUsageAxis(max: number, metric: 'cost' | 'sessions', currency: UsageAnalyticsCurrency) {
  if (max <= 0 || !fin(max)) return { ceiling: 0, labels: ['0'] };
  if (metric === 'sessions' && max === 1) return { ceiling: 1, labels: ['1', '0'] };
  const { amount: rate, sym } = currencyScale(1, currency);
  const multiplier = metric === 'cost' ? rate : 1;
  const half = max * multiplier / 2;
  const exponent = Math.floor(Math.log10(half));
  const step = metric === 'cost' ? 10 ** exponent : 10 ** Math.max(0, exponent - 2);
  const middle = Math.ceil(Number((half / step).toPrecision(14))) * step;
  const label = (value: number) => {
    const n = Number(value.toPrecision(12));
    const digits = n < 0.0001 || n >= 1_000_000 ? n.toExponential().replace('e+', 'e') : String(n);
    return metric === 'cost' ? sym + digits : digits;
  };
  return { ceiling: Math.max(max, middle * 2 / multiplier), labels: [label(middle * 2), label(middle), '0'] };
}

export function usageBarLayout(width: number, count: number, preferredGap: number) {
  const gap = count > 1 ? Math.min(preferredGap, width / count / 3) : 0;
  const step = (width + gap) / Math.max(1, count);
  const slotWidth = step - gap;
  const barWidth = Math.min(slotWidth, Math.max(4, Math.min(20, slotWidth * 0.56)));
  return { gap, step, slotWidth, barWidth };
}

export function usageAxisTicks(buckets: readonly Pick<UsageAnalyticsBucket, 'ts' | 'label'>[], width: number, preferredGap: number) {
  const ticks: { ts: number; label: string; left: number; width: number; isNow: boolean }[] = [];
  if (!fin(width) || width < 40 || !buckets.length) return ticks;
  // Labels already include the host's timezone offset. Keep the year across a year boundary.
  const year = buckets[0]!.label.slice(0, 4);
  const compact = buckets[buckets.length - 1]!.label.startsWith(year + '-');
  const { step, gap } = usageBarLayout(width, buckets.length, preferredGap);
  let right = width;
  for (let index = buckets.length - 1; index >= 0; index--) {
    const bucket = buckets[index]!;
    const label = compact && /^\d{4}-\d{2}-\d{2}$/.test(bucket.label) ? bucket.label.slice(5) : bucket.label;
    const span = Math.min(width, label.length > 5 ? 76 : 40);
    const center = (index + 0.5) * step - gap / 2;
    const left = clampNum(center - span / 2, 0, width - span);
    if (left + span > right) continue;
    ticks.push({ ts: bucket.ts, label, left, width: span, isNow: index === buckets.length - 1 });
    right = left - 6;
  }
  return ticks.reverse();
}

export function mobileSpendLayout(buckets: readonly UsageAnalyticsBucket[], width: number) {
  const count = buckets.length;
  const { step, gap, slotWidth } = usageBarLayout(width, count, count > 30 ? 1 : count > 16 ? 3 : count > 10 ? 5 : 10);
  const barWidth = Math.min(count <= 8 ? 22 : 12, slotWidth * (count > 30 ? 0.85 : 0.72));
  const peak = buckets.reduce((max, bucket) => Math.max(max, bucket.totalCostUsd), 0);
  const ticks = usageAxisTicks(buckets, width, gap);
  if (ticks.length > 1 && ticks[0]!.ts !== buckets[0]!.ts) {
    const first = buckets[0]!;
    const short = ticks[0]!.label.length === 5 && first.label.length === 10;
    ticks[0] = { ...ticks[0]!, ts: first.ts, label: short ? first.label.slice(5) : first.label, left: 0 };
  }
  return { step, gap, slotWidth, barWidth, peak, ticks };
}

/** Resolves a local x coordinate across `count` equally spaced slots with `gap` into a clamped slot index. */
export function resolveScrubSlotIndex(x: number, width: number, count: number, gap = 0): number | null {
  if (!fin(x) || !fin(width) || width <= 0 || count <= 0) return null;
  const g = Math.max(0, fin(gap) ? gap : 0), step = (width + g) / count;
  return step > 0 ? clampNum(Math.floor((x + g / 2) / step), 0, count - 1) : null;
}

/** Resolves a local (x, y) coordinate inside a heatmap grid; snaps across gaps and optionally clamps to edges during scrubbing. */
export function resolveHeatmapGridCell(x: number, y: number, cell: number, gap: number, columns: number, rows = 7, clamp = false): { column: number; row: number } | null {
  if (!fin(x) || !fin(y) || !fin(cell) || cell <= 0 || columns <= 0 || rows <= 0) return null;
  const g = Math.max(0, fin(gap) ? gap : 0), step = cell + g;
  if (step <= 0) return null;
  const col = Math.floor((x + g / 2) / step), row = Math.floor((y + g / 2) / step);
  return clamp ? { column: clampNum(col, 0, columns - 1), row: clampNum(row, 0, rows - 1) } : (col >= 0 && col < columns && row >= 0 && row < rows ? { column: col, row } : null);
}

/** Reads the heatmap cell at (column, row); when scrubbing across leading/trailing padding, snaps to the nearest non-null day in that week. */
export function resolveHeatmapWeekDay<T>(weeks: ReadonlyArray<ReadonlyArray<T | null>>, column: number, row: number, fallbackToColumn: boolean): T | null {
  const week = weeks[column];
  if (!week) return null;
  const exact = week[row] ?? null;
  if (exact !== null || !fallbackToColumn) return exact;
  let best: T | null = null, bestDist = Infinity;
  for (let i = 0; i < week.length; i++) if (week[i] != null && Math.abs(i - row) < bestDist) { bestDist = Math.abs(i - row); best = week[i]; }
  return best;
}

/** Per-series spend over the whole range, in series order; empty for the ungrouped `total` series. */
export function summarizeSeriesShares(buckets: readonly UsageAnalyticsBucket[], series: readonly UsageAnalyticsSeriesItem[]): UsageSeriesShare[] {
  if (!series.length || (series.length === 1 && series[0]?.key === 'total')) return [];
  const totals = series.map((item) => buckets.reduce((acc, b) => acc + (b.breakdown?.[item.key]?.costUsd ?? 0), 0)), grand = totals.reduce((a, b) => a + b, 0);
  return series.map((item, i) => ({ key: item.key, label: item.label, costUsd: totals[i] ?? 0, share: grand > 0 ? (totals[i] ?? 0) / grand : 0 }));
}

export function buildUsageAnalyticsRequestPath(p: { range: UsageAnalyticsRange; groupBy: UsageAnalyticsGroupBy; provider: string | null; model: string | null; project: string | null; refresh?: boolean; tzOffsetMinutes?: number }): string {
  const s = new URLSearchParams({ range: p.range, groupBy: p.groupBy });
  for (const k of ['provider', 'model', 'project'] as const) if (p[k]) s.set(k, p[k]!);
  const local = new Date();
  if (p.range === 'today') local.setHours(0, 0, 0, 0);
  s.set('tzOffsetMinutes', String(p.tzOffsetMinutes ?? local.getTimezoneOffset()));
  if (p.refresh) s.set('refresh', '1');
  return `/api/usage/analytics?${s.toString()}`;
}

export const isUsageAnalyticsResponse = (v: unknown): v is UsageAnalyticsResponse =>
  Boolean(v && typeof v === 'object' && !Array.isArray(v) && (v as Record<string, unknown>).summary && typeof (v as Record<string, unknown>).summary === 'object' && Array.isArray((v as Record<string, unknown>).buckets) && Array.isArray((v as Record<string, unknown>).heatmap));

export function createUsageInsightsController(deps: UsageInsightsDependencies) {
  const transport = createLaneOwner({ request: deps.send, current: deps.current }), analyticsClient = createQueryClient({ maxEntries: 16 }), backfill = createTimeout();
  let active = false, disposed = false, requestSeq = 0;
  const { identityKey, cache, initialRange = '7d' } = deps;
  const midnight = createTimeout();
  const validRange = (range: UsageAnalyticsRange, data: UsageAnalyticsResponse | null | undefined) =>
    range === 'today' ? data?.meta?.range === 'today' && data.meta.startTs === new Date().setHours(0, 0, 0, 0) : data?.meta?.range !== 'today';
  const readAnalytics = (range: UsageAnalyticsRange, key: string) => {
    const data = cache?.readAnalytics(key);
    return data && validRange(range, data) ? data : null;
  };
  const initialKey = buildUsageAnalyticsRequestPath({ range: initialRange, groupBy: 'provider', provider: null, model: null, project: null, tzOffsetMinutes: deps.tzOffsetMinutes });
  const [store, setStore] = createStore<UsageInsightsState>({
    range: initialRange, groupBy: 'provider', provider: null, model: null, modelProvider: null, project: null,
    currency: deps.defaultCurrency ?? 'USD',
    analytics: readAnalytics(initialRange, initialKey), analyticsLoading: false, analyticsRefreshing: false, analyticsError: false,
  });

  /** Identifies one analytics answer; the forced-refresh flag does not change what it answers. */
  const analyticsRequestKey = (refresh = false) => {
    const { range, groupBy, provider, model, modelProvider, project } = setStore.peek();
    return buildUsageAnalyticsRequestPath({ range, groupBy, provider: modelProvider ?? provider, model, project, refresh, tzOffsetMinutes: deps.tzOffsetMinutes });
  };

  function publish(patch: Partial<UsageInsightsState>) {
    if (disposed) return;
    setStore(patch);
    const next = setStore.peek();
    deps.changed?.(next);
  }

  function scheduleBackfillPoll() {
    backfill.clear();
    const lane = transport.capture();
    if (active && !disposed && lane?.current() && setStore.peek().analytics?.meta?.backfilling) backfill.schedule(() => { if (active && !disposed && lane.current()) void fetchAnalytics(false); }, 4000);
  }

  function scheduleMidnight() {
    midnight.clear();
    if (!active || disposed || setStore.peek().range !== 'today') return;
    midnight.schedule(() => {
      requestSeq++;
      publish({ analytics: null, analyticsLoading: false, analyticsRefreshing: false });
      scheduleMidnight();
      void fetchAnalytics(false);
    }, new Date().setHours(24, 0, 0, 0) - Date.now());
  }

  // The dock writes the full today response before broadcasting its compact summary.
  const unsubscribeToday = identityKey && initialRange === 'today' ? subscribeUsageHeroSummary(summary => {
    if (!active || summary.identityKey !== identityKey) return;
    const cur = setStore.peek();
    if (cur.range !== 'today' || cur.provider || cur.model || cur.project) return;
    const cached = readAnalytics('today', analyticsRequestKey());
    if (cached && cached !== cur.analytics && cached.meta.generatedAt === summary.generatedAt) {
      publish({ analytics: cached, analyticsLoading: false, analyticsError: false });
    }
  }) : undefined;

  async function fetchAnalytics(forceRefresh: boolean): Promise<void> {
    const lane = disposed ? null : transport.capture();
    if (!lane?.current()) return;
    const seq = ++requestSeq, cur = setStore.peek(), requestKey = analyticsRequestKey();
    // A remembered answer for these exact parameters paints at once; the request below revalidates it.
    const cached = forceRefresh ? null : readAnalytics(cur.range, requestKey);
    const prior = validRange(cur.range, cur.analytics) ? cur.analytics : null;
    const analytics = cached ?? prior, isInitial = !analytics;
    publish({ analytics, analyticsLoading: isInitial, analyticsRefreshing: !isInitial });
    try {
      const raw = await lane.request(analyticsRequestKey(forceRefresh), 'GET');
      if (disposed || seq !== requestSeq || !lane.current()) return;
      if (!isUsageAnalyticsResponse(raw) || !validRange(cur.range, raw)) throw new Error('Invalid analytics response');
      const latest = setStore.peek().analytics;
      if (cur.range === 'today' && latest && latest !== analytics && latest.meta.generatedAt > raw.meta.generatedAt) {
        publish({ analyticsLoading: false, analyticsRefreshing: false });
        return;
      }
      cache?.writeAnalytics(requestKey, raw);
      // Mark this exact query fresh only after Host confirms it; cached paints never count as fresh.
      analyticsClient.setQueryData([requestKey], raw, true);
      publish({ analytics: raw, analyticsLoading: false, analyticsRefreshing: false, analyticsError: false });
      if (identityKey && !cur.provider && !cur.model && !cur.project && raw.meta?.range === cur.range) {
        const today = cur.range === 'today' ? summarizeUsageHero(identityKey, raw) : todayFromUsageBuckets(identityKey, raw);
        if (today) publishUsageHeroSummary(today);
      }
      scheduleBackfillPoll();
    } catch {
      if (disposed || seq !== requestSeq || !lane.current()) return;
      // Preserve prior analytics snapshot so fetch failure never masquerades as empty success.
      publish({ analyticsLoading: false, analyticsRefreshing: false, analyticsError: true });
    }
  }

  function setActive(nextActive: boolean) {
    if (disposed) return;
    active = nextActive;
    scheduleMidnight();
    if (!nextActive) { backfill.clear(); return; }
    const cur = setStore.peek();
    const key = analyticsRequestKey();
    if (cur.range === 'today' && !cur.provider && !cur.model && !cur.project) {
      const cached = readAnalytics('today', key), summary = readCachedUsageHeroSummary(identityKey ?? null);
      if (cached && summary && cached.meta.generatedAt === summary.generatedAt && isUsageHeroSummaryFresh(summary)) {
        if (cur.analytics !== cached) publish({ analytics: cached, analyticsLoading: false, analyticsError: false });
        scheduleBackfillPoll();
        return;
      }
    }
    const expired = cur.analytics && !validRange(cur.range, cur.analytics);
    if (expired || (!(cur.analyticsLoading || cur.analyticsRefreshing) && (!cur.analytics || !analyticsClient.isFresh([key], ANALYTICS_STALE_MS)))) void fetchAnalytics(false);
    else scheduleBackfillPoll();
  }

  /** Fills a still-empty page once the durable cache has been read; Host answers already shown win. */
  function seedFromCache() {
    if (disposed || !cache) return;
    const cur = setStore.peek(), cached = cur.analytics ? null : readAnalytics(cur.range, analyticsRequestKey());
    if (cached) publish({ analytics: cached, analyticsLoading: false, analyticsRefreshing: cur.analyticsLoading || cur.analyticsRefreshing });
  }

  function replaceLane(nextLane: SettingsRequestLane | null) {
    if (disposed) return;
    backfill.clear(); requestSeq += 1; analyticsClient.clear(); transport.replace(nextLane);
    // A renewed lane to the same Host keeps showing its last answer while it revalidates.
    const cur = setStore.peek();
    publish({ analytics: nextLane ? readAnalytics(cur.range, analyticsRequestKey()) ?? (validRange(cur.range, cur.analytics) ? cur.analytics : null) : null, analyticsLoading: false, analyticsRefreshing: false, analyticsError: false });
    if (active && nextLane?.current()) void fetchAnalytics(false);
  }

  const updateFilter = (patch: Partial<Pick<UsageInsightsState, 'range' | 'groupBy' | 'provider' | 'model' | 'modelProvider' | 'project'>>) => {
    const cur = setStore.peek();
    if (Object.entries(patch).every(([k, v]) => cur[k as keyof typeof patch] === v)) return;
    publish(patch);
    if (patch.range) scheduleMidnight();
    void fetchAnalytics(false);
  };
  const setField = <K extends 'currency'>(key: K, value: UsageInsightsState[K]) => { if (setStore.peek()[key] !== value) publish({ [key]: value }); };

  return {
    store, state: () => setStore.peek(), setActive, seedFromCache, replaceLane, fetchAnalytics,
    refreshAll: () => fetchAnalytics(true),
    setRange: (range: UsageAnalyticsRange) => updateFilter({ range }), setGroupBy: (groupBy: UsageAnalyticsGroupBy) => updateFilter({ groupBy }),
    setProvider(provider: string | null) {
      const { modelProvider } = setStore.peek();
      updateFilter(provider && modelProvider && provider !== modelProvider
        ? { provider, model: null, modelProvider: null } : { provider: provider || null });
    },
    setModel(row: { id: string; providerId: string } | null) {
      const { provider } = setStore.peek();
      updateFilter({ model: row?.id ?? null, modelProvider: row?.providerId ?? null,
        provider: row && provider && provider !== row.providerId ? null : provider });
    },
    setProject: (project: string | null) => updateFilter({ project: project || null }), resetFilters: () => updateFilter({ provider: null, model: null, modelProvider: null, project: null }),
    setCurrency: (currency: UsageAnalyticsCurrency) => setField('currency', currency),
    dispose() { disposed = true; active = false; midnight.clear(); unsubscribeToday?.(); backfill.clear(); analyticsClient.clear(); transport.dispose(); },
  };
}

const heroClient = createQueryClient({ maxEntries: 12 }), usageHeroListeners = new Set<(summary: UsageHeroSummary) => void>();

/** Only a complete local day-to-date suffix can replace the independent today read. */
function todayFromUsageBuckets(identityKey: string, { meta, buckets }: UsageAnalyticsResponse): UsageHeroSummary | null {
  const fetchedAt = Date.now(), startTs = new Date(fetchedAt).setHours(0, 0, 0, 0);
  if (!fin(meta.generatedAt) || meta.generatedAt < startTs || meta.startTs > startTs || meta.bucketGranularity === 'week') return null;
  const hourly = meta.bucketGranularity === 'hour', hour = 3_600_000;
  const count = hourly ? Math.floor((meta.generatedAt - startTs) / hour) + 1 : 1;
  if (count > buckets.length) return null;
  let costUsd = 0, totalTokens = 0, unpricedCalls = 0;
  for (let i = 0; i < count; i++) {
    const bucket = buckets[buckets.length - count + i];
    if (bucket?.ts !== startTs + i * hour || !fin(bucket.totalCostUsd) || !fin(bucket.totalTokens)) return null;
    costUsd += bucket.totalCostUsd;
    unpricedCalls += bucket.unpricedCalls ?? 0;
    totalTokens += bucket.totalTokens;
  }
  return { identityKey, startTs, generatedAt: meta.generatedAt, fetchedAt, hasAnalytics: true, costUsd, totalTokens, unpricedCalls };
}

/** Extract a compact, truthful today (since local midnight) spend summary for the circular Usage Tab orb. */
export function summarizeUsageHero(identityKey: string, analytics: UsageAnalyticsResponse | null, fetchedAt = Date.now()): UsageHeroSummary | null {
  if (analytics?.meta?.range !== 'today' || analytics.meta.startTs !== new Date().setHours(0, 0, 0, 0)
    || !Number.isFinite(analytics.summary?.costUsd)) return null;
  return { identityKey, startTs: analytics.meta.startTs, generatedAt: analytics.meta.generatedAt, fetchedAt, hasAnalytics: true, unpricedCalls: analytics.summary.unpricedCalls, costUsd: analytics.summary.costUsd, totalTokens: analytics.summary.totalTokens };
}
export function readCachedUsageHeroSummary(identityKey: string | null): UsageHeroSummary | null {
  const summary = identityKey ? heroClient.getQueryData<UsageHeroSummary>([identityKey]) : null;
  return summary?.startTs === new Date().setHours(0, 0, 0, 0) ? summary : null;
}
export const isUsageHeroSummaryFresh = (summary: UsageHeroSummary | null, now = Date.now()): boolean => Boolean(summary && summary.startTs === new Date(now).setHours(0, 0, 0, 0) && now - summary.fetchedAt < USAGE_HERO_CACHE_TTL_MS);
export function publishUsageHeroSummary(summary: UsageHeroSummary): void {
  const previous = readCachedUsageHeroSummary(summary.identityKey);
  if (previous && previous.generatedAt > summary.generatedAt) return;
  heroClient.setQueryData([summary.identityKey], summary);
  for (const listener of usageHeroListeners) listener(summary);
}
export function subscribeUsageHeroSummary(listener: (summary: UsageHeroSummary) => void): () => void { usageHeroListeners.add(listener); return () => { usageHeroListeners.delete(listener); }; }

