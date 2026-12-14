import { parseSpeechSettings, type SpeechSettings } from './settings-voice-schema';
import { scopedSettingsPath, settingsObject, settingsRows, type SettingsRequest } from './settings-protocol';
import type { SetupTourLane } from './setup-tour-operation';

export const setupTourSteps = ['models', 'voice'] as const;
export type SetupTourStep = typeof setupTourSteps[number];
export type SetupTourSnapshot = {
  step: SetupTourStep;
  speech: SpeechSettings | null; busy: boolean; loading: boolean;
  error: 'tour.operationFailed' | 'tour.noModels' | null; closed: boolean;
};
export function createSetupTour(input: { send: SettingsRequest; directory?: string; current: () => boolean; displayCurrent?: () => boolean; step?: SetupTourStep; onMove?: (step: SetupTourStep) => void; onClose?: () => void }) {
  let state: SetupTourSnapshot = { step: input.step === 'voice' ? 'voice' : 'models', speech: null, busy: false, loading: false, error: null, closed: false };
  const listeners = new Set<(value: SetupTourSnapshot) => void>();
  let active = false, disposed = false, turn = 0, flight = false, reading: { generation: number; promise: Promise<void> } | null = null;
  let lane: SetupTourLane = { send: input.send, current: input.current };
  const hostCurrent = () => !disposed && lane.current(), displayCurrent = () => !disposed && (input.displayCurrent?.() ?? lane.current());
  const current = (generation = turn) => hostCurrent() && active && !state.closed && generation === turn;
  const publish = (patch: Partial<SetupTourSnapshot>) => { state = { ...state, ...patch }; if (hostCurrent()) for (const listener of listeners) listener(state); };
  const checked = async <T>(work: Promise<T>, generation: number): Promise<T> => { const r = await work; if (!current(generation)) throw new Error('setup-tour-retired'); return r; };
  const finishClose = () => { turn++; publish({ closed: true, loading: false }); input.onClose?.(); };
  const next = () => { const step = setupTourSteps[setupTourSteps.indexOf(state.step) + 1]; if (step) { turn++; publish({ step, loading: false, error: null }); input.onMove?.(step); } else finishClose(); };

  const controller = {
    current: hostCurrent, snapshot: () => state,
    subscribe(listener: (value: SetupTourSnapshot) => void) { listeners.add(listener); return () => { listeners.delete(listener); }; },
    activate(value: boolean) { if (active !== value) { active = value; turn++; if (!value) publish({ loading: false }); } },
    move(step: SetupTourStep) { if (current() && !flight && step !== state.step && setupTourSteps.includes(step)) { turn++; publish({ step, loading: false, error: null }); input.onMove?.(step); } },
    refresh() {
      if (!current() || flight || state.step !== 'voice') return Promise.resolve();
      const generation = turn, step = state.step, captured = lane;
      if (reading?.generation === generation) return reading.promise;
      publish({ loading: true, error: null });
      const promise = (async () => {
        try {
          if (step === 'voice') publish({ speech: parseSpeechSettings(settingsObject(await checked(captured.send('/api/voice/settings'), generation))) });
        } catch { if (current(generation)) publish({ error: 'tour.operationFailed' }); }
        finally { if (current(generation)) publish({ loading: false }); if (reading?.generation === generation) reading = null; }
      })();
      return (reading = { generation, promise }).promise;
    },
    async replaceLane(nextLane: SetupTourLane): Promise<boolean> {
      if (disposed || !nextLane.current()) return false;
      lane = { send: nextLane.send, current: nextLane.current }; turn++; flight = false; reading = null;
      publish({ busy: false, loading: false }); await controller.refresh(); return hostCurrent();
    },
    async proceed() {
      if (!current() || flight) return;
      const generation = ++turn, captured = lane; flight = true; publish({ busy: true, loading: false, error: null });
      try {
        if (state.step === 'models') {
            const data = settingsObject(await checked(captured.send(scopedSettingsPath('/api/config/catalog/providers', input.directory)), generation));
            if (data.schemaVersion !== 1) throw new Error('Invalid provider catalog');
            if (data.partial || !settingsRows(data.providers).some(p => p.models && typeof p.models === 'object' && !Array.isArray(p.models) && Object.keys(p.models).length)) { publish({ error: 'tour.noModels' }); return; }
          }
        if (current(generation)) next();
      } catch { if (current(generation) && !state.error) publish({ error: 'tour.operationFailed' }); }
      finally { if (captured === lane) { flight = false; if (hostCurrent()) publish({ busy: false }); } }
    },
    later() { if (current() && !flight) next(); },
    close() { if (current() && !flight) finishClose(); },
    dismissNavigation() { if (displayCurrent() && !flight && !state.closed) finishClose(); },
    reopen() { if (!displayCurrent() || flight) return false; turn++; publish({ closed: false, loading: false }); return true; },
    // Explicit detail-owner callbacks may navigate while the Tour is covered.
    // They never mutate a Host and still belong to this captured Host lifetime.
    completeVoice() { if (hostCurrent() && !state.closed && !flight && state.step === 'voice') finishClose(); },
    dispose() { disposed = true; turn++; listeners.clear(); },
  };
  return controller;
}
export type SetupTourController = ReturnType<typeof createSetupTour>;
