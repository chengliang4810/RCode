export type MobileSessionIndicator = 'question' | 'running' | 'completed-unread' | 'idle';

export const resolveMobileSessionIndicator = ({
  hasPendingQuestion,
  running,
  unread,
}: {
  hasPendingQuestion: boolean;
  running: boolean;
  unread: boolean;
}): MobileSessionIndicator => {
  if (hasPendingQuestion) return 'question';
  if (running) return 'running';
  if (unread) return 'completed-unread';
  return 'idle';
};
