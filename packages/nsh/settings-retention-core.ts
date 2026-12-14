export type RetentionRequest = (path: string, method?: string, body?: unknown) => Promise<unknown>;
type ObjectValue = Record<string, unknown>;
export const retentionObject = (value: unknown): ObjectValue => {
  if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error('invalid-response');
  const obj = value as ObjectValue;
  if (obj.ok === false || obj.success === false || obj.partial === true || obj.failed === true || obj.error || (Array.isArray(obj.errors) && obj.errors.length)) throw new Error('incomplete-response');
  return obj;
};
export type RetentionAction = 'archive' | 'delete';
