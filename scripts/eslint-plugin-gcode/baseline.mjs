import { readFileSync } from 'node:fs';

export const baselineFile = new URL('./baseline.json', import.meta.url);
export const readBaseline = () => JSON.parse(readFileSync(baselineFile, 'utf8'));

export function prune(baseline, inventory) {
  const kept = {};
  for (const key of Object.keys(baseline).sort()) {
    for (const hash of Object.keys(baseline[key]).sort()) {
      const count = Math.min(baseline[key][hash], inventory[key]?.[hash] ?? 0);
      if (count > 0) (kept[key] ??= {})[hash] = count;
    }
  }
  return kept;
}

export function validateBaseline(baseline, previous) {
  for (const [key, entries] of Object.entries(baseline)) {
    if (!key.startsWith('packages/nsh/') || !entries || typeof entries !== 'object') throw Error('无效基线项 ' + key);
    for (const [hash, count] of Object.entries(entries)) {
      if (!/^[0-9a-f]{20}$/.test(hash) || !Number.isSafeInteger(count) || count < 1) throw Error('基线格式错误 ' + key);
      if (previous && count > (previous[key]?.[hash] ?? 0)) throw Error('禁止扩充历史基线 ' + key);
    }
  }
}
