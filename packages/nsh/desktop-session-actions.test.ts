import { createServer, type Server } from 'node:http';
import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';
import { cloneDesktopSession, exportSessionContent } from './desktop-session-actions';
import type { Session } from './model';

vi.mock('./i18n', async () => {
  const { formatAbsoluteMessageTimestamp } = await import('./shared/lib/time-format-core');
  return { localTimestamp: (ms: number) => formatAbsoluteMessageTimestamp(ms, 'zh-CN', '24h') };
});

const session: Session = { id: 'ses_1', directory: 'D:/项目 + 1', title: '大对话', updated: 1 };
const current = () => true;
let server: Server;
let origin: string;

function message(i: number) {
  const id = 'msg_' + i;
  const role = i % 2 ? 'assistant' : 'user';
  return { id, sessionID: session.id, type: role, info: { id, role, sessionID: session.id, time: { created: 1 } }, parts: [{ type: 'text', text: '段落[' + i + ']' }] };
}

beforeAll(async () => {
  server = createServer(async (req, res) => {
    const path = new URL(req.url!, origin);
    const query = path.searchParams;
    if (query.get('directory') !== session.directory) return res.writeHead(400).end();
    if (path.pathname === '/api/session/ses_1/clone' && req.method === 'POST') {
      let data = '';
      for await (const chunk of req) data += chunk;
      if (data !== '{}') return res.writeHead(400).end();
      return res.end(JSON.stringify({ ...session, id: 'ses_2', directory: 'D:\\项目 + 1', time: { updated: 100 } }));
    }
    if (path.pathname !== '/api/session/ses_1/message' || req.method !== 'GET') return res.writeHead(404).end();
    const cursor = query.get('cursor');
    const limit = Number(query.get('limit'));
    if (!limit || limit > 100 || (cursor ? !/^msg_\d+$/.test(cursor) : query.get('order') !== 'desc')) return res.writeHead(400).end();
    const high = cursor ? Number(cursor.slice(4)) : 612;
    const low = Math.max(0, high - limit + 1);
    const data = Array.from({ length: high - low + 1 }, (_, i) => message(high - i));
    const fault = query.get('fault');
    if (cursor && fault === 'http') return res.writeHead(409).end();
    if (cursor && fault === 'malformed') return res.end('{}');
    if (cursor && fault === 'mixed') data[0]!.info.sessionID = 'other';
    const next = cursor && fault === 'cycle' ? cursor : low ? 'msg_' + low : null;
    return res.end(JSON.stringify({ data, cursor: { next } }));
  });
  await new Promise<void>(resolve => server.listen(0, '127.0.0.1', resolve));
  const bound = server.address();
  if (!bound || typeof bound === 'string') throw new Error('Missing loopback listener');
  origin = 'http://127.0.0.1:' + bound.port;
});

afterAll(() => server.close());

async function request(path: string, method = 'GET', body?: unknown) {
  const response = await fetch(origin + path, { method, body: body ? JSON.stringify(body) : undefined });
  if (!response.ok) throw new Error('HTTP ' + response.status);
  return response.json();
}

describe('desktop session actions', () => {
  it('clones a session in the same directory and uses the new identity', async () => {
    const copy = await cloneDesktopSession(session, request, current);
    expect(copy).toMatchObject({ id: 'ses_2', title: session.title, updated: 100 });
    expect(await cloneDesktopSession(session, request, () => false)).toBeNull();
  });
  it('exports more than 500 rows in chronological order without repeated page boundaries', async () => {
    const content = await exportSessionContent(session, request, current);
    expect(content).toContain('# 大对话');
    expect(content?.match(/段落\[\d+\]/g)).toEqual(Array.from({ length: 613 }, (_, i) => '段落[' + i + ']'));
  });
  it.each(['http', 'cycle', 'malformed', 'mixed'])('rejects the entire export on a later page with %s', async fault => {
    await expect(exportSessionContent(session, path => request(path + '&fault=' + fault), current)).rejects.toThrow();
  });
  it('discards content after a host switch', async () => {
    let active = true;
    const result = await exportSessionContent(session, async path => {
      const page = await request(path);
      active = false;
      return page;
    }, () => active);
    expect(result).toBeNull();
  });
});
