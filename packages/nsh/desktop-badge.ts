import { signal, Storage } from 'nsh';
import type { Row } from './model';

const key = 'desktop.showUnreadBadge';
export const showUnreadBadge = signal(true);
export const savingUnreadBadge = signal(false);
let edited = false;

export async function loadUnreadBadge() {
  const stored = await Storage.getItem(key);
  if (!edited) showUnreadBadge.set(stored !== 'false');
}

export async function saveUnreadBadge(enabled: boolean) {
  if (savingUnreadBadge()) return;
  edited = true;
  savingUnreadBadge.set(true);
  try {
    await Storage.setItem(key, String(enabled));
    showUnreadBadge.set(enabled);
  } finally {
    savingUnreadBadge.set(false);
  }
}

export function assistantUnreadTotal(bots: readonly Row[]) {
  return bots.reduce((sum, bot) => {
    const count = Number(bot.unreadCount);
    return Number.isSafeInteger(count) && count > 0 ? sum + count : sum;
  }, 0);
}
