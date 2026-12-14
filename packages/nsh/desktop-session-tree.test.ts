import { execFile } from 'node:child_process';
import { mkdtempSync, mkdirSync, writeFileSync, rmSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { resolveNshBinSync } from './scripts/nsh-toolchain.mjs';
import { createServer } from 'node:http';
import { once } from 'node:events';
import { expect, it } from 'vitest';
import { branchRequest, createTreeReader, loadSessionTree, restoreRequest, switchTreeBranch, TreeChanged } from './desktop-session-tree-core';

const entries = [
  { id: 'a', parentID: null, type: 'message', role: 'user', preview: 'first\nquestion', navigable: true, leafID: 'a' },
  { id: 'b', parentID: 'a', type: 'message', role: 'assistant', navigable: true, leafID: 'tool' },
  { id: 'tool', parentID: 'b', type: 'message', role: 'toolResult' },
  { id: 'c', parentID: 'a', type: 'message', role: 'assistant', navigable: true, leafID: 'c' },
  { id: 'meta', parentID: 'c', type: 'custom' },
  { id: 'd', parentID: 'tool', type: 'message', role: 'user', navigable: true, leafID: 'd' },
  { id: 'e', parentID: 'd', type: 'message', role: 'assistant', navigable: false, leafID: null },
];

function page(leafID: string | null, start: number, end: number) {
  const path = new Set<string>();
  let next = leafID;
  while (next) {
    path.add(next);
    next = entries.find(node => node.id === next)?.parentID ?? null;
  }
  const data = entries.slice(start, end).map(entry => ({ ...entry, onBranch: path.has(entry.id) }));
  return { leafID, total: entries.length, data, cursor: { next: end < entries.length ? data.at(-1)!.id : null } };
}

async function withTree(run: (url: string) => Promise<void>) {
  let leafID: string | null = 'meta';
  const server = createServer(async (req, res) => {
    const url = new URL(req.url!, 'http://localhost');
    const send = (status: number, value: unknown) => {
      res.writeHead(status, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify(value));
    };
    if (url.searchParams.get('directory') !== '/a b') return send(400, {});
    if (req.method === 'GET' && url.pathname === '/tree' && url.searchParams.get('limit') === '500') {
      const cursor = url.searchParams.get('cursor');
      const start = cursor ? entries.findIndex(e => e.id === cursor) + 1 : 0;
      return send(200, page(leafID, start, start + 2));
    }
    if (req.method !== 'POST' || url.pathname !== '/branch') return send(404, {});
    let text = '';
    for await (const chunk of req) text += chunk;
    const body = JSON.parse(text);
    if (body.expectedLeafID !== leafID) return send(409, {});
    if (Object.keys(body).length !== 2 || !('leafID' in body)) return send(400, {});
    leafID = body.leafID;
    send(200, { leafID });
  });
  server.listen(0, '127.0.0.1');
  try {
    await once(server, 'listening');
    const address = server.address();
    if (!address || typeof address === 'string') throw new Error('missing port');
    const url = 'http://127.0.0.1:' + address.port;
    await run(url);
  } finally {
    server.close();
    server.closeAllConnections();
  }
}

it('paginates over HTTP, switches to complete tool boundaries and returns to the exact original metadata leaf', () => withTree(async url => {
    const abort = new AbortController();
    const lane = {
      current: () => !abort.signal.aborted,
      async request(path: string, method = 'GET', body?: unknown) {
        const response = await fetch(url + path, { method, body: JSON.stringify(body) });
        const result = await response.json();
        if (!response.ok) throw new Error(String(response.status));
        return result;
      },
    };
    const load = () => loadSessionTree(lane, '/tree?directory=%2Fa%20b');
    const branch = (change: NonNullable<ReturnType<typeof branchRequest>>) => switchTreeBranch(lane, '/branch?directory=%2Fa%20b', change);
    const first = await load();
    expect(first.nodes.map(row => row.id)).toEqual([null, 'a', 'b', 'd', 'e', 'c']);
    expect(first.nodes.map(row => row.branch)).toEqual([0, 0, 1, 0, 0, 2]);
    expect(first.nodes[1]?.preview).toBe('first question');
    expect(first.active).toBe(5);
    expect(branchRequest(first, 4)).toBeNull();
    expect(branchRequest(first, 5)).toBeNull();
    expect(restoreRequest(first, first.leafID)).toBeNull();
    const change = branchRequest(first, 2)!;
    expect(change).toEqual({ leafID: 'tool', expectedLeafID: 'meta' });
    await branch(change);
    await expect(branch(change)).rejects.toThrow('409');
    const second = await load();
    expect(second.active).toBe(2);
    await branch(branchRequest(second, 0)!);
    const root = await load();
    expect(root.leafID).toBeNull();
    expect(root.active).toBe(0);
    expect(restoreRequest(root, undefined)).toBeNull();
    expect(restoreRequest(first, null)).toEqual({ leafID: null, expectedLeafID: 'meta' });
    await branch(restoreRequest(root, first.leafID)!);
    expect(await load()).toEqual(first);
    abort.abort();
    await expect(branch(change)).rejects.toThrow(TreeChanged);
    await expect(load()).rejects.toThrow(TreeChanged);
}));

it('rejects stale, orphaned and truncated pages without showing an empty tree', () => {
  const reader = createTreeReader();
  reader.append(page('meta', 0, 2));
  expect(() => reader.finish()).toThrow(TreeChanged);
  expect(() => reader.append(page('tool', 2, 7))).toThrow(TreeChanged);
  expect(() => createTreeReader().append(page('meta', 1, 7))).toThrow(TreeChanged);
  expect(() => createTreeReader().append({ ...page(null, 0, 1), cursor: { next: null } })).toThrow(TreeChanged);
  expect(() => createTreeReader().append({})).toThrow();
});

it('accepts an authoritative empty session and handles long histories without recursion', () => {
  const empty = createTreeReader();
  empty.append({ data: [], total: 0, cursor: { next: null }, leafID: null });
  expect(empty.finish().nodes).toHaveLength(1);
  const deep = createTreeReader();
  const data = Array.from({ length: 15000 }, (_, i) => ({ id: String(i), parentID: i ? String(i - 1) : null, type: 'message', role: 'user', navigable: true, leafID: String(i), onBranch: true }));
  deep.append({ data, total: data.length, cursor: { next: null }, leafID: String(data.length - 1) });
  expect(deep.finish().active).toBe(data.length);
});
it.each(['windows', 'macos'])('opens the %s desktop tree, shows sibling indentation, switches and restores the current branch', async platform => {
  const cwd = path.dirname(fileURLToPath(import.meta.url));
  const parent = path.join(cwd, '.nsh', 'test');
  mkdirSync(parent, { recursive: true });
  const directory = mkdtempSync(path.join(parent, 'desktop-tree-'));
  const entry = path.join(directory, 'entry.tsx');
  const host = path.join(directory, 'host.js');
  const steps = path.join(directory, 'tree.test.ts');
  try {
    writeFileSync(entry, [
      "import { mount, signal, View } from 'nsh';",
      "import { DesktopSessionTree } from '../../../desktop-session-tree';",
      "import { bindRequest } from '../../../runtime';",
      "mount(() => {",
      " const target = signal({ id: 'trial', directory: '/a b', title: 'Trial', updated: 1 });",
      " const request = bindRequest({hostID:'local',lease:'tree-test'});",
      " const current = () => !!target();",
      " return <View style={{width:220,height:640,overflow:'hidden'}}><DesktopSessionTree session={target} lane={{lane: () => ({ request, current })}} onClose={() => target.set(null)} onChanged={() => {}} /></View>;",
      "});",
    ].join('\n'));
    const prefix = Array.from({ length: 40 }, (_, index) => ({
      type: 'message', role: 'user', id: 'p' + index, parentID: index === 0 ? null : 'p' + (index - 1),
      leafID: 'p' + index, navigable: true, onBranch: true, preview: String(index),
    }));
    const pages = Object.fromEntries(['meta', 'tool'].map(id => {
      const snapshot = page(id, 0, entries.length);
      snapshot.data[0]!.parentID = prefix.at(-1)!.id;
      return [id, { ...snapshot, data: [...prefix, ...snapshot.data], total: prefix.length + entries.length }];
    }));
    writeFileSync(host, [
      'export const params = {desktop:true,platform:' + JSON.stringify(platform) + '};',
      'export function createHost() { let leaf = "meta"; let first = true; return { call(name, input) {',
      ' if (name !== "runtime.request") return null;',
      ' if (!input.path.startsWith("/api/session/trial/") || input.expectedHost?.lease !== "tree-test") throw new Error("Unexpected request");',
      ' const pages = ' + JSON.stringify(pages) + ';',
      ' if (input.method === "GET" && input.path === "/api/session/trial/tree?directory=%2Fa%20b&limit=500") {',
      '   if (first) { first = false; return {status:503,body:{}}; }',
      '   return {status:200,body:pages[leaf]};',
      ' }',
      ' if (input.method !== "POST" || input.path !== "/api/session/trial/branch?directory=%2Fa%20b") throw new Error("Unexpected mutation");',
      ' if (!pages[input.body.leafID] || input.body.expectedLeafID !== leaf) return {status:409,body:{}};',
      ' leaf = input.body.leafID; return {status:200,body:{leafID:leaf}};',
      '} }; }',
    ].join('\n'));
    writeFileSync(steps, [
      'import { open, test, expect } from "nsh/test";',
      'test("native branches",async () => {',
      ' const app = await open(' + JSON.stringify(entry) + ', {platform:' + JSON.stringify(platform) + ',width:1100,height:800,network:"live"});',
      ' const id = "id:desktop-session-tree-";',
      ' await app.waitFor(id+"retry"); await app.press(id+"retry"); await app.waitFor(id+"current-c");',
      ' expect(app.layout(id+"overlay").width).toBe(1100);',
      ' expect(app.layout(id+"list").width).toBeGreaterThan(480);',
      ' expect(app.layout(id+"list").x).toBeGreaterThan(220);',
      ' expect(app.layout(id+"current-c").y).toBeGreaterThan(app.layout(id+"list").y);',
      ' expect(app.layout(id+"current-c").y).toBeLessThan(app.layout(id+"list").y + app.layout(id+"list").height);',
      ' expect(app.layout(id+"role-b").x).toBeGreaterThan(app.layout(id+"role-a").x);',
      ' expect(app.layout(id+"role-c").x).toBe(app.layout(id+"role-b").x);',
      ' await app.press(id+"node-b"); await app.press(id+"switch");',
      ' await app.waitFor(id+"current-b");',
      ' await app.press(id+"original"); await app.waitFor(id+"current-c");',
      '});',
    ].join('\n'));
    const result = await promisify(execFile)(resolveNshBinSync(), ['test', steps, '--web-host', host], { cwd, timeout: 45000, windowsHide: true });
    expect(result.stdout + result.stderr).not.toMatch(/ReferenceError|TypeError/);
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}, 60000);
