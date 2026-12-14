export const magicCommands = [
  { name: 'explore', prompt: 'session.explore', label: 'sessionExplore' },
  { name: 'summary', prompt: 'session.summary', label: 'sessionSummary' },
  { name: 'workspace-review', prompt: 'session.review', label: 'sessionWorkspaceReview' },
  { name: 'craft-goal', prompt: 'session.craftGoal', label: 'sessionCraftGoal' },
  { name: 'catch-up', prompt: 'session.catchup', label: 'sessionCatchUp' },
  { name: 'debug', prompt: 'session.debug', label: 'sessionDebug' },
  { name: 'weigh', prompt: 'session.weigh', label: 'sessionWeigh' },
] as const;

export const systemCommands = [
  { name: 'plan', title: 'settings.commands.system.plan', description: 'settings.commands.system.planHint' },
  { name: 'goal', title: 'settings.commands.system.goal', description: 'settings.commands.system.goalHint' },
] as const;
