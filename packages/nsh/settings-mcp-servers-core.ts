import { record, text } from './model';
import { readSettingsCollection, settingsObject, settingsRows, type SettingsRequest } from './settings-protocol';

export type McpServerRow = {
  name: string;
  type: string;
  enabled: boolean;
  status: string;
  error?: string;
};
export function mcpRuntimeDisabled(row?: { enabled?: boolean; status: string; error?: string }) {
  return !row?.status || row.enabled === false || row.status === 'disabled' || row.error === 'MCP_CONFIG_UNAVAILABLE';
}

export function mcpStatusKey(status: string) {
  if (status === 'disabled') return 'settings.mcp.sidebar.badge.disabled';
  if (status === 'disconnected') return 'settings.mcp.page.toast.disconnected';
  if (status === 'connected') return 'settings.mcp.page.status.label.connected';
  return undefined;
}
export async function readMcpServerRows(request: SettingsRequest, directory?: string): Promise<McpServerRow[]> {
  const location = directory ? `?location%5Bdirectory%5D=${encodeURIComponent(directory)}` : '';
  const [configuredRes, runtimeRes] = await Promise.allSettled([
    readSettingsCollection(request, 'mcp', directory),
    request(`/api/mcp${location}`).then(res => settingsRows(settingsObject(res).data)),
  ]);
  if (configuredRes.status === 'rejected' && runtimeRes.status === 'rejected') throw runtimeRes.reason;
  const configured = configuredRes.status === 'fulfilled' ? configuredRes.value : [];
  const runtime = runtimeRes.status === 'fulfilled' ? runtimeRes.value : [];
  const statusMap = new Map<string, { status: string; error?: string }>();
  for (const row of runtime) {
    const name = text(row.name);
    if (!name) continue;
    const status = record(row.status);
    const error = text(status.error);
    statusMap.set(name, { status: text(status.status) || text(row.status), ...(error ? { error } : {}) });
  }
  const seen = new Set<string>();
  if (!directory) {
    for (const row of [...configured, ...runtime]) {
      if (row.scope === 'project') seen.add(text(row.name));
    }
  }
  const merged: McpServerRow[] = [];
  for (const row of configured) {
    const name = text(row.name);
    if (!name || seen.has(name)) continue;
    seen.add(name);
    merged.push({
      name,
      type: text(row.type) || 'local',
      enabled: row.enabled !== false,
      ...(statusMap.get(name) ?? { status: '' }),
    });
  }
  for (const row of runtime) {
    const name = text(row.name);
    if (!name || seen.has(name)) continue;
    seen.add(name);
    merged.push({
      name,
      type: text(row.type) || 'local',
      enabled: true,
      ...(statusMap.get(name) ?? { status: '' }),
    });
  }
  return merged;
}
