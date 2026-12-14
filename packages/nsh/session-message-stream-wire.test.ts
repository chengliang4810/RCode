import { createServer } from 'node:http';
import { once } from 'node:events';
import { expect, test } from 'vitest';
import { createTunnelHost } from './tests/relay/tunnel-host.mjs';
import { createClientHandshake, createHostHandshake } from './tests/relay/handshake';
import { generateEcdhKeyPair, exportPublicKeyJwk } from './tests/relay/crypto';
import { createFragmentAssembler, encodeFragmentedMessage } from './tests/relay/tunnel-codec';
import { decodeTunnelFrame, encodeJsonPayload, encodeTunnelFrame, TunnelFrameType } from './tests/relay/wire.mjs';

test('native relay fixture preserves fragmented binary messages across encrypted frames', async () => {
  const identity = await generateEcdhKeyPair();
  const host = createHostHandshake(identity.privateKey);
  const client = await createClientHandshake(await exportPublicKeyJwk(identity.publicKey), { batch: false });
  const ready = await host.handleText(client.helloText);
  if (ready.type !== 'established' || !ready.replyText) throw Error('missing host reply');
  const result = await client.handleText(ready.replyText);
  if (result.type !== 'established') throw Error('missing client channel');
  expect(result.batch).toBe(false);
  const assembler = createFragmentAssembler();
  const original = new TextEncoder().encode('窗口消息'.repeat(16000));
  const frames = encodeFragmentedMessage(TunnelFrameType.WsBinary, 3, original);
  expect(frames.length).toBeGreaterThan(1);
  let merged: Uint8Array | null = null;
  for (const frame of frames) {
    const encrypted = await result.channel.encryptor.encrypt(frame);
    const received = await ready.channel.decryptor.decrypt(encrypted);
    merged = assembler.push(decodeTunnelFrame(received));
  }
  expect(merged && Buffer.from(merged).equals(original)).toBe(true);
});

test('relay preserves the mint Date header and expiry body across loopback HTTP', async () => {
  const date = 'Wed, 01 Jan 2020 00:00:00 GMT';
  const body = { expiresAt: 1_577_836_860_000 };
  const server = createServer((request, response) => {
    if (request.method !== 'POST' || request.url !== '/auth/url-token') return response.writeHead(404).end();
    response.writeHead(200, { Date: date, 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
    response.end(JSON.stringify(body));
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const address = server.address();
  if (!address || typeof address === 'string') throw Error('missing server port');
  const frames: ReturnType<typeof decodeTunnelFrame>[] = [];
  const host = createTunnelHost({
    authorizeRequest: async (req: { url: string }) => req.url === '/auth/url-token',
    getLocalPort: () => address.port,
    sendFrame: (frame: Uint8Array) => { frames.push(decodeTunnelFrame(frame)); },
  });
  try {
    await host.handleFrame(encodeTunnelFrame(TunnelFrameType.HttpRequest, 1, encodeJsonPayload({ method: 'POST', path: '/auth/url-token', query: '', headers: {} })));
    await host.handleFrame(encodeTunnelFrame(TunnelFrameType.StreamEnd, 1, new Uint8Array()));
    await expect.poll(() => frames.at(-1)?.frameType).toBe(TunnelFrameType.StreamEnd);
    const head = frames.find(frame => frame.frameType === TunnelFrameType.HttpResponse)!;
    expect(JSON.parse(new TextDecoder().decode(head.payload))).toMatchObject({ status: 200, headers: { date, 'cache-control': 'no-store' } });
    const text = frames.filter(frame => frame.frameType === TunnelFrameType.HttpBody).map(frame => new TextDecoder().decode(frame.payload)).join('');
    expect(JSON.parse(text)).toEqual(body);
  } finally {
    host.close();
    server.closeAllConnections();
    server.close();
  }
});
