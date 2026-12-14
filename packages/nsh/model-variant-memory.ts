import { Storage } from 'nsh';
import { list, record, text, type Row } from './model';
import { modelKey, type ModelRef } from './chat-models-helpers';

type MemoryScope = { hostID: string; directory: string; sessionID: string };
const lanes = new Map<string, Promise<unknown>>();
const storageKey = (s: MemoryScope) => `model-variants-v2:${s.hostID}`, sessionKey = (s: MemoryScope) => JSON.stringify([s.directory, s.sessionID]);

export function variantMemoryUpdate(rows: Row[], session: string, ref: ModelRef): Row[] {
  const models = { ...record(rows.find(r => r.session === session)?.models) }, key = modelKey(ref);
  if (ref.variant) models[key] = ref.variant; else delete models[key];
  const rest = rows.filter(r => r.session !== session);
  return (Object.keys(models).length ? [...rest, { session, models }] : rest).slice(-150);
}

export function openModelVariantMemory(scope: MemoryScope | null) {
  const readRows = async () => {
    if (!scope) return [];
    const raw = await Storage.getItem(storageKey(scope));
    if (raw === null) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) throw new Error('invalid-model-variant-memory');
    return list(parsed);
  };
  return {
    async read(): Promise<Row> {
      if (!scope) return {};
      await lanes.get(storageKey(scope));
      return record((await readRows()).find(r => r.session === sessionKey(scope))?.models);
    },
    async save(ref: ModelRef, current: () => boolean): Promise<Row> {
      if (!scope) return {};
      const key = storageKey(scope), flight = (lanes.get(key) ?? Promise.resolve()).catch(() => {}).then(async () => {
        const rows = await readRows();
        if (!current()) return {};
        const next = variantMemoryUpdate(rows, sessionKey(scope), ref);
        await Storage.setItem(key, JSON.stringify(next));
        return record(next.find(r => r.session === sessionKey(scope))?.models);
      });
      lanes.set(key, flight);
      try { return await flight; } finally { if (lanes.get(key) === flight) lanes.delete(key); }
    },
  };
}

export const rememberedModelVariant = (memory: Row, ref: ModelRef): string | undefined => text(memory[modelKey(ref)]) || undefined;
