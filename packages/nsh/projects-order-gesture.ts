import { createProjectsSessionDrag, sessionDragHandlers, type ProjectsOrderScroll, type ProjectsSessionGeometry, type ProjectsSessionDragProjection } from './projects-order-touch';

export type ProjectsOrderGeometry = ProjectsSessionGeometry;
export type ProjectsOrderGesturePhase = 'start' | 'claim' | 'grant' | 'move' | 'activate' | 'release' | 'terminate' | 'cancel' | 'measured' | 'unmeasured' | 'drop' | 'stale';

/** Worktree headers share their responder with horizontal swipe actions. */
export function createProjectsOrderGesture(options: {
  id: string; ids(): string[]; geometry: ProjectsOrderGeometry; current(): boolean; generation(): number;
  scroll: ProjectsOrderScroll; changed(value: ProjectsSessionDragProjection | null): void;
  commit(over: string): void; started(): void; audit?(phase: ProjectsOrderGesturePhase): void;
}) {
  const { id, audit } = options;
  let granted = false, finished = false;
  const drag = createProjectsSessionDrag({
    ...options,
    onLift: () => audit?.('measured'),
    commit(_, over) { audit?.('drop'); options.commit(over); },
  });
  const raw = sessionDragHandlers(drag, id, () => { granted = false; finished = false; audit?.('start'); });
  const finish = (e: Parameters<typeof raw.onTouchEndCapture>[0]) => {
    if (finished) return;
    finished = true;
    if (!granted && drag.claimed(id)) {
      drag.cancel();
      audit?.('cancel');
      return;
    }
    if (granted) audit?.('release');
    raw.onTouchEndCapture(e);
  };
  return {
    cancel: drag.cancel, dispose: drag.dispose, reconcile: () => drag.reconcile(options.ids()),
    handlers: {
      ...raw,
      onResponderGrant() {
        if (!drag.claimed(id)) return false;
        granted = true;
        audit?.('claim'); audit?.('grant'); audit?.('activate');
        options.started();
        return true;
      },
      onTouchEndCapture: finish, onResponderRelease: finish,
      onResponderTerminate() { audit?.('terminate'); drag.cancel(); },
    },
  };
}
