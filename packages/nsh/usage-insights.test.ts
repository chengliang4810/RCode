import { readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { once } from 'node:events';
import { buildModelProviderIndex } from './shared/lib/usage/seriesColors';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';
import ts from 'typescript';
import { describe, expect, it, vi } from 'vitest';
import { createTestNshRuntime } from './kit/test-signals';

const testNsh = vi.hoisted(() => ({ rt: null as ReturnType<typeof createTestNshRuntime> | null }));
const getRt = () => (testNsh.rt ??= createTestNshRuntime());

vi.mock('nsh', () => ({
  signal: (...args: unknown[]) => (getRt().signal as (...a: unknown[]) => unknown)(...args),
  computed: (...args: unknown[]) => (getRt().computed as (...a: unknown[]) => unknown)(...args),
  effect: (...args: unknown[]) => (getRt().effect as (...a: unknown[]) => unknown)(...args),
  batch: (...args: unknown[]) => (getRt().batch as (...a: unknown[]) => unknown)(...args),
  untracked: (...args: unknown[]) => (getRt().untracked as (...a: unknown[]) => unknown)(...args),
  cleanup: (...args: unknown[]) => (getRt().cleanup as (...a: unknown[]) => unknown)(...args),
  lifecycle: () => getRt().lifecycle(),
  host: { on: (...args: unknown[]) => (getRt().host.on as (...a: unknown[]) => unknown)(...args) },
  Storage: {
    getItem: (key: string) => getRt().Storage.getItem(key),
    setItem: (key: string, value: string) => getRt().Storage.setItem(key, value),
    removeItem: (key: string) => getRt().Storage.removeItem(key),
  },
}));
vi.mock('./state', () => ({ app: { connection: () => null, runtimeScope: () => null }, epoch: () => 0, captureHostOperation: () => ({ scope: null, generation: 0, current: () => false, request: async () => ({}) }) }));
vi.mock('./confirm-dialog', () => ({ showNativeConfirm: async () => ({ action: 'cancel' }) }));
vi.mock('./runtime', () => ({ observeRemoteEvents: () => () => {} }));

import type { UsageAnalyticsResponse } from './shared/types/usageAnalytics';
import {
  buildUsageAnalyticsRequestPath,
  createUsageInsightsController,
  formatInsightsCompact,
  formatInsightsCompactOrbCurrency,
  formatInsightsCurrency,
  formatInsightsShare,
  hasSpendShares,
  zeroUsageLabel,
  publishUsageHeroSummary,
  readCachedUsageHeroSummary,
  resolveHeatmapGridCell,
  resolveHeatmapWeekDay,
  resolveScrubSlotIndex,
  resolveUsageDisplayCurrency,
  resolveUsageOrbTone,
  summarizeSeriesShares,
  summarizeUsageHero,
  usagePeakCost,
  desktopUsageAxis,
  usageBarLayout,
  usageAxisTicks,
  mobileSpendLayout,
} from './usage-insights-core';

const root = path.dirname(fileURLToPath(import.meta.url));

function makeAnalytics(costUsd = 14.25): UsageAnalyticsResponse {
  const now = Date.UTC(2026, 4, 10, 12, 0, 0);
  return {
    summary: {
      costUsd,
      totalTokens: 2_400_000,
      inputTokens: 600_000,
      outputTokens: 200_000,
      reasoningTokens: 50_000,
      cacheReadTokens: 1_500_000,
      cacheWriteTokens: 50_000,
      cacheHitRate: 0.71,
      sessions: 10,
      turns: 55,
      errors: 0,
      avgTokensPerTurn: 43636,
      avgCostPerSession: 1.425,
      activeDays: 18,
      currentStreakDays: 4,
      longestStreakDays: 8,
    },
    previousPeriod: {
      costUsd: 10,
      totalTokens: 1_800_000,
      sessions: 8,
      turns: 40,
      costDeltaPct: 42.5,
      tokensDeltaPct: 33.3,
      sessionsDeltaPct: 25,
      turnsDeltaPct: 37.5,
    },
    buckets: [
      {
        ts: now,
        label: '5/10',
        totalCostUsd: costUsd,
        totalTokens: 2_400_000,
        inputTokens: 600_000,
        outputTokens: 200_000,
        reasoningTokens: 50_000,
        cacheReadTokens: 1_500_000,
        cacheWriteTokens: 50_000,
        sessions: 10,
        turns: 55,
        breakdown: { claude: { costUsd, tokens: 2_400_000, sessions: 10, turns: 55 } },
      },
    ],
    series: [{ key: 'claude', label: 'Claude' }],
    providers: [],
    models: [],
    projects: [],
    heatmap: [],
    availableFilters: { providers: [], models: [], projects: [] },
    meta: {
      range: '7d',
      groupBy: 'provider',
      bucketGranularity: 'day',
      startTs: now - 6 * 86400_000,
      endTs: now + 3600_000,
      sourcesCount: 1,
      lastSyncedAt: now,
      backfilling: false,
      backfillEarliestTs: now - 30 * 86400_000,
      emptyReason: null,
      generatedAt: now,
    },
  };
}

describe('NSH usage-insights core & Settings entry', () => {
  it('keeps same-name models separate in the chart and HTTP filters', async () => {
    const first = { id: 'shared/v1', providerId: 'first' };
    const second = { id: 'shared/v1', providerId: 'second' };
    expect([...buildModelProviderIndex([first, second])]).toEqual([
      ['first:shared/v1', 'first'], ['second:shared/v1', 'second'],
    ]);
    const requests: URLSearchParams[] = [];
    const server = createServer((req, res) => {
      requests.push(new URL(req.url!, 'http://127.0.0.1').searchParams);
      res.end(JSON.stringify(makeAnalytics()));
    });
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    const address = server.address();
    if (!address || typeof address === 'string') throw new Error('Expected loopback address');
    const controller = createUsageInsightsController({
      current: () => true,
      send: async route => (await fetch(`http://127.0.0.1:${address.port}${route}`)).json(),
    });
    const check = async (provider: string | null, model: string | null) => {
      await vi.waitFor(() => {
        expect(requests.at(-1)?.get('provider')).toBe(provider);
        expect(requests.at(-1)?.get('model')).toBe(model);
        expect(controller.state().analyticsRefreshing).toBe(false);
        expect(controller.state().analyticsLoading).toBe(false);
        expect(controller.state().analyticsError).toBe(false);
      });
    };
    try {
      controller.setActive(true);
      await check(null, null);
      controller.setModel(first);
      await check('first', first.id);
      controller.setModel(second);
      await check('second', second.id);
      controller.setModel(null);
      await check(null, null);
      controller.setProvider('first');
      await check('first', null);
      controller.setModel(first);
      await check('first', first.id);
      controller.setModel(null);
      await check('first', null);
      controller.setModel(first);
      await check('first', first.id);
      controller.setProvider('second');
      await check('second', null);
    } finally {
      controller.dispose();
      server.close();
      server.closeAllConnections();
    }
  });

  it('fetches analytics with filters and preserves prior data when a refresh fails', async () => {
    let failAnalytics = false;
    const requestedPaths: string[] = [];
    const send = vi.fn(async (reqPath: string) => {
      requestedPaths.push(reqPath);
      if (reqPath.startsWith('/api/usage/analytics')) {
        if (failAnalytics) throw new Error('network error');
        return makeAnalytics(reqPath.includes('range=30d') ? 45.0 : 14.25);
      }
      if (reqPath.startsWith('/api/config/settings')) return {};
      return {};
    });

    const controller = createUsageInsightsController({
      send,
      current: () => true,
      tzOffsetMinutes: -480,
      defaultCurrency: 'CNY',
    });

    expect(controller.state().currency).toBe('CNY');
    controller.setCurrency('USD');
    expect(controller.state().currency).toBe('USD');

    controller.setActive(true);
    await new Promise((r) => setTimeout(r, 20));
    expect(controller.state().analytics?.summary.costUsd).toBe(14.25);
    expect(controller.state().analyticsError).toBe(false);

    // Changing range triggers a new filtered request
    controller.setRange('30d');
    await new Promise((r) => setTimeout(r, 20));
    expect(controller.state().analytics?.summary.costUsd).toBe(45.0);
    expect(requestedPaths.some((p) => p.includes('range=30d') && p.includes('tzOffsetMinutes=-480'))).toBe(true);

    // Failed refresh sets analyticsError=true while preserving the last successful snapshot
    failAnalytics = true;
    await controller.fetchAnalytics(true);
    expect(controller.state().analyticsError).toBe(true);
    expect(controller.state().analytics?.summary.costUsd).toBe(45.0);

    // Formatting helpers
    expect(formatInsightsCurrency(10, 'USD')).toBe('$10.00');
    expect(formatInsightsCurrency(10, 'USD', 1)).toBe('\u2265$10.00');
    expect(formatInsightsCurrency(0, 'USD', 1)).toBe('\u2014');
    expect(formatInsightsCurrency(10, 'CNY')).toBe('¥72.50');
    expect(formatInsightsCompact(2_400_000)).toBe('2.4M');
    expect(buildUsageAnalyticsRequestPath({
      range: '7d',
      groupBy: 'model',
      provider: 'claude',
      model: null,
      project: '/repo/app',
      tzOffsetMinutes: 0,
    })).toContain('provider=claude');

    controller.dispose();
  });

  it('paints the remembered analytics first, then revalidates without a loading state', async () => {
    const analytics = new Map<string, UsageAnalyticsResponse>();
    const cache = {
      readAnalytics: (key: string) => analytics.get(key) ?? null,
      writeAnalytics: (key: string, value: UsageAnalyticsResponse) => { analytics.set(key, value); },
    };
    const key = (range: '7d' | '30d') => buildUsageAnalyticsRequestPath({ range, groupBy: 'provider', provider: null, model: null, project: null, tzOffsetMinutes: 0 });
    analytics.set(key('7d'), makeAnalytics(3));
    analytics.set(key('30d'), makeAnalytics(30));
    let release!: () => void;
    const gate = new Promise<void>((resolve) => { release = resolve; });
    const send = vi.fn(async (reqPath: string) => {
      if (reqPath.startsWith('/api/usage/analytics')) {
        await gate;
        return makeAnalytics(reqPath.includes('range=30d') ? 31 : 4);
      }
      throw new Error(reqPath);
    });

    const controller = createUsageInsightsController({ send, current: () => true, tzOffsetMinutes: 0, cache });
    expect(controller.state().analytics?.summary.costUsd).toBe(3);

    controller.setActive(true);
    expect(controller.state().analyticsLoading).toBe(false);
    expect(controller.state().analyticsRefreshing).toBe(true);

    controller.setRange('30d');
    expect(controller.state().analytics?.summary.costUsd).toBe(30);
    expect(controller.state().analyticsLoading).toBe(false);

    release();
    await new Promise((r) => setTimeout(r, 20));
    expect(controller.state().analytics?.summary.costUsd).toBe(31);
    expect(analytics.get(key('30d'))?.summary.costUsd).toBe(31);
    controller.dispose();
  });

  it('fills an empty page once the durable cache arrives, but never over a Host answer', () => {
    let cached: UsageAnalyticsResponse | null = null;
    const cache = { readAnalytics: () => cached, writeAnalytics: () => {} };
    const controller = createUsageInsightsController({ send: async () => new Promise(() => {}), current: () => true, cache });
    expect(controller.state().analytics).toBeNull();
    cached = makeAnalytics(9);
    controller.seedFromCache();
    expect(controller.state().analytics?.summary.costUsd).toBe(9);
    cached = makeAnalytics(1);
    controller.seedFromCache();
    expect(controller.state().analytics?.summary.costUsd).toBe(9);
    controller.dispose();
  });

  it('opens mobile Today from the dock, shares live totals and discards yesterday at midnight', async () => {
    vi.useFakeTimers();
    const midnight = new Date(2026, 11, 12).getTime(), id = 'today-page';
    vi.setSystemTime(midnight - 1000);
    const response = (cost: number) => {
      const data = makeAnalytics(cost);
      data.meta = { ...data.meta, range: 'today', startTs: new Date().setHours(0, 0, 0, 0), generatedAt: Date.now(), bucketGranularity: 'hour' };
      return data;
    };
    let cached = response(12);
    publishUsageHeroSummary(summarizeUsageHero(id, cached)!);
    const reads: string[] = [];
    const controller = createUsageInsightsController({
      identityKey: id, initialRange: 'today', current: () => true,
      send: async path => {
        if (!path.startsWith('/api/usage/analytics')) return {};
        reads.push(path);
        return response(Date.now() < midnight ? 18 : 0);
      },
      cache: { readAnalytics: key => key.includes('range=today') ? cached : null, writeAnalytics: (_, data) => { cached = data; } },
    });
    try {
      controller.setActive(true);
      expect(controller.state().range).toBe('today');
      expect(controller.state().analytics?.summary.costUsd).toBe(12);
      expect(reads).toHaveLength(0);
      cached = response(15);
      publishUsageHeroSummary(summarizeUsageHero(id, cached)!);
      expect(controller.state().analytics?.summary.costUsd).toBe(15);
      await controller.fetchAnalytics(true);
      expect(readCachedUsageHeroSummary(id)?.costUsd).toBe(18);
      await vi.advanceTimersByTimeAsync(1000);
      expect(reads).toHaveLength(2);
      expect(reads.every(path => path.includes('range=today'))).toBe(true);
      expect(controller.state().analytics?.summary.costUsd).toBe(0);
      expect(readCachedUsageHeroSummary(id)?.costUsd).toBe(0);
    } finally { controller.dispose(); vi.useRealTimers(); }
  });

  it('uses a single scale for the desktop bar height, gridlines and labels', () => {
    expect(desktopUsageAxis(0, 'sessions', 'USD')).toEqual({ ceiling: 0, labels: ['0'] });
    expect(desktopUsageAxis(1, 'sessions', 'CNY')).toEqual({ ceiling: 1, labels: ['1', '0'] });
    expect(desktopUsageAxis(3, 'sessions', 'USD')).toEqual({ ceiling: 4, labels: ['4', '2', '0'] });
    expect(desktopUsageAxis(0.01 / 7.25, 'cost', 'CNY').labels).toEqual(['¥0.01', '¥0.005', '0']);
    expect(desktopUsageAxis(0.016, 'cost', 'USD').labels).toEqual(['$0.016', '$0.008', '0']);
    for (const currency of ['CNY', 'USD'] as const) {
      for (const max of [1e-9, 0.00004, 0.000175, 0.0018, 0.015, 0.02, 2.46, 157, 9287, 1_234_567]) {
        const { ceiling, labels } = desktopUsageAxis(max, 'cost', currency);
        expect(ceiling).toBeGreaterThanOrEqual(max);
        expect(new Set(labels).size).toBe(3);
        expect(labels.every(label => label.length <= 8)).toBe(true);
        const displayed = ceiling * (currency === 'CNY' ? 7.25 : 1);
        expect(Number(labels[0]!.slice(1)) / displayed).toBeCloseTo(1, 10);
        expect(Number(labels[1]!.slice(1)) / displayed).toBeCloseTo(0.5, 10);
      }
    }
  });

  it('keeps host dates and hours, compacting dates only within a year', () => {
    const week = Array.from({ length: 7 }, (_, i) => ({ ts: i, label: '2026-12-' + String(9 + i).padStart(2, '0') }));
    expect(usageAxisTicks(week, 401, 2).map(t => t.label)).toEqual(['12-09', '12-10', '12-11', '12-12', '12-13', '12-14', '12-15']);
    const calendar = [{ ts: 0, label: '2026-12-31' }, { ts: 1, label: '2027-01-01' }];
    expect(usageAxisTicks(calendar, 401, 2).map(t => t.label)).toEqual(calendar.map(t => t.label));
    expect(usageAxisTicks([{ ts: 0, label: '23:00' }], 120, 2)[0]?.label).toBe('23:00');
    expect(usageAxisTicks(week, 0, 2)).toEqual([]);
  });

  it.each([92, 160, 226, 287.5, 320, 401, 520, 950])('keeps narrow bars and axis labels within a %d point plot', width => {
    for (const [count, preferredGap] of [[7, 2], [24, 2], [30, 2], [90, 2], [7, 10], [24, 3], [30, 3]] as const) {
      const buckets = Array.from({ length: count }, (_, i) => ({ ts: i, label: count === 24 ? String(i).padStart(2, '0') + ':00' : new Date(Date.UTC(2026, 9, 1 + i)).toISOString().slice(0, 10) }));
      const { step, gap, slotWidth, barWidth } = usageBarLayout(width, count, preferredGap);
      expect(barWidth).toBeGreaterThan(0);
      expect(barWidth).toBeLessThanOrEqual(slotWidth);
      const ticks = usageAxisTicks(buckets, width, preferredGap);
      expect(ticks.at(-1)).toMatchObject({ ts: count - 1, isNow: true });
      let right = -6;
      for (const tick of ticks) {
        expect(tick.left).toBeGreaterThanOrEqual(right + 6 - 1e-8);
        right = tick.left + tick.width;
        expect(right).toBeLessThanOrEqual(width + 1e-8);
        const center = tick.ts * step + slotWidth / 2;
        expect(center).toBeGreaterThanOrEqual(tick.left);
        expect(center).toBeLessThanOrEqual(right);
      }
      for (let i = 0; i < count; i++) {
        const center = i * step + slotWidth / 2;
        expect(center - barWidth / 2).toBeGreaterThanOrEqual(-1e-8);
        expect(center + barWidth / 2).toBeLessThanOrEqual(width + 1e-8);
        expect(resolveScrubSlotIndex(center, width, count, gap)).toBe(i);
      }
    }
  });

  it.each([160, 212, 286.5, 350, 720])('keeps all 90 selectable mobile days and the first-day peak at width %d', width => {
    const daily = makeAnalytics().buckets[0]!;
    const buckets = Array.from({ length: 90 }, (_, index) => {
      const ts = Date.UTC(2026, 9, 1 + index);
      return { ...daily, ts, label: new Date(ts).toISOString().slice(0, 10), totalCostUsd: index ? 0 : 19 };
    });
    const full = mobileSpendLayout(buckets, width);
    expect(full.peak).toBe(19);
    const recent = mobileSpendLayout(buckets.slice(-30), width);
    expect(recent.peak).toBe(0);
    expect(recent.ticks[0]?.ts).toBe(buckets[60]!.ts);
    expect(full.ticks[0]).toMatchObject({ ts: buckets[0]!.ts, label: '10-01' });
    expect(full.ticks.at(-1)).toMatchObject({ ts: buckets[89]!.ts, label: '12-29' });
    expect(full.barWidth).toBeGreaterThan(0);
    expect(full.barWidth * 1.16).toBeLessThanOrEqual(full.slotWidth);
    expect(full.step * 89 + full.slotWidth).toBeCloseTo(width, 8);
    expect(resolveScrubSlotIndex(0, width, 90, full.gap)).toBe(0);
    expect(resolveScrubSlotIndex(width, width, 90, full.gap)).toBe(89);
    for (let i = 0; i < buckets.length; i++) {
      const center = i * full.step + full.slotWidth / 2;
      expect(resolveScrubSlotIndex(center, width, 90, full.gap)).toBe(i);
    }
    full.ticks.forEach((tick, i) => {
      if (i) expect(tick.left).toBeGreaterThanOrEqual(full.ticks[i - 1]!.left + full.ticks[i - 1]!.width + 6 - 1e-8);
    });
  });

  it('distinguishes empty chart windows, free records and unknown prices for all and solo series', () => {
    const blank = { ...makeAnalytics(0).buckets[0]!, sessions: 0, turns: 0, totalTokens: 0, breakdown: {} };
    const cost = (usd: number, missing?: number) => formatInsightsCurrency(usd, 'USD', missing);
    expect(zeroUsageLabel([], 'empty', cost)).toBe('empty');
    expect(zeroUsageLabel([blank], 'empty', cost)).toBe('empty');
    for (const field of ['sessions', 'turns', 'totalTokens']) {
      const free = { ...blank, [field]: 1 };
      expect(zeroUsageLabel([blank, free], 'empty', cost)).toBe('$0.00');
      expect(zeroUsageLabel([free, { ...free, unpricedCalls: 1 }], 'empty', cost)).toBe('—');
    }
    const cell = { costUsd: 0, sessions: 0, turns: 0, tokens: 1 };
    const mixed = { ...blank, unpricedCalls: 1, breakdown: { free: cell, unknown: { ...cell, unpricedCalls: 1 } } };
    expect(zeroUsageLabel([mixed], 'empty', cost, 'free')).toBe('$0.00');
    expect(zeroUsageLabel([mixed], 'empty', cost, 'unknown')).toBe('—');
    expect(zeroUsageLabel([mixed], 'empty', cost, 'missing')).toBe('empty');
    expect(hasSpendShares({ costUsd: 0 })).toBe(false);
    expect(hasSpendShares({ costUsd: 1, unpricedCalls: 1 })).toBe(false);
    expect(hasSpendShares({ costUsd: 1, unpricedCalls: 0 })).toBe(true);
    expect(formatInsightsShare(null)).toBe('—');
    expect(formatInsightsShare(0)).toBe('0%');
  });

  it('preserves missing prices in daily totals, peak comparisons and the usage orb', () => {
    const incomplete = { costUsd: 0, unpricedCalls: 1 };
    const unknown = usagePeakCost([incomplete]);
    expect(formatInsightsCurrency(unknown.costUsd, 'USD', unknown.unpricedCalls)).toBe('—');
    const peak = usagePeakCost([{ costUsd: 10 }, incomplete, { costUsd: 4 }]);
    expect(formatInsightsCurrency(peak.costUsd, 'USD', peak.unpricedCalls)).toBe('≥$10.00');
    const today = makeAnalytics(0);
    today.meta.range = 'today';
    today.meta.startTs = new Date().setHours(0, 0, 0, 0);
    today.summary.unpricedCalls = 1;
    const hero = summarizeUsageHero('today-unpriced', today)!;
    expect(formatInsightsCompactOrbCurrency(hero.costUsd, 'USD', hero.unpricedCalls)).toBe('—');
    expect(formatInsightsCompactOrbCurrency(12, 'USD', 1)).toBe('≥$12');
    expect(formatInsightsCompactOrbCurrency(0, 'USD', 0)).toBe('$0');
    expect(formatInsightsCompactOrbCurrency(0.00004, 'USD', 1)).toBe('>$0');
    expect(formatInsightsCurrency(0.00004, 'USD', 1)).toBe('>$0');
    expect(formatInsightsCurrency(0.00004, 'USD')).toBe('<$0.0001');
    expect(formatInsightsCurrency(0.016, 'USD', 1)).toBe('≥$0.01');
    expect(formatInsightsCurrency(0.016, 'USD')).toBe('$0.02');
    expect(formatInsightsCurrency(0.29, 'USD', 1)).toBe('≥$0.29');
    expect(formatInsightsCurrency(0.016, 'CNY', 1)).toBe('≥¥0.11');
    expect(formatInsightsCurrency(0.00999, 'USD', 1)).toBe('≥$0.0099');
    expect(formatInsightsCurrency(112.99, 'USD', 1)).toBe('≥$112.9');
    expect(formatInsightsCompactOrbCurrency(0.016, 'USD', 1)).toBe('>$0');
    expect(formatInsightsCompactOrbCurrency(0.09, 'USD', 1)).toBe('>$0');
    expect(formatInsightsCompactOrbCurrency(0.99, 'USD', 1)).toBe('≥$0.9');
    expect(formatInsightsCompactOrbCurrency(999.9, 'USD', 1)).toBe('≥$999');
    expect(formatInsightsCompactOrbCurrency(1999, 'USD', 1)).toBe('≥$1.9K');
    expect(formatInsightsCompactOrbCurrency(1_999_999, 'USD', 1)).toBe('≥$1.9M');
  });

  it('keeps the local-day orb amount when refreshing rolling 24h details', async () => {
    const identityKey = 'rolling-test', today = makeAnalytics(12), rolling = makeAnalytics(240);
    today.meta.range = 'today';
    today.meta.startTs = new Date().setHours(0, 0, 0, 0);
    rolling.meta.range = '24h';
    publishUsageHeroSummary(summarizeUsageHero(identityKey, today)!);
    const controller = createUsageInsightsController({ identityKey, current: () => true, send: async () => rolling });
    controller.setRange('24h');
    await controller.fetchAnalytics(true);
    expect(controller.state().analytics?.summary.costUsd).toBe(240);
    expect(readCachedUsageHeroSummary(identityKey)?.costUsd).toBe(12);
    controller.dispose();
  });

  it('updates the orb from midnight through the current hour only on unfiltered live detail reads', async () => {
    vi.useFakeTimers();
    const id = 'detail-day', midnight = new Date(2026, 11, 12).getTime(), hour = 3_600_000;
    vi.setSystemTime(midnight + 3 * hour + 19 * 60_000);
    const data = makeAnalytics(422);
    data.meta = { ...data.meta, range: '24h', bucketGranularity: 'hour', startTs: midnight - 20 * hour, endTs: midnight + 4 * hour, generatedAt: Date.now() };
    data.buckets = Array.from({ length: 24 }, (_, i) => ({ ...data.buckets[0], ts: data.meta.startTs + i * hour, totalCostUsd: i < 20 ? 18.65 : [9, 12, 24, 4][i - 20], totalTokens: 100 }));
    data.buckets[19].unpricedCalls = 7;
    data.buckets[20].unpricedCalls = 1;
    data.buckets[23].unpricedCalls = 2;
    const controller = createUsageInsightsController({ identityKey: id, current: () => true, send: async () => data });
    try {
      controller.setRange('24h');
      await controller.fetchAnalytics(true);
      expect(readCachedUsageHeroSummary(id)).toMatchObject({ costUsd: 49, totalTokens: 400, unpricedCalls: 3 });
      controller.setProvider('filtered');
      data.buckets[23].totalCostUsd = 0;
      await controller.fetchAnalytics(true);
      expect(readCachedUsageHeroSummary(id)?.costUsd).toBe(49);
    } finally { controller.dispose(); vi.useRealTimers(); }
  });

  it('rejects yesterday’s persisted today response and retires a fresh summary at midnight', () => {
    vi.useFakeTimers();
    try {
      const midnight = new Date(2026, 11, 12).getTime(), yesterday = makeAnalytics(240);
      vi.setSystemTime(midnight - 1000);
      yesterday.meta.range = 'today';
      yesterday.meta.startTs = new Date().setHours(0, 0, 0, 0);
      publishUsageHeroSummary(summarizeUsageHero('overnight', yesterday)!);
      vi.setSystemTime(midnight);
      expect(readCachedUsageHeroSummary('overnight')).toBeNull();
      expect(summarizeUsageHero('overnight', yesterday, 0)).toBeNull();
    } finally { vi.useRealTimers(); }
  });

  it('reloads the visible orb at midnight even with an outstanding request from yesterday', async () => {
    const core = await import('./usage-insights-core'), kit = await import('./kit');
    const midnight = new Date(2026, 11, 12).getTime(), id = 'midnight-flight';
    const yesterday = makeAnalytics(240), today = makeAnalytics(0);
    yesterday.meta.range = today.meta.range = 'today';
    yesterday.meta.startTs = new Date(2026, 11, 11).getTime();
    today.meta.startTs = midnight;
    let finish!: (value: UsageAnalyticsResponse) => void;
    const pending = new Promise<UsageAnalyticsResponse>(resolve => { finish = resolve; });
    const request = vi.fn().mockReturnValueOnce(pending).mockResolvedValue(today), write = vi.fn();
    const cleanups: Array<() => void> = [];
    const modules: Record<string, unknown> = {
      nsh: { nativeComponent: () => 'Glass', platform: { os: 'ios', version: '26' }, reduceMotion: () => true, colorScheme: () => 'dark',
        cleanup: (fn: () => void) => cleanups.push(fn), computed: (fn: unknown) => fn, effect: (fn: () => void) => fn(), untracked: (fn: () => unknown) => fn(), token: () => '' },
      './kit': { ...kit, createActive: (fn: unknown) => fn }, './usage-insights-core': core,
      './state': { app: { connection: () => id, online: () => true, runtimeScope: () => 1 }, epoch: () => 1, captureHostOperation: () => ({ current: () => true, request }) },
      './usage-insights-cache': { usageHostCacheKey: () => id, loadUsageInsightsCache: async () => {}, readCachedUsageAnalytics: () => yesterday, writeCachedUsageAnalytics: write },
      './usage-currency': { loadUsageCurrencyPreference: () => {}, usageDisplayCurrency: () => 'USD' }, './i18n': { t: () => '' },
    };
    const exports = {} as typeof import('./usage-dock-bar');
    vi.useFakeTimers();
    try {
      vi.setSystemTime(midnight - 1000);
      vm.runInNewContext(ts.transpileModule(readFileSync(path.join(root, 'usage-dock-bar.tsx'), 'utf8'), {
        compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2023, jsx: ts.JsxEmit.React, jsxFactory: 'jsx' },
      }).outputText, { exports, Date, jsx: () => null, If: 'If', Each: 'Each', require: (key: string) => modules[key] ?? {} });
      exports.UsageDockBar({ active: true, selected: false, onSelect: () => {} });
      await vi.advanceTimersByTimeAsync(999);
      expect(readCachedUsageHeroSummary(id)?.costUsd).toBe(240);
      expect(request).toHaveBeenCalledTimes(1);
      await vi.advanceTimersByTimeAsync(301);
      expect(request).toHaveBeenCalledTimes(2);
      expect(request.mock.calls[1][0]).toContain('range=today');
      finish(yesterday);
      await vi.advanceTimersByTimeAsync(0);
      expect(readCachedUsageHeroSummary(id)?.costUsd).toBe(0);
      expect(write).toHaveBeenCalledTimes(1);
      const later = makeAnalytics(9);
      later.meta = { ...today.meta, generatedAt: Date.now() + 60_000 };
      request.mockResolvedValue(later);
      await vi.advanceTimersByTimeAsync(60_300);
      expect(request).toHaveBeenCalledTimes(3);
      expect(readCachedUsageHeroSummary(id)?.costUsd).toBe(9);
      publishUsageHeroSummary(summarizeUsageHero(id, today)!);
      expect(readCachedUsageHeroSummary(id)?.costUsd).toBe(9);
    } finally { cleanups.forEach(fn => fn()); vi.useRealTimers(); }
  });

  it('summarizes today’s spend for the circular Usage Tab orb and isolates cache by Host identity', () => {
    const analytics = makeAnalytics(440);
    analytics.meta.range = 'today';
    analytics.meta.startTs = new Date().setHours(0, 0, 0, 0);
    const summary = summarizeUsageHero('host-a', analytics, 1_000);
    expect(summary).toEqual({
      identityKey: 'host-a',
      startTs: analytics.meta.startTs,
      generatedAt: analytics.meta.generatedAt,
      fetchedAt: 1_000,
      hasAnalytics: true,
      costUsd: 440,
      totalTokens: 2_400_000,
    });

    publishUsageHeroSummary(summary!);
    expect(readCachedUsageHeroSummary('host-a')?.costUsd).toBe(440);
    expect(readCachedUsageHeroSummary('host-other')).toBeNull();

    // High daily spend abbreviation across all tiers (always <= 5 chars)
    expect(formatInsightsCompactOrbCurrency(0, 'CNY')).toBe('¥0');
    expect(formatInsightsCompactOrbCurrency(0.5, 'USD')).toBe('$0.5');
    expect(formatInsightsCompactOrbCurrency(26.84, 'CNY')).toBe('¥195');
    expect(formatInsightsCompactOrbCurrency(440, 'CNY')).toBe('¥3.2K');
    expect(formatInsightsCompactOrbCurrency(1_800, 'CNY')).toBe('¥13K');
    expect(formatInsightsCompactOrbCurrency(440, 'USD')).toBe('$440');
    expect(formatInsightsCompactOrbCurrency(1_800, 'USD')).toBe('$1.8K');
    expect(formatInsightsCompactOrbCurrency(210_000, 'CNY')).toBe('¥1.5M');

    const bucket = (ts: number, breakdown: Record<string, number>) => ({
      ts, label: String(ts), totalCostUsd: 0, totalTokens: 0, inputTokens: 0, outputTokens: 0, reasoningTokens: 0,
      cacheReadTokens: 0, cacheWriteTokens: 0, sessions: 0, turns: 0,
      breakdown: Object.fromEntries(Object.entries(breakdown).map(([key, costUsd]) => [key, { costUsd, tokens: 0, sessions: 0, turns: 0 }])),
    });
    const shares = summarizeSeriesShares(
      [bucket(1, { anthropic: 3, openai: 1 }), bucket(2, { anthropic: 3 })],
      [{ key: 'anthropic', label: 'Anthropic' }, { key: 'openai', label: 'OpenAI' }],
    );
    expect(shares.map((item) => [item.key, item.costUsd, item.share])).toEqual([['anthropic', 6, 6 / 7], ['openai', 1, 1 / 7]]);
    expect(summarizeSeriesShares([bucket(1, { total: 5 })], [{ key: 'total', label: 'Total' }])).toEqual([]);

    // The in-page currency choice overrides the language default for the orb too.
    expect(resolveUsageDisplayCurrency('en-US', null)).toBe('USD');
    expect(resolveUsageDisplayCurrency('zh-CN', null)).toBe('CNY');
    expect(resolveUsageDisplayCurrency('en-US', 'CNY')).toBe('CNY');
    expect(resolveUsageDisplayCurrency('zh-TW', 'USD')).toBe('USD');

    expect(resolveUsageOrbTone(null, false)).toBe('idle');
    expect(resolveUsageOrbTone(0, true)).toBe('calm');
    expect(resolveUsageOrbTone(49.9, true)).toBe('calm');
    expect(resolveUsageOrbTone(50, true)).toBe('active');
    expect(resolveUsageOrbTone(249.9, true)).toBe('active');
    expect(resolveUsageOrbTone(440, true)).toBe('warm');
    expect(resolveUsageOrbTone(650, true)).toBe('peak');
    expect(resolveUsageOrbTone(1_800, true)).toBe('peak');
  });

  it('resolves horizontal bar and heatmap scrub coordinates across gaps, edges, and week padding', () => {
    // 4 bars across 106pt with 2pt gaps -> each slot is 25pt wide, step is 27pt
    expect(resolveScrubSlotIndex(-20, 106, 4, 2)).toBe(0);
    expect(resolveScrubSlotIndex(0, 106, 4, 2)).toBe(0);
    expect(resolveScrubSlotIndex(25.5, 106, 4, 2)).toBe(0);
    expect(resolveScrubSlotIndex(26.5, 106, 4, 2)).toBe(1);
    expect(resolveScrubSlotIndex(53.5, 106, 4, 2)).toBe(2);
    expect(resolveScrubSlotIndex(106, 106, 4, 2)).toBe(3);
    expect(resolveScrubSlotIndex(150, 106, 4, 2)).toBe(3);
    expect(resolveScrubSlotIndex(10, 0, 4, 2)).toBeNull();
    expect(resolveScrubSlotIndex(10, 100, 0, 2)).toBeNull();

    // Heatmap cell resolution: 10pt cells + 2pt gaps -> 12pt step
    expect(resolveHeatmapGridCell(10.5, 22.5, 10, 2, 5, 7, false)).toEqual({ column: 0, row: 1 });
    expect(resolveHeatmapGridCell(11.5, 23.5, 10, 2, 5, 7, false)).toEqual({ column: 1, row: 2 });
    expect(resolveHeatmapGridCell(-10, 100, 10, 2, 5, 7, false)).toBeNull();
    expect(resolveHeatmapGridCell(-10, 100, 10, 2, 5, 7, true)).toEqual({ column: 0, row: 6 });
    expect(resolveHeatmapGridCell(999, -5, 10, 2, 5, 7, true)).toEqual({ column: 4, row: 0 });

    // Week padding fallback during scrubbing vs strict tap
    const weeks = [
      [null, null, '2026-01-01', '2026-01-02', '2026-01-03', '2026-01-04', '2026-01-05'],
      ['2026-01-06', '2026-01-07', null, null, null, null, null],
    ];
    expect(resolveHeatmapWeekDay(weeks, 0, 0, false)).toBeNull();
    expect(resolveHeatmapWeekDay(weeks, 0, 0, true)).toBe('2026-01-01');
    expect(resolveHeatmapWeekDay(weeks, 1, 6, false)).toBeNull();
    expect(resolveHeatmapWeekDay(weeks, 1, 6, true)).toBe('2026-01-07');
    expect(resolveHeatmapWeekDay(weeks, 0, 4, false)).toBe('2026-01-03');
  });

  it('keeps hero spend untruncated and wires drag-to-scrub on NSH spend bar and heatmap charts', () => {
    const source = readFileSync(path.join(root, 'usage-insights.tsx'), 'utf8');
    const heroSpendBlock = source.match(/testID="usage-insights-hero-spend"[\s\S]*?>/)?.[0] ?? '';
    expect(heroSpendBlock).toContain('flex: 1');
    expect(heroSpendBlock).toContain('minWidth: 0');
    expect(heroSpendBlock).not.toContain('numberOfLines: 1');
    expect(heroSpendBlock).toContain('letterSpacing: androidUsage ? 0 : -1.2');
    expect(source).toContain('testID="usage-insights-spend-plot"');
    expect(source).toContain('const visibleBuckets = props.buckets;');
    expect(source).toContain('mobileSpendLayout(visibleBuckets(), plot.width())');
    expect(source).toContain('...pan.panHandlers');
    expect(source).toContain('...yearPan.panHandlers');
    expect(source).toContain('panActivation={visibleBuckets().length > 0 ? { activeOffsetX: 6, failOffsetY: 10 } : undefined}');
    expect(source).toContain('panActivation={{ activeOffsetX: 6, failOffsetY: 10 }}');
  });

  it('uses shared semantic brand/fallback series colors across mobile and desktop NSH usage panels', () => {
    const mobile = readFileSync(path.join(root, 'usage-insights.tsx'), 'utf8');
    const desktop = readFileSync(path.join(root, 'desktop-usage.tsx'), 'utf8');

    expect(mobile).toContain('resolveUsageSeriesSwatch');
    expect(mobile).toContain('buildModelProviderIndex');
    expect(mobile).not.toContain('u().gradients[index % 5]');

    expect(desktop).toContain('resolveUsageSeriesSwatch');
    expect(desktop).toContain('buildModelProviderIndex');
    expect(desktop).not.toContain('seriesGradient(idx + 2)');
    expect(desktop).not.toContain('seriesGradient(idx)');
  });
});
