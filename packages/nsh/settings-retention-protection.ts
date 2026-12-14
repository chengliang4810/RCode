import type { SettingsRequestLane } from './settings-protocol';

export function createRetentionProtection() {
  const ownerID = 'retention-' + Date.now().toString(36) + '-' + Math.random().toString(36).slice(2);
  let lane: SettingsRequestLane | null = null;
  let ids: string[] = [];
  let timer: ReturnType<typeof setTimeout> | undefined;
  let sending = false, queued = false, disposed = false;
  const clear = () => { if (timer !== undefined) clearTimeout(timer); timer = undefined; };
  async function send() {
    if (sending) { queued = true; return; }
    if (!lane?.current()) return;
    sending = true;
    const operation = lane;
    let delay = 20_000;
    try { await operation.request('/api/session/retention/protect', 'POST', { ownerID, protectedIDs: ids }); }
    catch { delay = 3_000; }
    finally {
      sending = false;
      if (queued) { queued = false; void send(); }
      else if (!disposed && ids.length && operation.current()) timer = setTimeout(send, delay);
    }
  }
  return {
    update(next: SettingsRequestLane | null, protectedIDs: ReadonlySet<string>) {
      if (disposed) return;
      const nextIDs = [...protectedIDs].sort();
      if (lane === next && ids.length === nextIDs.length && ids.every((id, index) => id === nextIDs[index])) return;
      clear();
      const release = lane === next && ids.length > 0;
      lane = next; ids = nextIDs;
      if (ids.length || release) void send();
    },
    dispose() {
      clear();
      disposed = true;
      if (ids.length) { ids = []; void send(); }
    },
  };
}
