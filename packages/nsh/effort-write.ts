export type EffortChoice = { providerId: string; modelId: string; next: string };

// One request at a time. Edits made during a save replace only the waiting choice.
export function createEffortWriter(
  save: (choice: EffortChoice) => Promise<boolean>,
  publish: (choice: EffortChoice | null) => void,
  failed: () => void,
) {
  let wanted: { choice: EffortChoice; current: () => boolean } | null = null;
  let flight: Promise<boolean> | undefined;
  async function drain() {
    try {
      while (wanted) {
        const { choice, current } = wanted;
        if (!current()) return false;
        const ok = await save(choice).catch(() => false);
        if (wanted.choice !== choice) continue;
        if (!current()) return false;
        if (!ok) failed();
        return ok;
      }
      return false;
    } finally {
      wanted = null;
      flight = undefined;
      publish(null);
    }
  }
  return {
    pending: () => flight,
    choose(choice: EffortChoice, current: () => boolean) {
      if (!current()) return Promise.resolve(false);
      wanted = { choice, current };
      publish(choice);
      return flight ??= drain();
    },
  };
}
