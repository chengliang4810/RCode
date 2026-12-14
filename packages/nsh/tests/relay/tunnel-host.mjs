import { WebSocket } from 'ws';
import { TunnelFrameType as Type, decodeTunnelFrame, encodeJsonPayload, encodeTunnelFrame } from './wire.mjs';
import { chunkPayload, createFragmentAssembler, encodeFragmentedMessage } from './tunnel-codec.ts';

export function createTunnelHost({ authorizeRequest, getLocalPort, sendFrame }) {
  const streams = new Map();
  const fragments = createFragmentAssembler();
  const send = (type, id, bytes = new Uint8Array()) => sendFrame(encodeTunnelFrame(type, id, bytes));
  function end(id) {
    const stream = streams.get(id);
    streams.delete(id);
    fragments.dropStream(id);
    stream?.abort?.abort();
    stream?.socket?.terminate();
  }
  async function http(id, stream) {
    const { method, headers, url, chunks, abort } = stream;
    try {
      const response = await fetch(url, { method, headers, signal: abort.signal, redirect: 'manual',
        ...(chunks.length ? { body: Buffer.concat(chunks) } : {}) });
      await send(Type.HttpResponse, id, encodeJsonPayload({ status: response.status, headers: Object.fromEntries(response.headers) }));
      if (response.body) for await (const bytes of response.body) {
        for (const chunk of chunkPayload(bytes)) await send(Type.HttpBody, id, chunk);
      }
      await send(Type.StreamEnd, id);
    } catch {
      if (!abort.signal.aborted) await send(Type.StreamAbort, id, encodeJsonPayload({ reason: 'http_failed' }));
    } finally {
      if (streams.get(id) === stream) end(id);
    }
  }
  function openSocket(id, url, protocols, headers) {
    const socket = new WebSocket(url, protocols, { headers, origin: url.origin.replace('ws:', 'http:'), followRedirects: false });
    streams.set(id, { socket });
    socket.on('open', () => send(Type.WsOpened, id, encodeJsonPayload({ protocol: socket.protocol })));
    socket.on('message', (data, binary) => {
      for (const frame of encodeFragmentedMessage(binary ? Type.WsBinary : Type.WsText, id, data)) sendFrame(frame);
    });
    socket.on('error', () => {});
    socket.on('close', (code, reason) => {
      if (!streams.has(id)) return;
      streams.delete(id);
      fragments.dropStream(id);
      send(Type.WsClose, id, encodeJsonPayload({ code, reason: reason.toString() }));
    });
  }
  async function handleFrame(bytes) {
    const frame = decodeTunnelFrame(bytes);
    const { frameType: type, streamId: id } = frame;
    const payload = fragments.push(frame);
    if (!payload) return;
    if (type === Type.Ping) return send(Type.Pong, id, payload);
    if (type === Type.StreamAbort || type === Type.WsClose) return end(id);
    if (type === Type.HttpRequest || type === Type.WsOpen) {
      const ws = type === Type.WsOpen;
      const { path, query, headers = {}, method, protocols = [] } = JSON.parse(new TextDecoder().decode(payload));
      const url = new URL((ws ? 'ws' : 'http') + '://127.0.0.1:' + getLocalPort());
      url.pathname = path;
      url.search = query;
      const request = { url: url.pathname + url.search, method: ws ? 'GET' : method, headers: ws ? { ...headers, upgrade: 'websocket' } : headers };
      if (!await authorizeRequest(request)) {
        if (ws) return send(Type.WsClose, id, encodeJsonPayload({ code: 4001, reason: 'unauthorized' }));
        await send(Type.HttpResponse, id, encodeJsonPayload({ status: 401, headers: {} }));
        return send(Type.StreamEnd, id);
      }
      if (ws) return openSocket(id, url, protocols, headers);
      const stream = { method, headers, url, chunks: [], size: 0, abort: new AbortController() };
      streams.set(id, stream);
      if (method === 'GET' || method === 'HEAD') void http(id, stream);
      return;
    }
    const stream = streams.get(id);
    if (!stream) return;
    if (type === Type.HttpBody) {
      stream.size += payload.length;
      if (stream.size > 25 * 1024 * 1024) throw Error('oversized fixture request');
      stream.chunks.push(payload);
    } else if (type === Type.StreamEnd && stream.chunks) {
      void http(id, stream);
    } else if (type === Type.WsText || type === Type.WsBinary) {
      stream.socket.send(payload, { binary: type === Type.WsBinary });
    }
  }
  return { handleFrame, close() { for (const id of streams.keys()) end(id); } };
}
