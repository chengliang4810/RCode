export const RETENTION_MIN_DAYS = 1;
export const RETENTION_MAX_DAYS = 365;
export const RETENTION_DEFAULT_DAYS = 30;

type VisibilitySession = { title?: string | null; parentID?: string | null; metadata?: Record<string, unknown> | null };

const HIDDEN_SESSION_TITLES = new Set(['smartfetch-secondary']);
const BACKGROUND_SESSION_TITLE = /^\[(?:Scheduled|Assistant|gcode-llm)\]/;
const nonEmptySystemID = (value: unknown): value is string => typeof value === 'string' && value.length > 0;

/**
 * System sessions are isolated by authoritative GCode metadata only.
 * Title prefixes are human-facing labels and never participate in this check.
 */
export const isSystemOwnedSession = (session: Pick<VisibilitySession, 'metadata'>): boolean => {
  const metadata = session.metadata;
  if (!metadata || typeof metadata !== 'object') return false;
  const gcode = metadata.gcode;
  if (!gcode || typeof gcode !== 'object') return false;
  const record = gcode as {
    assistant?: { assistantID?: unknown };
    assigned?: { from?: unknown };
    scheduledTask?: { taskID?: unknown };
    smallModel?: { purpose?: unknown };
    llm?: { purpose?: unknown };
    worker?: { parentSessionID?: unknown };
  };
  if (nonEmptySystemID(record.worker?.parentSessionID)) return true;
  if (record.assigned?.from === 'contact') return false;
  if (nonEmptySystemID(record.assistant?.assistantID)) return true;
  if (nonEmptySystemID(record.scheduledTask?.taskID)) return true;
  if (nonEmptySystemID(record.smallModel?.purpose)) return true;
  if (nonEmptySystemID(record.llm?.purpose)) return true;
  return false;
};

export const isVisibleGlobalSession = (session: VisibilitySession, options: { includeChildren?: boolean } = {}): boolean => {
  if (session.title && HIDDEN_SESSION_TITLES.has(session.title)) return false;
  if (session.title && BACKGROUND_SESSION_TITLE.test(session.title)) return false;
  // Subagent/child sessions never belong in the sidebar root catalog. They
  // load only when the user expands a parent tree node; promoting orphans
  // (parent archived, system-owned, or simply missing from this list) is how
  // scheduled-task subagents used to leak into the project list.
  if (!options.includeChildren && typeof session.parentID === 'string' && session.parentID.trim()) return false;
  return !isSystemOwnedSession(session);
};
