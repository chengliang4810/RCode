import { describe, expect, it, vi } from 'vitest';
import {
  mcpRuntimeDisabled,
  mcpStatusKey,
  readMcpServerRows,
} from './settings-mcp-servers-core';

describe('settings-mcp-servers-core', () => {
  it('distinguishes a temporary disconnect from a disabled server or unavailable configuration', () => {
    expect(mcpRuntimeDisabled({ status: 'disconnected' })).toBe(false);
    expect(mcpRuntimeDisabled({ status: 'connected' })).toBe(false);
    expect(mcpRuntimeDisabled({ status: 'failed', error: 'MCP_TIMEOUT' })).toBe(false);
    expect(mcpRuntimeDisabled({ status: 'failed', error: 'MCP_CONFIG_UNAVAILABLE' })).toBe(true);
    expect(mcpRuntimeDisabled({ status: 'disabled' })).toBe(true);
    expect(mcpRuntimeDisabled({ status: 'disconnected', enabled: false })).toBe(true);
    expect(mcpRuntimeDisabled({ status: '' })).toBe(true);
    expect(mcpStatusKey('disabled')).not.toBe(mcpStatusKey('disconnected'));
  });
  it('merges configured and runtime MCP rows and degrades cleanly when runtime read fails', async () => {
    const request = vi.fn(async (path: string) => {
      if (path.startsWith('/api/config/mcp')) {
        return [{ name: 'context7', type: 'remote', enabled: true }, { name: 'private', scope: 'project' }];
      }
      if (path.startsWith('/api/mcp')) {
        return {
          data: [
            { name: 'context7', status: { status: 'connected' } },
            { name: 'example', type: 'local', status: 'connected' },
            { name: 'private', status: 'connected' },
          ],
        };
      }
      throw new Error('unexpected');
    });
    const rows = await readMcpServerRows(request);
    expect(rows).toEqual([
      { name: 'context7', type: 'remote', enabled: true, status: 'connected' },
      { name: 'example', type: 'local', enabled: true, status: 'connected' },
    ]);

    const degradedReq = vi.fn(async (path: string) => {
      if (path.startsWith('/api/config/mcp')) {
        return [{ name: 'context7', type: 'remote', enabled: true }];
      }
      throw new Error('offline');
    });
    const degraded = await readMcpServerRows(degradedReq);
    expect(degraded).toEqual([{ name: 'context7', type: 'remote', enabled: true, status: '' }]);
  });
});
