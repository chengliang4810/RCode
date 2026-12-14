import { Storage } from 'nsh';
import { record, text } from './model';

export type UsedModel = { providerID: string; id: string; variant?: string };
const key = 'nsh:last-used-model';
let latest: (UsedModel & { sentAt: number }) | undefined;
let loading: Promise<void> | undefined;
let writing = Promise.resolve();
let lastStamp = 0;

export function modelFromSelection(value: unknown): UsedModel | undefined {
  const row = record(value), model = record(row.model);
  const providerID = text(model.providerID) || text(row.providerID);
  const id = text(model.id) || text(model.modelID) || text(row.modelID);
  const variant = text(model.variant) || text(row.variant);
  return providerID && id ? { providerID, id, ...(variant && variant !== 'default' ? { variant } : {}) } : undefined;
}

export async function lastUsedModel(): Promise<UsedModel | undefined> {
  if (!latest) {
    loading ??= Storage.getItem(key).then(raw => {
      if (!raw || latest) return;
      const saved = record(JSON.parse(raw)), model = modelFromSelection({ model: saved });
      if (model && typeof saved.sentAt === 'number') latest = { ...model, sentAt: saved.sentAt };
    }).catch(() => { loading = undefined; });
    await loading;
  }
  if (!latest) return;
  const { providerID, id, variant } = latest;
  return { providerID, id, ...(variant ? { variant } : {}) };
}

// Order concurrent sends by dispatch, even when receipts arrive in reverse order.
export function stampModel(model: UsedModel) {
  lastStamp = Math.max(Date.now(), lastStamp + 1);
  return { ...model, sentAt: lastStamp };
}

export async function rememberAdmittedModel(model: UsedModel & { sentAt: number }) {
  await lastUsedModel();
  if (latest && model.sentAt <= latest.sentAt) return;
  latest = model;
  writing = writing.then(() => Storage.setItem(key, JSON.stringify(model))).catch(() => {
    console.warn('Could not persist the last used model');
  });
  await writing;
}
