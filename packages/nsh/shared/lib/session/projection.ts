export type Agent = { name: string; mode?: 'primary' | 'subagent' | 'all' };
export type Session = {
  id: string;
  title?: string;
  projectID?: string;
  parentID?: string;
  directory?: string;
  location?: { directory?: string };
  metadata?: Record<string,unknown>;
  time?: { created?: number; updated?: number; archived?: number; compacting?: number };
};

export type MessageRole = "user" | "assistant";

export type MessageClientRole =
  | MessageRole
  | "compaction"
  | "agent-switched"
  | "model-switched"
  | "location-switched"
  | "shell"
  | "skill"
  | "system";

export type MessageTokens = {
  input?: number;
  output?: number;
  total?: number;
  reasoning?: number;
  cache?: { read?: number; write?: number };
};

export type MessageSnapshot = {
  start?: string;
  end?: string;
  files?: string[];
};

export type MessageTurnIdle = {
  id?: string;
  outcome: "succeeded" | "failed" | "interrupted";
};

export type Message = {
  id: string;
  sessionID: string;
  role: MessageRole;
  time: {
    created: number;
    streamed?: number;
    requestMs?: number;
    firstTokenMs?: number;
    completed?: number;
    start?: number;
    end?: number;
  };
  modelID?: string;
  providerID?: string;
  agent?: string;
  parentID?: string;
  finish?: string;
  error?: unknown;
  tokens?: MessageTokens;
  cost?: number;
  mode?: string;
  variant?: string;
  path?: { cwd?: string; root?: string };
  model?: { providerID?: string; modelID?: string; variant?: string };
  system?: string;
  summary?: unknown;
  snapshot?: MessageSnapshot;
  turnIdle?: MessageTurnIdle;
  precededByTurnIdle?: MessageTurnIdle;
  clientRole?: MessageClientRole;
  parts?: Part[];
  [key: string]: unknown;
};

type ProjectionPartBase = {
  id: string;
  sessionID: string;
  messageID: string;
  text?: string;
};

export type TextPart = ProjectionPartBase & {
  type: "text";
  text: string;
  shellAction?: { command: string; output: string; status: string; shellID?: string };
  synthetic?: boolean;
  ignored?: boolean;
  time?: { start?: number; end?: number };
  metadata?: Record<string, unknown>;
};

export type ReasoningPart = ProjectionPartBase & {
  type: "reasoning";
  text: string;
  time?: { start?: number; end?: number };
  metadata?: Record<string, unknown>;
};

export type FilePart = ProjectionPartBase & {
  type: "file";
  mime: string;
  filename?: string;
  url: string;
  source?: Record<string, unknown>;
};

export type ToolState = {
  status: string;
  input: unknown;
  output?: string;
  error?: string;
  metadata?: Record<string, unknown>;
  title?: string;
  time?: { start?: number; end?: number; compacted?: number };
  raw?: string;
  [key: string]: unknown;
};

export type ToolPart = ProjectionPartBase & {
  type: "tool";
  tool: string;
  callID: string;
  state: ToolState;
  metadata?: Record<string, unknown>;
};

export type CompactionPart = ProjectionPartBase & {
  type: "compaction";
  status: "running" | "completed" | "failed";
  reason: "auto" | "manual";
  summary?: string;
  recent?: string;
  error?: { type: string; message: string };
};

export type AgentPart = ProjectionPartBase & {
  type: "agent";
  name?: string;
  source?: Record<string, unknown>;
};

export type StepPart = ProjectionPartBase & {
  type: "step-start" | "step-finish";
};

export type NamedProjectionPart = ProjectionPartBase & {
  type: "patch" | "snapshot" | "retry" | "subtask" | "shell" | "skill" | "system";
  [key: string]: unknown;
};

export type ProjectionPart = ProjectionPartBase & {
  type: string;
  text?: string;
  state?: ToolState;
  time?: { start?: number; end?: number };
  [key: string]: unknown;
};

export type Part =
  | TextPart
  | ReasoningPart
  | FilePart
  | ToolPart
  | CompactionPart
  | AgentPart
  | StepPart
  | NamedProjectionPart;

export type ProjectedSessionMessage = {
  info: Message;
  parts: Part[];
};


export function mergeConfigDocuments(entries: readonly unknown[]): Record<string, unknown> {
  const merged: Record<string, unknown> = {};
  for (const entry of entries) {
    const record = entry as { type?: string; info?: Record<string, unknown> };
    if (!record || record.type !== "document" || !record.info || typeof record.info !== "object") {
      continue;
    }
    Object.assign(merged, record.info);
  }
  return merged;
}
