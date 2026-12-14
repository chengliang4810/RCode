import { createConnection } from 'node:net';
import { WebSocketServer } from 'ws';

const chunk = 16 * 1024;
const windowSize = 128 * 1024;

export function attachGuiNetwork({ server, uiAuthController, isRequestOriginAllowed }) {
  const sockets = new WebSocketServer({ noServer: true, maxPayload: chunk + 4 });
  const upgrade = (req, socket, head) => {
    if (req.url.split('?')[0] !== '/api/gui-network/ws') return;
    if (!isRequestOriginAllowed(req) || !uiAuthController.resolveAuthContext(req)) return socket.destroy();
    sockets.handleUpgrade(req, socket, head, ws => {
      const clients = new Map();
      const send = value => ws.send(JSON.stringify(value));
      send({ type: 'ready', version: 1, chunk, window: windowSize, streams: 32, httpOrigin: 'http://localhost:' + server.address().port });
      ws.on('error', () => {});
      ws.on('close', () => { for (const { peer } of clients.values()) peer.destroy(); });
      ws.on('message', (packet, binary) => {
        if (binary) {
          const id = packet.readUInt32BE(0);
          clients.get(id)?.peer.write(packet.subarray(4), () => send({ type: 'credit', id, bytes: packet.length - 4 }));
          return;
        }
        const { type, id, hostname, port, bytes } = JSON.parse(String(packet));
        if (type === 'ping') return send({ type: 'pong' });
        if (type === 'fin') return clients.get(id)?.peer.end();
        if (type === 'close') return clients.get(id)?.peer.destroy();
        if (type === 'credit') {
          const stream = clients.get(id);
          if (stream) { stream.credit += bytes; stream.pump(); }
          return;
        }
        if (type !== 'open' || !['localhost', '127.0.0.1'].includes(hostname) || clients.has(id)) return ws.close(1008);
        const peer = createConnection({ host: '127.0.0.1', port, allowHalfOpen: true });
        const stream = { peer, credit: windowSize, pump() {
          while (stream.credit > 0 && peer.readableLength) {
            const data = peer.read(Math.min(chunk, stream.credit, peer.readableLength));
            if (!data) break;
            const header = Buffer.alloc(4);
            header.writeUInt32BE(id);
            stream.credit -= data.length;
            ws.send(Buffer.concat([header, data]));
          }
        } };
        clients.set(id, stream);
        peer.on('connect', () => send({ type: 'opened', id, credit: windowSize }));
        peer.on('readable', stream.pump);
        peer.on('end', () => send({ type: 'fin', id }));
        peer.on('error', () => {});
        peer.on('close', () => { clients.delete(id); send({ type: 'close', id }); });
      });
    });
  };
  server.on('upgrade', upgrade);
  return { stop() {
    server.off('upgrade', upgrade);
    for (const socket of sockets.clients) socket.terminate();
    sockets.close();
  } };
}
