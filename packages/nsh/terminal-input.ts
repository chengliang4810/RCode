import { terminalInputBytes, terminalModifiedText, type TerminalModifier, type TerminalWorkspace } from './terminal-core';

export function createTerminalInputQueue(write: TerminalWorkspace['inputOutcome'], live: () => boolean) {
  let generation = 0, sending = false, pending = '', bytes = 0;
  function reset() {
    generation++;
    pending = '';
    bytes = 0;
  }
  async function drain() {
    sending = true;
    try {
      while (pending && live()) {
        const current = generation, data = pending;
        pending = '';
        bytes = 0;
        const outcome = await write(data);
        if (generation === current && outcome !== 'accepted') reset();
      }
    } finally {
      sending = false;
      if (pending) reset();
    }
  }
  return {
    reset,
    push(value: string, modifier: TerminalModifier) {
      if (!live() || !value) return false;
      const data = terminalModifiedText(value, modifier), size = terminalInputBytes(data);
      if (bytes + size > 65_536) { reset(); return false; }
      bytes += size;
      pending += data;
      if (!sending) void drain();
      return true;
    },
  };
}
