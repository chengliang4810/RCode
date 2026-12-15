import { describe, expect, it } from 'vitest';
import { nativePairingLink } from './deep-links';
import { parseDirectOrPairingScan } from './mobile-init-model';
import { encodePairingConnectionPayload, parsePairingConnectionPayload } from './shared/lib/connectionPayload';
import {
  DEFAULT_PAIRING_RELAY_URL,
  buildCreatePairingRequest,
  createdPairingPayload,
  tourPairingRequest,
  defaultPairingTransport,
  devicePlatformBadge,
  initialPairingRelayUrl,
  isPairedClientOnline,
  normalizePairingRelayUrl,
  parsePairedClients,
  parsePairingTransports,
  parsePendingPairings,
} from './desktop-device-pairing-core';

describe('desktop-device-pairing-core', () => {
  const pairing = { id: 'pair', secret: 'synthetic' };
  const lan = { type: 'lan', url: 'http://192.168.1.2:3400' };
  const relay = {
    type: 'relay', serverId: 'host!~', relayUrl: 'wss://relay.example.invalid/ws',
    hostEncPubJwk: { kty: 'EC', crv: 'P-256', x: 'test-x', y: 'test-y' },
  };

  it('binds desktop QR codes to the server returned by session creation across direct and relay transports', () => {
    for (const candidates of [[lan], [relay], [lan, relay]]) {
      const server = { serverId: relay.serverId, label: '主机', candidates };
      const payload = createdPairingPayload({ pairing, server }, undefined);
      const link = encodePairingConnectionPayload(payload);
      expect(parsePairingConnectionPayload(link)).toEqual({ v: 2, serverId: server.serverId, pairingId: pairing.id, secret: pairing.secret, label: server.label, candidates });
      expect(nativePairingLink(link)).toBe(link);
      expect(parseDirectOrPairingScan(link)).toEqual({ kind: 'pairing', link });
    }
  });

  it('rejects invalid host IDs before candidate filtering, QR creation or native redemption', () => {
    const invalidHosts = [undefined, null, 1, '', ' ', ' host', 'host ', 'a b', '主机', 'a\n', 'a\x7f'];
    const servers = [
      ...invalidHosts.map(serverId => ({ serverId, candidates: [lan] })),
      ...[undefined, 'other', ' host!~', 'host!~ '].map(serverId => ({
        serverId: relay.serverId, candidates: [lan, relay, { ...relay, serverId, relayUrl: '' }],
      })),
    ];
    for (const server of servers) {
      expect(() => createdPairingPayload({ pairing, server }, undefined)).toThrow();
      const data = JSON.stringify({ v: 2, pairingId: pairing.id, secret: pairing.secret, ...server });
      const link = 'gcode://connect?v=2&p=' + Buffer.from(data).toString('base64url');
      expect(nativePairingLink(link)).toBeUndefined();
      expect(parseDirectOrPairingScan(link)).toEqual({ kind: 'invalid' });
    }
  });

  it('rejects ambiguous query parameters on both desktop and mobile', () => {
    const server = { serverId: relay.serverId, candidates: [lan] };
    const link = encodePairingConnectionPayload(createdPairingPayload({ pairing, server }, undefined));
    for (const suffix of ['&v=2', '&p=extra', '&%70=extra', '&%76=2']) {
      for (const value of [link + suffix, link.replace('?', '?' + suffix.slice(1) + '&')]) {
        expect(nativePairingLink(value)).toBeUndefined();
        expect(parseDirectOrPairingScan(value)).toEqual({ kind: 'invalid' });
      }
    }
  });

  it('never substitutes a desktop-only loopback address for a mobile onboarding transport', () => {
    const local = 'http://127.0.0.1:3000';
    expect(tourPairingRequest({ local }, true)).toBeNull();
    expect(tourPairingRequest({ local, relayAvailable: true }, false)).toBeNull();
    expect(tourPairingRequest({ local, relayAvailable: true }, true)).toEqual({
      allowedClientKinds: ['mobile', 'desktop'], includeRelay: true, includeDirect: false,
    });
    expect(tourPairingRequest({ local, lan: lan.url }, true)).toEqual({
      allowedClientKinds: ['mobile', 'desktop'], serverUrl: lan.url, includeRelay: false, includeDirect: true,
    });
  });

  it('normalizes ws/wss relay URLs and rejects invalid or credentialed URLs', () => {
    expect(normalizePairingRelayUrl(' wss://relay.example/ws?token=1#frag ')).toBe('wss://relay.example/ws');
    expect(normalizePairingRelayUrl('ws://127.0.0.1:8787/ws')).toBe('ws://127.0.0.1:8787/ws');
    expect(normalizePairingRelayUrl('https://relay.example/ws')).toBeNull();
    expect(normalizePairingRelayUrl('wss://user:pass@relay.example/ws')).toBeNull();
    expect(normalizePairingRelayUrl('')).toBeNull();
  });

  it('parses pairing transports and selects defaults', () => {
    const opts = parsePairingTransports(
      {
        serverName: 'ALICE-MAC',
        local: 'http://127.0.0.1:3000',
        lan: 'http://192.168.1.10:3000',
        relayAvailable: true,
        relayUrl: 'wss://relay.example.invalid/ws',
        relayUrlLocked: false,
      },
      false,
    );
    expect(opts).toEqual({
      serverName: 'ALICE-MAC',
      localUrl: 'http://127.0.0.1:3000',
      lanUrl: 'http://192.168.1.10:3000',
      relayAvailable: true,
      relayUrl: 'wss://relay.example.invalid/ws',
      relayUrlLocked: false,
      remoteHost: false,
    });
    expect(defaultPairingTransport(opts)).toBe('relay');
    expect(initialPairingRelayUrl(opts, 'wss://custom.example/ws')).toBe('wss://custom.example/ws');

    const lockedOpts = { ...opts, relayUrlLocked: true };
    expect(initialPairingRelayUrl(lockedOpts, 'wss://custom.example/ws')).toBe('wss://relay.example.invalid/ws');

    const remoteOpts = { ...opts, remoteHost: true };
    expect(initialPairingRelayUrl(remoteOpts, 'wss://custom.example/ws')).toBe('wss://relay.example.invalid/ws');

    const lanOnly = parsePairingTransports(
      { local: 'http://127.0.0.1:3000', lan: 'http://192.168.1.10:3000', relayAvailable: false },
      false,
    );
    expect(defaultPairingTransport(lanOnly)).toBe('lan');
    expect(initialPairingRelayUrl(lanOnly, null)).toBe(DEFAULT_PAIRING_RELAY_URL);
  });

  it('maps transport mode + fallback to exact pairing session request payloads', () => {
    const opts = parsePairingTransports(
      {
        serverName: 'ALICE-MAC',
        local: 'http://127.0.0.1:3000',
        lan: 'http://192.168.1.10:3000',
        relayAvailable: true,
        relayUrl: DEFAULT_PAIRING_RELAY_URL,
      },
      false,
    );

    expect(
      buildCreatePairingRequest({
        transport: 'relay',
        fallback: true,
        label: 'ALICE-MAC',
        relayUrlInput: DEFAULT_PAIRING_RELAY_URL,
        opts,
      }),
    ).toEqual({
      ok: true,
      body: {
        label: 'ALICE-MAC',
        allowedClientKinds: ['mobile', 'desktop'],
        serverUrl: 'http://192.168.1.10:3000',
        includeRelay: true,
        includeDirect: true,
        relayUrl: DEFAULT_PAIRING_RELAY_URL,
      },
    });

    expect(
      buildCreatePairingRequest({
        transport: 'relay',
        fallback: false,
        label: '  ',
        relayUrlInput: 'wss://self-hosted.example/ws',
        opts,
      }),
    ).toEqual({
      ok: true,
      body: {
        allowedClientKinds: ['mobile', 'desktop'],
        includeRelay: true,
        includeDirect: false,
        relayUrl: 'wss://self-hosted.example/ws',
      },
    });

    expect(
      buildCreatePairingRequest({
        transport: 'lan',
        fallback: false,
        label: 'Home',
        relayUrlInput: 'not-a-url',
        opts,
      }),
    ).toEqual({
      ok: true,
      body: {
        label: 'Home',
        allowedClientKinds: ['mobile', 'desktop'],
        serverUrl: 'http://192.168.1.10:3000',
        includeRelay: false,
        includeDirect: true,
      },
    });

    expect(
      buildCreatePairingRequest({
        transport: 'local',
        fallback: true,
        label: 'Local',
        relayUrlInput: 'not-a-url',
        opts,
      }),
    ).toEqual({
      ok: true,
      body: {
        label: 'Local',
        allowedClientKinds: ['mobile', 'desktop'],
        serverUrl: 'http://127.0.0.1:3000',
        includeRelay: false,
        includeDirect: true,
      },
    });

    expect(
      buildCreatePairingRequest({
        transport: 'relay',
        fallback: true,
        label: 'Bad',
        relayUrlInput: 'https://invalid.example',
        opts,
      }),
    ).toEqual({ ok: false, error: 'invalid_relay_url' });
  });

  it('parses paired clients, pending pairings, online state, and platform badges', () => {
    const now = Date.parse('2026-12-08T10:00:00Z');
    const clients = parsePairedClients({
      clients: [
        { id: 'c1', label: 'NSH Relay 验证', devicePlatform: 'ios', lastTransport: 'relay', lastUsedAt: '2026-12-08T09:59:30Z' },
        { id: 'c2', label: 'Local Mac', clientKind: 'desktop-local', devicePlatform: 'darwin' },
        { id: 'c3', label: 'Revoked', revokedAt: '2026-12-08T09:59:50Z', connected: true },
      ],
    });
    expect(clients).toHaveLength(3);
    expect(isPairedClientOnline(clients[0]!, now)).toBe(true);
    expect(isPairedClientOnline(clients[1]!, now)).toBe(true);
    expect(isPairedClientOnline(clients[2]!, now)).toBe(false);

    expect(devicePlatformBadge('ios')).toEqual({ label: 'iOS', icon: 'device-ios' });
    expect(devicePlatformBadge('darwin')).toEqual({ label: 'macOS', icon: 'device-macos' });
    expect(devicePlatformBadge('win32')).toEqual({ label: 'Windows', icon: 'device-windows' });
    expect(devicePlatformBadge('unknown')).toBeNull();

    const pending = parsePendingPairings({
      pending: [{ id: 'p1', label: 'ALICE-MAC', usesRelay: true }],
    });
    expect(pending).toEqual([{ id: 'p1', label: 'ALICE-MAC', usesRelay: true, expiresAt: undefined }]);
  });
});
