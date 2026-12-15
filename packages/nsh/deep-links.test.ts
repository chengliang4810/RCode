import { describe, expect, it, vi } from 'vitest';
import { buildDeepLink } from './shared/apps/deepLinks';
import { deepLinkSettingsPage, nativePairingLink, parseNativeDeepLink, resolveDeepLinkTarget } from './deep-links';

describe('NSH external deep links', () => {
  it('accepts GCode links', () => {
    for (const scheme of ['gcode', 'GCODE']) {
      expect(parseNativeDeepLink(`${scheme}://session/ses_1?dir=%2Frepo%20one`)).toEqual({ type: 'session', sessionId: 'ses_1', directory: '/repo one' });
      expect(parseNativeDeepLink(`${scheme}://new?path=%2Frepo&prompt=hello%20world`)).toMatchObject({ type: 'new-session', directory: '/repo', prompt: 'hello world' });
    }
    expect(parseNativeDeepLink('gcode://project/%2Frepo')).toEqual({ type: 'open-project', directory: '/repo' });
    expect(parseNativeDeepLink('gcode://changes/src/app.ts?staged=true')).toEqual({ type: 'changes', path: 'src/app.ts', staged: true });
    const diff = { type: 'changes', path: 'src/有空格 #1.ts', staged: true } as const;
    expect(parseNativeDeepLink(buildDeepLink(diff))).toEqual(diff);
    expect(parseNativeDeepLink('gcode://view/instances')).toEqual({ type: 'view', target: 'instances' });
    expect(parseNativeDeepLink('gcode://sessions?filter=attention')).toEqual({ type: 'sessions', filter: 'attention' });
    expect(deepLinkSettingsPage('providers')).toBe('providers');
    expect(deepLinkSettingsPage('global-config')).toBeUndefined();
    for (const page of ['appearance', 'chat', 'sessions']) expect(deepLinkSettingsPage(page)).toBeUndefined();
    expect(deepLinkSettingsPage('notifications')).toBe('notifications');
    expect(deepLinkSettingsPage('voice')).toBe('voice');
    expect(deepLinkSettingsPage('skills')).toBeUndefined();
    expect(parseNativeDeepLink('gcode-nsh://session/ses_1')).toBeNull();
    expect(parseNativeDeepLink('https://example.invalid/session/ses_1')).toBeNull();
    expect(parseNativeDeepLink(`gcode://new?prompt=${'a'.repeat(16384)}`)).toBeNull();
  });

  it('rejects foreign schemes at the native redemption boundary', () => {
    const pairing = buildDeepLink({ type: 'connect', pairing: { v: 2, serverId: 'fixture-host', pairingId: 'fixture', secret: 'test-only', candidates: [{ type: 'lan', url: 'http://127.0.0.1:3000' }] } });
    expect(nativePairingLink(pairing)).toBe(pairing);
    for (const scheme of ['legacylink', 'legacylinky']) {
      expect(nativePairingLink(pairing.replace('gcode://', scheme + '://'))).toBeUndefined();
      expect(parseNativeDeepLink(scheme + '://session/ses_1')).toBeNull();
    }
    expect(nativePairingLink('gcode://connect?v=1&p=old')).toBeUndefined();
    expect(nativePairingLink('gcode://connect?v=2&p=invalid')).toBeUndefined();
  });

  it('resolves unindexed sessions through the captured Host and drops late replies', async () => {
    const session = { id: 'ses_1', directory: '/repo', title: 'Test' };
    const open = { session: vi.fn(), assistant: vi.fn() };
    const request = vi.fn().mockResolvedValue(session);
    const link = { type: 'session', sessionId: session.id } as const;
    await resolveDeepLinkTarget(link, { current: () => true, request }, [], [], open);
    expect(request).toHaveBeenCalledExactlyOnceWith('/api/session/ses_1');
    expect(open.session).toHaveBeenCalledExactlyOnceWith({ ...session, updated: 0 });

    open.session.mockClear();
    let current = true;
    const flight = resolveDeepLinkTarget(link, { current: () => current, request }, [], [], open);
    current = false;
    await expect(flight).rejects.toThrow('notification_stale');
    expect(open.session).not.toHaveBeenCalled();
  });
});
