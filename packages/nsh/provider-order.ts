import { record, type Row } from './model';

export function orderedByID<T>(rows: T[], order: unknown, id: (item: T) => string): T[] {
  if (!Array.isArray(order) || !order.length) return rows;
  const positions = new Map(order.map((key, index) => [key, index]));
  const rank = (item: T) => positions.get(id(item)) ?? order.length;
  return rows.slice().sort((a, b) => rank(a) - rank(b));
}

export function pickerSettings(row: Row) {
  const { hiddenProviders, providerOrder, providerModelOrder } = row;
  return { hiddenProviders, providerOrder, providerModelOrder };
}

export function providerPreferencesValid(row: Row): boolean {
  if (row.failed === true || row.partial === true || row.complete === false) return false;
  const ids = (value: unknown) => Array.isArray(value) && value.every(id => typeof id === 'string');
  const groups = row.providerModelOrder;
  return (row.providerOrder === undefined || ids(row.providerOrder))
    && (row.hiddenProviders === undefined || ids(row.hiddenProviders))
    && (groups === undefined || (!!groups && typeof groups === 'object' && !Array.isArray(groups) && Object.values(groups).every(ids)));
}

// Keep filtered-out rows in their original slots.
export function moveVisibleIDs(all: string[], visible: readonly string[], from: string, to: string) {
  const subset = new Set(visible);
  const current = all.filter(id => subset.has(id));
  if (current.length !== visible.length || current.some((id, i) => id !== visible[i])) return;
  const start = current.indexOf(from), end = current.indexOf(to);
  if (start < 0 || end < 0 || start === end) return;
  current.splice(start, 1);
  current.splice(end, 0, from);
  let i = 0;
  return all.map(id => subset.has(id) ? current[i++]! : id);
}

export function modelOrder(preferences: Row, providerID: string) {
  return record(preferences.providerModelOrder)[providerID];
}
