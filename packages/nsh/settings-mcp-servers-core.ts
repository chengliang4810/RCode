import { record, text } from './model';
import { readSettingsCollection, settingsObject, settingsRows, type SettingsRequest } from './settings-protocol';

export type McpServerRow = {
  name: string;
  type: string;
  enabled: boolean;
  status: string;
  error?: string;
};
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
