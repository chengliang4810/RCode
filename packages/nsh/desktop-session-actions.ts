import { messageFrom, record, sessionsFrom, text, type Message, type Session } from './model';
import { nativeUserCopyText } from './transcript-body-model';

const PAGE_SIZE = 100;
const MAX_ROWS = 100_000;
const MAX_LENGTH = 16 * 1024 * 1024;
const separator = '\n\n---\n\n';

export class SessionExportTooLarge extends Error {}

export async function cloneDesktopSession(
  source: Session,
  request: (path: string, method: 'POST', body: Record<string, never>) => Promise<unknown>,
  current: () => boolean,
): Promise<Session | null> {
  if (!current()) return null;
  const result = await request('/api/session/' + encodeURIComponent(source.id) + '/clone?directory=' + encodeURIComponent(source.directory), 'POST', {});
  if (!current()) return null;
  const row = record(result);
  const directory = text(row.directory);
  const [session] = sessionsFrom({ available: true, directories: [{ directory, sessions: [row] }] });
  if (!session?.id.trim() || session.id === source.id || !directory ||
    directory.replace(/\\/g, '/') !== source.directory.replace(/\\/g, '/')) {
    throw new Error('Invalid session clone');
  }
  return session;
}

function formatDesktopMessageTimestamp(timestamp?: number): string {
  if (typeof timestamp !== 'number' || !Number.isFinite(timestamp) || timestamp <= 0) return '';
  const date = new Date(timestamp);
  if (Number.isNaN(date.getTime())) return '';
  const hours = String(date.getHours()).padStart(2, '0');
  const minutes = String(date.getMinutes()).padStart(2, '0');
  return `${date.toLocaleDateString()} ${hours}:${minutes}`;
}

function markdownBlock(msg: Message): string {
  const body = (msg.role === 'user' ? nativeUserCopyText(msg) : msg.text).trim();
  if (!body) return '';
  const role = msg.role === 'user' ? 'User' : 'Assistant';
  const ts = formatDesktopMessageTimestamp(msg.time?.created);
  const model =
    msg.role !== 'user'
      ? msg.providerID && msg.modelID
        ? `${msg.providerID}/${msg.modelID}`
        : msg.modelID || msg.providerID || ''
      : '';
  const details = ts && model ? `${ts} (${model})` : ts || model;
  return `${details ? `**${role}**\n\n*${details}*` : `**${role}**`}\n\n${body}`;
}

export async function exportSessionContent(
  session: Session,
  request: (path: string) => Promise<unknown>,
  current: () => boolean,
): Promise<string | null> {
  const title = session.title.trim() || 'Session';
  const header = '# ' + title + '\n\n*Exported on ' + new Date().toISOString().split('T')[0] + '*';
  const blocks: string[] = [];
  const seen = new Set<string>();
  const cursors = new Set<string>();
  const path = '/api/session/' + encodeURIComponent(session.id) + '/message?directory=' + encodeURIComponent(session.directory) + '&limit=' + PAGE_SIZE;
  let cursor: string | null = null;
  let length = header.length;
  let count = 0;
  do {
    if (!current()) return null;
    const payload = record(await request(path + (cursor ? '&cursor=' + encodeURIComponent(cursor) : '&order=desc')));
    if (!current()) return null;
    const next = record(payload.cursor).next;
    if (!Array.isArray(payload.data) || payload.data.length > PAGE_SIZE ||
      (next !== null && (typeof next !== 'string' || !next.trim() || next.length > 256 || cursors.has(next))) ||
      (!payload.data.length && (cursor || next))) throw new Error('Invalid session page');
    count += payload.data.length;
    if (count > MAX_ROWS) throw new SessionExportTooLarge();
    for (const value of payload.data) {
      const raw = record(value);
      const info = record(raw.info);
      const id = text(info.id ?? raw.id);
      if (!id || id.length > 256 || (info.sessionID ?? raw.sessionID) !== session.id) throw new Error('Invalid session message');
      if (seen.has(id)) continue;
      seen.add(id);
      if (raw.type === 'idle') continue;
      const message = messageFrom(raw);
      if (!message || message.id !== id) throw new Error('Invalid session message');
      const block = markdownBlock(message);
      if (!block) continue;
      length += block.length + separator.length;
      if (length > MAX_LENGTH) throw new SessionExportTooLarge();
      blocks.push(block);
    }
    cursor = next;
    if (cursor) cursors.add(cursor);
  } while (cursor);
  if (!blocks.length) return '';
  blocks.push(header);
  return blocks.reverse().join(separator);
}
