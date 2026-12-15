import { unique } from 'radashi';

import { createNativeCatalogCache, nativeCatalogCache } from './catalog-cache';
import { persistCatalogPreferences, persistCatalogProviders } from './catalog-persistence';
import { modelCost, modelHasReasoning, modelHasToolCall, modelReleased, normalizeModelModalities, pickerPreferences, preferenceUpdate, rawModelVariants, type ModelRef } from './chat-models-helpers';
import { t } from './i18n';
import { createStore } from './kit/store';
import { list, record, text, unwrap, type Row } from './model';
import { query, type request } from './runtime';

type Providers = { providers: Row[]; partial: boolean; complete: boolean };
const catalogKey = (scope: string | undefined, directory: string, domain: string) => JSON.stringify([scope ?? null, domain === 'preferences' ? null : directory, domain]);

function sameJsonValue(a: unknown, b: unknown): boolean {
  if (Object.is(a, b)) return true;
  if (a === null || b === null || typeof a !== 'object' || typeof b !== 'object') return false;
  if (Array.isArray(a)) {
    if (!Array.isArray(b) || a.length !== b.length) return false;
    for (let i = 0; i < a.length; i++) if (!sameJsonValue(a[i], b[i])) return false;
    return true;
  }
  if (Array.isArray(b)) return false;
  const recA = a as Record<string, unknown>, recB = b as Record<string, unknown>;
  const keysA = Object.keys(recA), keysB = Object.keys(recB);
  if (keysA.length !== keysB.length) return false;
  for (let i = 0; i < keysA.length; i++) {
    const k = keysA[i]!;
    if (!Object.prototype.hasOwnProperty.call(recB, k) || !sameJsonValue(recA[k], recB[k])) return false;
  }
  return true;
}

function sameVariantSet(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  const keysA = rawModelVariants(a), keysB = rawModelVariants(b);
  if (keysA.length !== keysB.length) return false;
  if (keysA.length === 0) return true;
  const setB = new Set(keysB);
  for (let i = 0; i < keysA.length; i++) if (!setB.has(keysA[i]!)) return false;
  return true;
}

function sameModalityMap(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  const ra = normalizeModelModalities(a), rb = normalizeModelModalities(b);
  if (!ra || !rb) return !ra && !rb;
  return ra.text === rb.text && ra.image === rb.image && ra.video === rb.video && ra.audio === rb.audio && ra.pdf === rb.pdf;
}

function sameProviderModel(a: Row, b: Row): boolean {
  if (a === b) return true;
  if (
    a.id !== b.id || a.name !== b.name || a.displayName !== b.displayName || a.label !== b.label ||
    a.status !== b.status || a.release_date !== b.release_date || a.hidden !== b.hidden || modelReleased(a) !== modelReleased(b)
  ) return false;
  const limA = a.limit as Row | undefined, limB = b.limit as Row | undefined;
  if (limA !== limB && (limA?.context !== limB?.context || limA?.output !== limB?.output)) return false;
  const capA = a.capabilities as Row | undefined, capB = b.capabilities as Row | undefined;
  if (capA !== capB || a.modalities !== b.modalities) {
    if (modelHasToolCall(a) !== modelHasToolCall(b) || modelHasReasoning(a) !== modelHasReasoning(b)) return false;
    const modA = a.modalities as Row | undefined, modB = b.modalities as Row | undefined;
    if (!sameModalityMap(capA?.input ?? modA?.input, capB?.input ?? modB?.input) || !sameModalityMap(capA?.output ?? modA?.output, capB?.output ?? modB?.output)) return false;
  }
  const costA = modelCost(a), costB = modelCost(b);
  if (costA?.input !== costB?.input || costA?.output !== costB?.output) return false;
  return sameVariantSet(a.variants, b.variants);
}

function sameProviderCatalog(a: readonly Row[], b: readonly Row[]): boolean {
  if (a === b) return true;
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    const pA = a[i]!, pB = b[i]!;
    if (pA === pB) continue;
    if (pA.id !== pB.id || pA.name !== pB.name || pA.logo !== pB.logo) return false;
    const mA = pA.models as Record<string, unknown> | undefined, mB = pB.models as Record<string, unknown> | undefined;
    if (mA === mB) continue;
    if (!mA || !mB || typeof mA !== 'object' || typeof mB !== 'object') return false;
    const keysA = Object.keys(mA), keysB = Object.keys(mB);
    if (keysA.length !== keysB.length) return false;
    for (let j = 0; j < keysA.length; j++) {
      const k = keysA[j]!;
      const valB = mB[k];
      if (valB === undefined && !Object.prototype.hasOwnProperty.call(mB, k)) return false;
      const valA = mA[k];
      if (valA === valB) continue;
      if (!valA || !valB || typeof valA !== 'object' || typeof valB !== 'object') return false;
      if (!sameProviderModel(valA as Row, valB as Row)) return false;
    }
  }
  return true;
}

/** Providers a scoped picker already confirmed for this directory; never reads the Host. */
export const peekNewSessionProviders = (directory: string, scope: string | undefined): Row[] =>
  scope ? nativeCatalogCache.peek<Providers>(catalogKey(scope, directory, 'providers'))?.providers ?? [] : [];

/** Publishes a complete catalog another reader already fetched; partial or invalid bodies never enter the picker cache. */
export function rememberNewSessionProviders(directory: string, scope: string | undefined, body: Row) {
  if (!scope || body.schemaVersion !== 1 || body.ok === false || body.failed === true || body.partial === true || body.complete === false || !Array.isArray(body.providers)) return;
  const providers = list(body.providers);
  nativeCatalogCache.write<Providers>(catalogKey(scope, directory, 'providers'), { providers, partial: false, complete: true });
  persistCatalogProviders(scope, directory, providers);
}

/** One present picker owns its reads. No session reads or selection mutations. */
export function createNewSessionCatalog(directory: string, current: () => boolean, send: typeof request, scope?: string) {
  const cache = scope ? nativeCatalogCache : createNativeCatalogCache();
  const key = (domain: string) => catalogKey(scope, directory, domain);
  const seed = cache.peek<Providers>(key('providers')), saved = cache.peek<Row>(key('preferences'));
  const populated = (rows: Row[]) => rows.some(provider => Object.keys(record(provider.models)).length > 0);
  const pickPreferences = (value: Row): Row => Object.fromEntries(['favoriteModels', 'recentModels', 'hiddenModels', 'providerOrder', 'hiddenProviders', 'providerModelOrder'].filter(k => value[k] !== undefined).map(k => [k, value[k]]));
  const [state, setState] = createStore({
    providers: (seed?.providers ?? []) as Row[], preferences: (saved ?? {}) as Row,
    providersReady: !!seed && (seed.complete || populated(seed.providers)), preferencesReady: !!saved,
    busy: false, refreshing: false, error: '', partial: seed?.partial ?? false, resolved: false,
  });
  let alive = true, serial = 0;
  const ready = (mode: 'model' | 'preferences') => mode === 'model' ? state.providersReady() && state.preferencesReady() : state.preferencesReady();

  function syncFromCache() {
    if (!alive) return;
    const patch: Partial<ReturnType<typeof setState.peek>> = {};
    const nextSeed = !state.providersReady() ? cache.peek<Providers>(key('providers')) : undefined;
    if (nextSeed && (nextSeed.complete || populated(nextSeed.providers))) Object.assign(patch, { providers: nextSeed.providers, partial: nextSeed.partial, providersReady: true });
    const nextSaved = !state.preferencesReady() ? cache.peek<Row>(key('preferences')) : undefined;
    if (nextSaved) Object.assign(patch, { preferences: nextSaved, preferencesReady: true });
    if (Object.keys(patch).length) setState(patch);
  }
  function setPreferences(value: Row) {
    // Never retain the full settings response (it can contain unrelated secrets).
    const picked = pickPreferences(value);
    cache.write<Row>(key('preferences'), picked); persistCatalogPreferences(scope, picked);
    setState({ preferences: picked, preferencesReady: true });
  }
  async function persistPreference(kind: 'favorite' | 'recent', model: ModelRef, validOverride?: () => boolean, sendOverride?: typeof send) {
    const check = validOverride ?? current, req = sendOverride ?? send;
    if ((!validOverride && !alive) || !check()) return;
    const ticket = serial, valid = () => (validOverride ? check() : alive && ticket === serial && check()), path = '/api/config/settings';
    const latest = pickerPreferences(await req(path));
    if (!valid()) return;
    if (!latest || latest.failed === true || latest.partial === true || latest.complete === false) throw new Error('new-session-invalid-settings');
    const patch = preferenceUpdate(latest, kind, model), response = record(await req(path, 'PUT', patch));
    if (!valid()) return;
    if (response.ok === false || response.success === false) throw new Error(t('assistants.composer.selectionSaveFailed'));
    setPreferences({ ...latest, ...patch });
  }
  async function load(mode: 'model' | 'preferences') {
    if (!alive || !current()) return;
    syncFromCache();
    const ticket = ++serial, valid = () => alive && ticket === serial && current(), isReady = ready(mode), failures: string[] = [];
    setState({ resolved: isReady, busy: !isReady, refreshing: true, error: '' });
    const apply = async <T>(domain: string, read: (previous: T | undefined) => Promise<T>, publish: (value: T) => void) => {
      try { const value = await cache.refresh(key(domain), read); if (valid()) { publish(value); const done = ready(mode); setState({ resolved: done, busy: !done }); } }
      catch (failure) { if (valid()) { failures.push(failure instanceof Error ? failure.message : 'new-session-catalog-failed'); setState('error', unique(failures).join('\n')); } }
    };
    const loadPreferences = () => apply<Row>('preferences', async previous => {
      const value = pickerPreferences(await send('/api/config/settings'));
      if (!value || value.failed === true || value.partial === true || value.complete === false) throw new Error('new-session-invalid-settings');
      const picked = pickPreferences(value);
      if (previous && sameJsonValue(previous, picked)) return previous;
      persistCatalogPreferences(scope, picked); return picked;
    }, value => {
      const patch: Partial<ReturnType<typeof setState.peek>> = {};
      if (!sameJsonValue(state.preferences(), value)) patch.preferences = value;
      if (!state.preferencesReady()) patch.preferencesReady = true;
      if (Object.keys(patch).length) setState(patch);
    });
    try {
      if (mode === 'preferences') await loadPreferences();
      else await Promise.all([
        apply<Providers>('providers', async previous => {
          const body = record(await send(directory ? `/api/config/catalog/providers?${query(directory)}` : '/api/config/catalog/providers'));
          if (body.schemaVersion !== 1 || body.ok === false || body.failed === true || !Array.isArray(body.providers)) throw new Error('new-session-invalid-model-catalog');
          const partial = body.partial === true || body.complete === false, retainComplete = partial && previous?.complete && populated(previous.providers);
          const rawProviders = retainComplete ? previous.providers : list(body.providers);
          const unchanged = !!previous && previous.partial === partial && previous.complete === (!partial || retainComplete === true) && sameProviderCatalog(previous.providers, rawProviders);
          if (unchanged) return previous;
          const next: Providers = { providers: rawProviders, partial, complete: !partial || retainComplete === true };
          if (!partial) persistCatalogProviders(scope, directory, next.providers);
          return next;
        }, value => {
          const nextReady = value.complete || populated(value.providers);
          const patch: Partial<ReturnType<typeof setState.peek>> = {};
          if (!sameProviderCatalog(state.providers(), value.providers)) patch.providers = value.providers;
          if (state.partial() !== value.partial) patch.partial = value.partial;
          if (state.providersReady() !== nextReady) patch.providersReady = nextReady;
          if (Object.keys(patch).length) setState(patch);
        }),
        loadPreferences(),
      ]);
    } finally {
      // Never leave `busy` or `refreshing` stuck when a background transition retires `current()` mid-flight.
      if (alive && ticket === serial) setState({ busy: false, refreshing: false });
    }
  }
  return { ...state, syncFromCache, setPreferences, persistPreference, load, dispose: () => { alive = false; serial++; } };
}
