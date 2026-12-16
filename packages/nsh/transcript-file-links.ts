import type { TextViewDocument, TextViewInline } from 'nsh/base';
import { resolveResourcePath } from './resources-model';
import type { ScopeLaneRequest } from './kit';
import type { Point } from 'nsh';
import { isLikelyFileReferencePath, parseFileReference, type ParsedFileReference } from './shared/components/chat/fileReferenceParser';

export const fileLinkNode = 'transcript-file-link';
export type TranscriptLink = ParsedFileReference | { url: string };
export type TranscriptLinkAction = (file: TranscriptLink, menuAt?: Point, pressAt?: Point) => void;

// Tokenize only prose leaves. Fences, image destinations and math are opaque.
export const hasTranscriptLinkCandidate = (source: string) =>
  /https?:\/\/|\.[a-z0-9_]{1,16}\b|Dockerfile|Makefile|README|LICENSE/i.test(source);

const token = /(?:https?|ftp):\/\/[^\s，。；！？]+|(?:file:\/\/\/|[a-z]:[\\/])?[^\s<>"'，。；！？、：（）【】「」《》(){}\[\],;]+/gi;
const bareFile = /^(?:[\w+.-]+\.(?:[cm]?[jt]sx?|go|rs|py|java|kt|cs|cpp|cc|h|c|swift|rb|php|vue|svelte|css|scss|less|html?|jsonc?|toml|ya?ml|xml|mdx?|txt|log|sql|sh|ps1|bat|lock|ini|cfg|env|png|jpe?g|gif|svg|webp|pdf)|Dockerfile|Makefile|README|LICENSE|\.gitignore|\.npmrc|\.env)$/i;

function destination(raw: string, explicit: boolean): TranscriptLink | null {
  if (/^https?:\/\//i.test(raw)) {
    try {
      const url = new URL(raw);
      return url.hostname && !url.username && !url.password ? { url: raw } : null;
    } catch { return null; }
  }
  if (!raw || raw.length > 2048 || /[\x00-\x1f<>|?*]/.test(raw) || /^(?:#|@|\/\/|\\\\)/.test(raw)) return null;
  if (/^[a-z][\w+.-]*:/i.test(raw) && !/^(?:[a-z]:[\\/]|file:\/\/\/)/i.test(raw) && !/:\d+(?::\d+)?$/.test(raw)) return null;
  let value = raw.replace(/^\/([a-z]:[\\/])/i, '$1');
  if (explicit && !/^file:/i.test(value)) {
    try { value = decodeURIComponent(value); } catch { return null; }
  }
  if (/^(?:https?:|mailto:|data:|javascript:)/i.test(value)) return null;
  const ref = parseFileReference(value.replace(/(\:\d+:\d+)-\d+:\d+$/, '$1').replace(/(#L\d+(?:C\d+)?)-L?\d+(?:C\d+)?$/i, '$1'));
  if (!ref || !isLikelyFileReferencePath(ref.path) || /[\x00-\x1f]|^(?:\/\/|\\\\)/.test(ref.path)) return null;
  if (!explicit && /^(?:[\w.-]+@|[a-z]+:\/\/)/i.test(ref.path)) return null;
  if (!explicit && !/[\\/]/.test(ref.path) && !bareFile.test(ref.path)) return null;
  return ref;
}

const chip = (text: string, data: TranscriptLink): TextViewInline => ({ type: 'custom', name: fileLinkNode, text, data });
function prose(text: string): TextViewInline[] {
  const result: TextViewInline[] = [];
  let cursor = 0;
  for (const match of text.matchAll(token)) {
    let raw = match[0].replace(/[.!?,;]+$/, '');
    if (/^https?:/i.test(raw)) {
      if (!raw.includes('(')) raw = raw.replace(/\)+$/, '');
      if (!raw.includes('[')) raw = raw.replace(/\]+$/, '');
    }
    if (!raw.includes('.') && !raw.includes('://') && !bareFile.test(raw)) continue;
    const ref = destination(raw, false);
    if (!ref) continue;
    if (cursor < match.index) result.push({ type: 'text', text: text.slice(cursor, match.index) });
    result.push(chip(raw, ref));
    cursor = match.index + raw.length;
  }
  if (cursor < text.length) result.push({ type: 'text', text: text.slice(cursor) });
  return result;
}

export function decorateFileLinks(document: TextViewDocument, compactPaths = false): TextViewDocument {
  // Resolve ambiguous inline code names within this document without querying the filesystem.
  const paths = new Map<string, { parts: string[]; labels: Record<string, string>[] }>();
  const suffixes = new Map<string, number>();
  function fileCode(raw: string, ref: ParsedFileReference): TextViewInline {
    if (!compactPaths) return chip(raw, ref);
    const path = ref.path.replaceAll('\\', '/');
    let entry = paths.get(path);
    if (!entry) {
      const parts = path.split('/');
      entry = { parts, labels: [] };
      paths.set(path, entry);
      let suffix = '';
      for (let i = parts.length - 1; i >= 0; i--) {
        suffix = parts[i].toLowerCase() + (suffix ? '/' + suffix : '');
        suffixes.set(suffix, (suffixes.get(suffix) ?? 0) + 1);
      }
    }
    const attributes = { label: raw };
    entry.labels.push(attributes);
    return { type: 'custom', name: fileLinkNode, text: raw, data: ref, attributes };
  }
  function visit(value: unknown): unknown {
    if (Array.isArray(value)) return value.flatMap(item => {
      if (item?.type === 'text' && typeof item.text === 'string') return prose(item.text);
      if (item?.type === 'code' && typeof item.code === 'string') {
        const ref = destination(item.code, false);
        if (ref && !('url' in ref) && (!/\s/.test(item.code) || /^(?:[a-z]:[\\/]|\.{0,2}\/)/i.test(item.code))) return [fileCode(item.code, ref)];
      }
      if (item?.type === 'link' && item.content?.every((n: TextViewInline) => n.type === 'text' || n.type === 'code')) {
        const ref = destination(item.url, true);
        if (ref) return [chip(item.content.map((n: { text?: string; code?: string }) => n.text ?? n.code).join('') || item.url, ref)];
      }
      return [visit(item)];
    });
    if (!value || typeof value !== 'object') return value;
    const node = value as Record<string, unknown>;
    if (['custom', 'math', 'image', 'codeBlock', 'code', 'link'].includes(String(node.type))) return node;
    return Object.fromEntries(Object.entries(node).map(([key, child]) => [key, Array.isArray(child) ? visit(child) : child]));
  }
  const result = visit(document) as TextViewDocument;
  for (const { parts, labels } of paths.values()) {
    let label = parts.at(-1)!;
    for (let i = parts.length - 2; i >= 0 && suffixes.get(label.toLowerCase())! > 1; i--) {
      label = parts[i] + '/' + label;
    }
    for (const item of labels) item.label = label;
  }
  return result;
}

/** A bare name in prose may refer to a nested file. Resolve only on activation. */
export async function transcriptFileCandidates(request: ScopeLaneRequest, directory: string, name: string): Promise<string[]> {
  const path = resolveResourcePath(name, directory);
  if (!directory || /[\\/]/.test(name)) return [path];
  const stat = await request('/api/fs/stat?' + new URLSearchParams({ path, directory, optional: 'true' })) as { exists?: boolean; isFile?: boolean };
  if (stat.isFile === true) return [path];
  if (stat.exists !== false && stat.isFile !== false) throw new Error('Invalid file status');
  const page = await request('/api/fs/find?' + new URLSearchParams({ directory, query: name, type: 'file', limit: '150' })) as {
    files?: Array<{ relativePath: string; type: string }>; truncated?: boolean; nextOffset?: number | null;
  };
  if (!Array.isArray(page.files) || page.truncated || page.nextOffset != null) throw new Error('Incomplete file search');
  const matches = new Set<string>();
  const windows = /^[a-z]:/i.test(directory);
  for (const file of page.files) {
    if (file.type !== 'file' || typeof file.relativePath !== 'string') continue;
    const parts = file.relativePath.split(/[\\/]/);
    if (parts.some(part => !part || part === '.' || part === '..' || part.includes(':'))) continue;
    const base = parts.at(-1)!;
    if (base === name || (windows && base.toLowerCase() === name.toLowerCase())) matches.add(parts.join('/'));
  }
  return [...matches].map(relative => resolveResourcePath(relative, directory));
}
