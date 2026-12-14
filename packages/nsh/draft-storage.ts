import { Storage } from 'nsh';

type DraftStorageCall = (name: string, args: { key: string; value?: string }) => Promise<unknown>;
let call: DraftStorageCall | undefined;

export function installNativeDraftStorage(bridge: DraftStorageCall) { call = bridge; }
const write = async (bridge: DraftStorageCall, key: string, value: string) => { if (await bridge('draftStorage.write', { key, value }) !== true) throw new Error('draft_storage_unconfirmed'); };

export const draftStorage = {
  async getItem(key: string): Promise<string | null> {
    const bridge = call;
    if (!bridge) return Storage.getItem(key);
    const saved = await bridge('draftStorage.read', { key });
    if (saved === null || typeof saved === 'string') return saved;
    throw new Error('draft_storage_invalid_response');
  },
  setItem: (key: string, value: string): Promise<void> => call ? write(call, key, value) : Storage.setItem(key, value),
};
