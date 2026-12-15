import type { SettingsRequestLane } from './settings-protocol';

type Entry = { id: string; directory: string; revision: number; change: string };
type Snapshot = { revision: number; protectedIDs: string[] };
type Store = {
  getItem(key: string): Promise<string | null>;
  setItem(key: string, value: string): Promise<void>;
};
type Inspect = (host: string, entry: Entry) => Promise<boolean>;
const path = '/api/session/retention/drafts';
const integer = (value: unknown) => Number.isSafeInteger(value) && Number(value) >= 0;
const validID = (id: unknown) => typeof id === 'string' && !!id.trim();
const partition = (host: string, authorization: string) =>
  'nsh:chat-draft:v1:retention:' + encodeURIComponent(JSON.stringify([host, authorization]));

function snapshot(value: unknown): Snapshot {
  const row = value as Partial<Snapshot> | null;
  const ids = row?.protectedIDs;
  if (!integer(row?.revision) || !Array.isArray(ids) || ids.length > 4096 || !ids.every(validID)
      || new Set(ids).size !== ids.length) throw new Error('invalid_retention_drafts');
  return { revision: Number(row?.revision), protectedIDs: ids };
}

export function createMobileDraftRetention(storage: Store, inspect: Inspect) {
  type Binding = { key: string; host: string; lane: SettingsRequestLane };
  let binding: Binding | undefined, timer: ReturnType<typeof setTimeout> | undefined;
  const unsaved = new Map<string, Map<string, Entry>>();
  let sequence = 0;
  let tail: Promise<unknown> = Promise.resolve(), flight: Promise<void> | undefined, queued = false;
  const serialize = <T>(work: () => Promise<T>) => {
    const result = tail.then(work, work);
    tail = result;
    return result;
  };
  const read = async (key: string): Promise<Map<string, Entry>> => {
    const raw = await storage.getItem(key);
    const entries: Entry[] = raw === null ? [] : JSON.parse(raw);
    if (!Array.isArray(entries) || !entries.every(e => validID(e?.id) && validID(e.change) && typeof e.directory === 'string' && integer(e.revision))) {
      throw new Error('invalid_retention_journal');
    }
    return new Map(entries.map(e => [e.id, e]));
  };
  const save = (key: string, entries: Map<string, Entry>) => storage.setItem(key, JSON.stringify([...entries.values()]));
  async function checkpoint(key: string) {
    const entries = await read(key), retry = unsaved.get(key);
    if (retry) {
      for (const [id, entry] of retry) entries.set(id, entry);
      await save(key, entries);
      unsaved.delete(key);
    }
    return entries;
  }
  const current = (owner: Binding) => binding === owner && owner.lane.current();
  async function sync(owner: Binding) {
    const batch = await serialize(() => checkpoint(owner.key));
    const changes = new Map<string, boolean>();
    for (const [id, entry] of batch) {
      if (!current(owner)) return;
      try { changes.set(id, await inspect(owner.host, entry)); }
      catch { /* Leave unreadable drafts pending without blocking other sessions. */ }
    }
    if (changes.size && current(owner)) {
      const previous = snapshot(await owner.lane.request(path, 'GET'));
      const latest = await serialize(() => checkpoint(owner.key));
      if (!current(owner)) return;
      const ids = new Set(previous.protectedIDs);
      let changed = false;
      for (const [id, protect] of changes) {
        if (latest.get(id)?.change !== batch.get(id)?.change) continue;
        if (ids.has(id) === protect) continue;
        changed = true;
        if (protect) ids.add(id); else ids.delete(id);
      }
      if (ids.size > 4096) throw new Error('retention_draft_limit');
      if (changed) {
        const receipt = snapshot(await owner.lane.request(path, 'PUT', { revision: previous.revision, protectedIDs: [...ids] }));
        if (receipt.revision <= previous.revision || receipt.protectedIDs.length !== ids.size
            || !receipt.protectedIDs.every(id => ids.has(id))) throw new Error('unconfirmed_retention_drafts');
      }
      await serialize(async () => {
        if (!current(owner)) return;
        const pending = await checkpoint(owner.key);
        for (const id of changes.keys()) {
          const next = pending.get(id), sent = batch.get(id)!;
          if (next?.change === sent.change) pending.delete(id);
        }
        await save(owner.key, pending);
      });
    }
    if (changes.size !== batch.size) throw new Error('unreadable_retention_drafts');
  }
  function wake(): Promise<void> {
    if (timer !== undefined) { clearTimeout(timer); timer = undefined; }
    if (flight) { queued = true; return flight; }
    const owner = binding;
    if (!owner || !current(owner)) return Promise.resolve();
    flight = sync(owner).catch(error => {
      if (current(owner) && error?.status === 409) return sync(owner);
      throw error;
    }).catch(() => {
      if (current(owner)) timer = setTimeout(wake, 5000);
    }).finally(() => {
      flight = undefined;
      if (queued) { queued = false; void wake(); }
    });
    return flight;
  }
  return {
    connect(host: string, authorization: string, lane: SettingsRequestLane) {
      const key = partition(host, authorization);
      const owner = { host, lane, key };
      binding = owner;
      void wake();
      return () => {
        if (binding !== owner) return;
        binding = undefined;
        if (timer !== undefined) clearTimeout(timer);
      };
    },
    capture(host: string, authorization: string, id: string, directory: string) {
      if (!validID(host) || !validID(authorization) || authorization === 'legacy' || !validID(id)
          || id === 'new-session-draft' || id.startsWith('new-session-draft:')) return;
      const key = partition(host, authorization);
      return async (revision: number, write?: () => Promise<void>) => {
        try {
          await serialize(async () => {
            const entries = unsaved.get(key) ?? new Map<string, Entry>();
            entries.set(id, { id, directory, revision, change: Date.now().toString(36) + '-' + ++sequence });
            unsaved.set(key, entries);
            // Persist the affected ID first. The draft itself remains authoritative after interruption.
            try { await checkpoint(key); }
            catch { /* Retry on sync. Journal failures must not prevent the draft write. */ }
            await write?.();
          });
        } finally {
          if (binding?.key === key) void wake();
        }
      };
    },
    wake,
  };
}
