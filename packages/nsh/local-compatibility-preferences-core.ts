export type IosNativeUiPreference = Readonly<{ iosNativeUiEnabled: boolean }>;
export type LocalPreferenceOwner<T> = { snapshot(): Readonly<T> | null; load(): Promise<Readonly<T>>; save(value: T): Promise<Readonly<T>>; dispose(): void };
type StoragePort = { get(key: string): Promise<string | null>; set(key: string, value: string): Promise<unknown> };
export const iosNativeUiPreferenceKey = 'ios-native-ui-compat-v1';

function record(raw: string | null, field: string): Record<string, unknown> {
  const parsed: unknown = raw === null ? {} : JSON.parse(raw);
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed) || Object.keys(parsed).some(k => k !== field)) throw new Error('local_preference_invalid');
  return parsed as Record<string, unknown>;
}
const ios = (v: unknown): IosNativeUiPreference => { if (typeof v !== 'boolean') throw new Error('local_preference_invalid'); return Object.freeze({ iosNativeUiEnabled: v }); };

/** One coordinator per Storage adapter, not per page. A replaced owner retires
 * its callbacks immediately; its already dispatched disk write cannot be undone. */
export function createLocalCompatibilityPreferences(storage: StoragePort) {
  const flights = new Map<string, Promise<unknown>>(), owners = new Map<string, symbol>();
  const serialize = <T>(key: string, work: () => Promise<T>): Promise<T> => {
    const next = (flights.get(key) ?? Promise.resolve()).then(work, work);
    flights.set(key, next);
    const release = () => { if (flights.get(key) === next) flights.delete(key); };
    void next.then(release, release);
    return next;
  };
  function open<T>(key: string, input: { current(): boolean; changed(value: Readonly<T>): void }, decode: (raw: string | null) => Readonly<T>, normalize: (value: T) => Readonly<T>): LocalPreferenceOwner<T> {
    const { current: admitted, changed } = input;
    if (!admitted()) throw new Error('local_preference_stale');
    const ticket = Symbol(); owners.set(key, ticket);
    let alive = true, value: Readonly<T> | null = null;
    const current = () => alive && owners.get(key) === ticket && admitted(), assertCurrent = () => { if (!current()) throw new Error('local_preference_stale'); };
    async function read() {
      let raw: string | null;
      try {
        raw = await storage.get(key);
      } catch { assertCurrent(); throw new Error('local_preference_read_failed'); }
      assertCurrent();
      try { return decode(raw); } catch { throw new Error('local_preference_invalid'); }
    }
    const publish = (next: Readonly<T>) => { assertCurrent(); value = next; changed(next); return next; };
    return {
      snapshot: () => current() ? value : null,
      load: () => serialize(key, async () => { assertCurrent(); return publish(await read()); }),
      save: submitted => {
        // Capture and normalize before queuing, never retain the caller's draft object.
        let next: Readonly<T>;
        try { assertCurrent(); next = normalize(submitted); } catch (cause) { return Promise.reject(cause); }
        return serialize(key, async () => {
          assertCurrent();
          // Even a cold save must not overwrite a corrupt or unread old record.
          await read(); assertCurrent();
          try { await storage.set(key, JSON.stringify(next)); } catch { assertCurrent(); throw new Error('local_preference_write_failed'); }
          return publish(next);
        });
      },
      dispose() { alive = false; if (owners.get(key) === ticket) owners.delete(key); },
    };
  }
  return {
    openIosNativeUi(input: { current(): boolean; changed(value: IosNativeUiPreference): void }): LocalPreferenceOwner<IosNativeUiPreference> {
      return open(iosNativeUiPreferenceKey, input, raw => { const s = record(raw, 'iosNativeUiEnabled'); return ios(s.iosNativeUiEnabled === undefined ? false : s.iosNativeUiEnabled); }, v => ios(v.iosNativeUiEnabled));
    },
  };
}
