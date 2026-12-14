export function projectFileVersion(raw: unknown) {
  if (raw === '') return { content: '', guard: { createOnly: true } };
  if (!raw || typeof raw !== 'object' || !('content' in raw) || typeof raw.content !== 'string' ||
      !('revision' in raw) || typeof raw.revision !== 'string' || !/^[a-f0-9]{64}$/.test(raw.revision)) {
    throw new Error('Invalid project file revision');
  }
  return { content: raw.content, guard: { revision: raw.revision } };
}
