import { parsePairingConnectionPayload } from './shared/lib/connectionPayload';
import type { I18nKey } from './shared/lib/i18n/messages/en';
import { connectionEditorFailureKey } from './connection-editor-core';
import type { Connection } from './model';

export type HomeSurfacePhase =
  | { phase: 'splash'; connectingLabel: string | null; recovery: 'none' | 'network' }
  | { phase: 'welcome'; hasSaved: boolean; latest: Connection | null; pendingReason?: 'pairing' }
  | { phase: 'connected' };

export function homeSurfacePhase(s: {
  connectionsReady: boolean; connection: Connection | null; connections: readonly Connection[];
  online: boolean; authExpired: boolean; relayAuthFailed?: boolean; everConnectedForHost?: boolean; recoveryElapsed?: boolean;
}): HomeSurfacePhase {
  if (!s.connectionsReady) return { phase: 'splash', connectingLabel: null, recovery: 'none' };
  if (!s.connection) return { phase: 'welcome', hasSaved: s.connections.length > 0, latest: s.connections[0] ?? null };
  if (s.authExpired) return { phase: 'welcome', hasSaved: s.connections.length > 0, latest: s.connection, pendingReason: 'pairing' };
  if (s.relayAuthFailed && s.everConnectedForHost) return { phase: 'splash', connectingLabel: s.connection.label, recovery: 'network' };
  if (!(s.everConnectedForHost ?? false) && (!s.online || s.relayAuthFailed)) return { phase: 'splash', connectingLabel: s.connection.label, recovery: s.recoveryElapsed ? 'network' : 'none' };
  return { phase: 'connected' };
}

const errorMessage = (error: unknown): string =>
  error instanceof Error ? error.message
    : error && typeof error === 'object' && 'message' in error && typeof error.message === 'string' ? error.message
    : typeof error === 'string' ? error : '';

export const isCameraScanCancelled = (error: unknown): boolean =>
  ['camera_cancelled', 'camera_scan_cancelled', '扫描已取消'].includes(errorMessage(error));

const CONNECT_ERROR_KEYS: Readonly<Record<string, I18nKey>> = {
  invalid_pairing: 'mobile.connect.link.invalid', pairing_expired: 'mobile.connect.pairing.expired',
  pairing_unreachable: 'mobile.connect.error.unreachable', host_unavailable: 'mobile.connect.error.unreachable',
  host_mismatch: 'mobile.connect.error.unreachable', pairing_failed: 'mobile.connect.error.authRequired',
  auth_required: 'mobile.connect.error.authRequired',
  invalid_url: 'mobile.connect.error.invalidUrl', camera_denied: 'mobile.connect.scan.permissionDenied',
  camera_permission_denied: 'mobile.connect.scan.permissionDenied', camera_unavailable: 'mobile.connect.scan.unsupported',
};

export function connectErrorKey(error: unknown): I18nKey {
  const msg = errorMessage(error).trim();
  return CONNECT_ERROR_KEYS[msg] ?? (msg.startsWith('connection_editor_') ? connectionEditorFailureKey(error) : 'mobile.connect.error.unreachable');
}

export function parseDirectOrPairingScan(raw: string): { kind: 'pairing'; link: string } | { kind: 'url'; url: string } | { kind: 'invalid' } {
  const trimmed = raw.trim();
  if (!trimmed || trimmed.length > 16384 || /[\s\u0000-\u001f]/.test(trimmed)) return { kind: 'invalid' };
  if (parsePairingConnectionPayload(trimmed)) return { kind: 'pairing', link: trimmed };
  if (/^(https?):\/\/([^/?#@]+)(\/?)$/i.test(trimmed) && !trimmed.includes('\\')) return { kind: 'url', url: trimmed.replace(/\/+$/, '') };
  return { kind: 'invalid' };
}

export function scanConnectingLabel(parsed: ReturnType<typeof parseDirectOrPairingScan>): string | null {
  if (parsed.kind === 'url') return parsed.url.replace(/^https?:\/\//i, '').replace(/\/+$/, '') || null;
  if (parsed.kind !== 'pairing') return null;
  return parsePairingConnectionPayload(parsed.link)?.label ?? null;
}
