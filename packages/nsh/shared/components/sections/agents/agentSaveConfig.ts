const PROMPT_FILE = /^\{file:.+\}$/i;

export const readStoredSystem = (config: Record<string, unknown> | null | undefined): string | undefined => {
  if (!config) return undefined;
  if (typeof config.prompt === 'string') {
    if (PROMPT_FILE.test(config.prompt.trim())) return undefined;
    return config.prompt;
  }
  if (typeof config.system === 'string') return config.system;
  return undefined;
};

export const catalogModelSelection = (agent: {
  model?: { providerID?: string; modelID?: string; id?: string; variant?: string } | null;
  variant?: string | null;
} | null | undefined): string => {
  const providerID = agent?.model?.providerID;
  const modelID = agent?.model?.modelID || agent?.model?.id;
  if (!providerID || !modelID) return '';
  const variant = agent?.model?.variant || agent?.variant;
  return variant ? `${providerID}/${modelID}#${variant}` : `${providerID}/${modelID}`;
};

