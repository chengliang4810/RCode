type ModelOptions = { context: string; output: string; tools: boolean; vision: boolean };
export type ModelDraft = ModelOptions & { id: string; name: string; overrides?: Partial<ModelOptions> };

export function suggestModel(draft: ModelDraft, row: Record<string, unknown>): ModelDraft {
  return {
    ...draft,
    context: row.context ? String(row.context) : '',
    output: row.output ? String(row.output) : '',
    tools: row.tools !== false,
    vision: row.vision === true,
    ...draft.overrides,
  };
}

export function editModel<K extends keyof ModelDraft>(draft: ModelDraft, key: K, value: ModelDraft[K]): ModelDraft {
  const next = { ...draft, [key]: value };
  if (key === 'id') return suggestModel(next, {});
  if (key === 'name') return next;
  return { ...next, overrides: { ...draft.overrides, [key]: value } };
}

export function modelLimits(draft: ModelDraft, original?: ModelDraft) {
  const { context, output } = draft.overrides ?? {};
  return {
    ...(context !== undefined && context !== original?.context ? { context: context ? Number(context) : null } : {}),
    ...(output !== undefined && output !== original?.output ? { output: output ? Number(output) : null } : {}),
  };
}

export function modelConfig(draft: ModelDraft, original?: ModelDraft) {
  const { tools, vision } = draft.overrides ?? {};
  const limit = modelLimits(draft, original);
  return {
    ...(draft.name.trim() ? { name: draft.name.trim() } : {}),
    capabilities: {
      ...(tools !== undefined ? { tools } : {}),
      ...(vision !== undefined ? { input: vision ? ['text', 'image'] : ['text'] } : {}),
      output: ['text'],
    },
    ...(limit.context !== undefined || limit.output !== undefined ? { limit } : {}),
  };
}
