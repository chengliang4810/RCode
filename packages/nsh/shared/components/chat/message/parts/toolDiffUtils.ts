const isRecord = (value: unknown): value is Record<string, unknown> => {
    return typeof value === 'object' && value !== null;
};

export const getPatchText = (value: unknown): string | undefined => {
    if (typeof value === 'string') {
        return /\S/.test(value) ? value : undefined;
    }

    if (isRecord(value)) {
        const patch = value.patch;
        if (typeof patch === 'string') {
            return /\S/.test(patch) ? patch : undefined;
        }
    }

    return undefined;
};

export const patchFilePath = (file: unknown): string => {
    if (!isRecord(file)) return '';
    for (const key of ['movePath', 'relativePath', 'filePath', 'file'] as const) {
        const value = file[key];
        if (typeof value === 'string' && value.length > 0) return value;
    }
    return '';
};

export type LineDiffTotals = {
    added: number;
    removed: number;
};

const ZERO_DIFF_TOTALS: LineDiffTotals = Object.freeze({ added: 0, removed: 0 });
const PLUS_CHAR_CODE = 43; // '+'
const MINUS_CHAR_CODE = 45; // '-'
const LF_CHAR_CODE = 10; // '\n'

const EDIT_LINE_TOOL_NAMES = new Set<string>(['edit', 'multiedit', 'apply_patch', 'patch']);
const WRITE_LINE_TOOL_NAMES = new Set<string>(['write', 'create', 'file_write']);
const NON_SETTLED_DIFF_TOOL_STATUSES = new Set<string>([
    'pending',
    'started',
    'running',
    'streaming',
    'error',
    'failed',
    'aborted',
    'cancelled',
    'timeout',
]);

type DiffToolKind = 'edit' | 'write' | 'none' | 'unspecified';

const classifyDiffTool = (rawTool: unknown): DiffToolKind => {
    if (typeof rawTool !== 'string' || rawTool.length === 0) {
        return 'unspecified';
    }
    if (EDIT_LINE_TOOL_NAMES.has(rawTool)) return 'edit';
    if (WRITE_LINE_TOOL_NAMES.has(rawTool)) return 'write';

    // Fast path: plain lowercase ASCII tool names (read, grep, bash, mcp_*, etc.)
    // skip normalization regexes and allocations completely.
    let needsNormalize = false;
    for (let index = 0; index < rawTool.length; index += 1) {
        const code = rawTool.charCodeAt(index);
        if ((code >= 65 && code <= 90) || code === 46 || code === 58 || code <= 32) {
            needsNormalize = true;
            break;
        }
    }
    if (!needsNormalize) {
        return 'none';
    }

    const trimmed = rawTool.trim().toLowerCase();
    if (!trimmed) return 'unspecified';
    const colonIndex = trimmed.lastIndexOf(':');
    let normalized = trimmed;
    if (colonIndex > 0 && colonIndex < trimmed.length - 1) {
        let allDigits = true;
        for (let index = colonIndex + 1; index < trimmed.length; index += 1) {
            const code = trimmed.charCodeAt(index);
            if (code < 48 || code > 57) {
                allDigits = false;
                break;
            }
        }
        if (allDigits) {
            normalized = trimmed.slice(0, colonIndex);
        }
    }
    const dotIndex = normalized.lastIndexOf('.');
    if (dotIndex >= 0) {
        normalized = normalized.slice(dotIndex + 1);
    }
    if (EDIT_LINE_TOOL_NAMES.has(normalized)) return 'edit';
    if (WRITE_LINE_TOOL_NAMES.has(normalized)) return 'write';
    return 'none';
};

const isExcludedDiffToolStatus = (rawStatus: unknown): boolean => {
    if (rawStatus === undefined || rawStatus === '' || rawStatus === 'completed') {
        return false;
    }
    if (typeof rawStatus !== 'string') {
        return false;
    }
    if (NON_SETTLED_DIFF_TOOL_STATUSES.has(rawStatus)) {
        return true;
    }
    const normalized = rawStatus.trim().toLowerCase();
    return normalized !== '' && normalized !== 'completed' && NON_SETTLED_DIFF_TOOL_STATUSES.has(normalized);
};

const parseDiffCount = (value: unknown): number | null => {
    if (typeof value === 'number' && Number.isFinite(value)) {
        return Math.max(0, Math.trunc(value));
    }
    if (typeof value === 'string') {
        const parsed = Number.parseInt(value, 10);
        if (Number.isFinite(parsed)) {
            return Math.max(0, parsed);
        }
    }
    return null;
};

const countUnifiedDiffLines = (diffText: string): LineDiffTotals => {
    const len = diffText.length;
    let added = 0;
    let removed = 0;
    let lineStart = 0;

    while (lineStart < len) {
        const ch = diffText.charCodeAt(lineStart);
        if (ch === PLUS_CHAR_CODE) {
            if (
                lineStart + 2 >= len
                || diffText.charCodeAt(lineStart + 1) !== PLUS_CHAR_CODE
                || diffText.charCodeAt(lineStart + 2) !== PLUS_CHAR_CODE
            ) {
                added += 1;
            }
        } else if (ch === MINUS_CHAR_CODE) {
            if (
                lineStart + 2 >= len
                || diffText.charCodeAt(lineStart + 1) !== MINUS_CHAR_CODE
                || diffText.charCodeAt(lineStart + 2) !== MINUS_CHAR_CODE
            ) {
                removed += 1;
            }
        }
        const nextNl = diffText.indexOf('\n', lineStart);
        if (nextNl === -1) break;
        lineStart = nextNl + 1;
    }

    return added === 0 && removed === 0 ? ZERO_DIFF_TOTALS : { added, removed };
};

export const countWriteContentLines = (input: Record<string, unknown> | undefined): number => {
    const content = input?.content;
    if (typeof content !== 'string' || content.length === 0) {
        return 0;
    }
    const end = content.charCodeAt(content.length - 1) === LF_CHAR_CODE ? content.length - 1 : content.length;
    if (end === 0) {
        return 1;
    }
    let lines = 1;
    let pos = 0;
    while ((pos = content.indexOf('\n', pos)) !== -1 && pos < end) {
        lines += 1;
        pos += 1;
    }
    return lines;
};

type CachedLineDiffEntry = {
    tool: unknown;
    state: unknown;
    status: unknown;
    metadata: unknown;
    input: unknown;
    filediff: unknown;
    files: unknown;
    filesLen: number;
    patch: unknown;
    diff: unknown;
    content: unknown;
    result: LineDiffTotals;
};

const toolPartLineDiffCache = new WeakMap<object, CachedLineDiffEntry>();

const computeToolPartLineDiffTotals = (
    kind: DiffToolKind,
    metadata: Record<string, unknown> | undefined,
    input: Record<string, unknown> | undefined,
): LineDiffTotals => {
    const addedFromMeta = parseDiffCount(metadata?.additions);
    const removedFromMeta = parseDiffCount(metadata?.deletions);
    if (addedFromMeta !== null || removedFromMeta !== null) {
        const added = addedFromMeta ?? 0;
        const removed = removedFromMeta ?? 0;
        return added === 0 && removed === 0 ? ZERO_DIFF_TOTALS : { added, removed };
    }

    const filediff = isRecord(metadata?.filediff) ? metadata.filediff : undefined;
    if (filediff) {
        const addedFromFileDiff = parseDiffCount(filediff.additions);
        const removedFromFileDiff = parseDiffCount(filediff.deletions);
        if (addedFromFileDiff !== null || removedFromFileDiff !== null) {
            const added = addedFromFileDiff ?? 0;
            const removed = removedFromFileDiff ?? 0;
            return added === 0 && removed === 0 ? ZERO_DIFF_TOTALS : { added, removed };
        }
        if (typeof filediff.before === 'string' && typeof filediff.after === 'string' && filediff.before === filediff.after) {
            return ZERO_DIFF_TOTALS;
        }
    }

    const files = Array.isArray(metadata?.files) ? metadata.files : undefined;
    if (files && files.length > 0) {
        let fileAdded = 0;
        let fileRemoved = 0;
        let fileHasCounts = false;
        for (let index = 0; index < files.length; index += 1) {
            const file = files[index];
            if (!isRecord(file)) continue;
            const added = parseDiffCount(file.additions);
            const removed = parseDiffCount(file.deletions);
            if (added === null && removed === null) continue;
            fileHasCounts = true;
            fileAdded += added ?? 0;
            fileRemoved += removed ?? 0;
        }
        if (fileHasCounts) {
            return fileAdded === 0 && fileRemoved === 0 ? ZERO_DIFF_TOTALS : { added: fileAdded, removed: fileRemoved };
        }
    }

    const patch = getPatchText(metadata?.patch)
        ?? getPatchText(metadata?.diff)
        ?? (filediff ? (getPatchText(filediff.patch) ?? getPatchText(filediff.diff)) : undefined);
    if (patch) {
        const counts = countUnifiedDiffLines(patch);
        if (counts.added > 0 || counts.removed > 0) {
            return counts;
        }
    }

    if (files && files.length > 0) {
        let filePatchAdded = 0;
        let filePatchRemoved = 0;
        for (let index = 0; index < files.length; index += 1) {
            const file = files[index];
            if (!isRecord(file)) continue;
            const filePatch = getPatchText(file.patch) ?? getPatchText(file.diff);
            if (!filePatch) continue;
            const counts = countUnifiedDiffLines(filePatch);
            filePatchAdded += counts.added;
            filePatchRemoved += counts.removed;
        }
        if (filePatchAdded > 0 || filePatchRemoved > 0) {
            return { added: filePatchAdded, removed: filePatchRemoved };
        }
    }

    if (kind === 'write' || kind === 'unspecified') {
        const writeLines = countWriteContentLines(input);
        if (writeLines > 0) {
            return { added: writeLines, removed: 0 };
        }
    }

    return ZERO_DIFF_TOTALS;
};

/** Line totals for one tool part: metadata, filediff, per-file stats, patch body, or write content. */
export const getToolPartLineDiffTotals = (part: unknown): LineDiffTotals => {
    if (!isRecord(part)) {
        return ZERO_DIFF_TOTALS;
    }

    const rawTool = part.tool ?? part.name;
    const kind = classifyDiffTool(rawTool);
    if (kind === 'none') {
        return ZERO_DIFF_TOTALS;
    }

    const state = isRecord(part.state) ? part.state : undefined;
    const status = state?.status;
    if (isExcludedDiffToolStatus(status)) {
        return ZERO_DIFF_TOTALS;
    }

    const metadata = isRecord(state?.metadata)
        ? state.metadata
        : isRecord(part.metadata)
            ? part.metadata
            : undefined;
    const input = isRecord(state?.input) ? state.input : undefined;
    const filediff = metadata?.filediff;
    const files = metadata?.files;
    const filesLen = Array.isArray(files) ? files.length : -1;
    const patch = metadata?.patch;
    const diff = metadata?.diff;
    const content = input?.content;

    const cached = toolPartLineDiffCache.get(part);
    if (
        cached
        && cached.tool === rawTool
        && cached.state === state
        && cached.status === status
        && cached.metadata === metadata
        && cached.input === input
        && cached.filediff === filediff
        && cached.files === files
        && cached.filesLen === filesLen
        && cached.patch === patch
        && cached.diff === diff
        && cached.content === content
    ) {
        return cached.result;
    }

    const result = computeToolPartLineDiffTotals(kind, metadata, input);
    toolPartLineDiffCache.set(part, {
        tool: rawTool,
        state,
        status,
        metadata,
        input,
        filediff,
        files,
        filesLen,
        patch,
        diff,
        content,
        result,
    });
    return result;
};

export const aggregateToolPartLineDiffTotals = (parts: readonly unknown[]): LineDiffTotals => {
    let added = 0;
    let removed = 0;
    for (let index = 0; index < parts.length; index += 1) {
        const totals = getToolPartLineDiffTotals(parts[index]);
        added += totals.added;
        removed += totals.removed;
    }
    return added === 0 && removed === 0 ? ZERO_DIFF_TOTALS : { added, removed };
};
