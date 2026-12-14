import type { SettingsRequestLane } from './settings-protocol';

type Leaf = string | null;
export type TreeNode = {
  id: Leaf;
  leafID: Leaf;
  role: 'user' | 'assistant' | 'root';
  preview: string;
  depth: number;
  branch: number;
  onBranch: boolean;
  navigable: boolean;
};
export type TreeSnapshot = { nodes: TreeNode[]; leafID: Leaf; active: number };

export class TreeChanged extends Error {}

function object(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error('Invalid tree response');
  return value as Record<string, unknown>;
}

function id(value: unknown): string {
  if (typeof value !== 'string' || !value) throw new Error('Invalid tree ID');
  return value;
}

function leaf(value: unknown): Leaf {
  return value === null ? null : id(value);
}

export function createTreeReader() {
  const root: TreeNode = { id: null, leafID: null, role: 'root', preview: '', depth: 0, branch: 0, onBranch: true, navigable: true };
  const visible = new Map<Leaf, TreeNode>([[null, root]]);
  const children = new Map<TreeNode, TreeNode[]>();
  let total: number | undefined;
  let current: Leaf = null;
  let last: Leaf = null;

  function append(value: unknown): Leaf {
    const page = object(value);
    if (!Array.isArray(page.data) || typeof page.total !== 'number' || !Number.isSafeInteger(page.total) || page.total < 0) throw new Error('Invalid tree page');
    const active = leaf(page.leafID);
    if (total !== undefined && (total !== page.total || current !== active)) throw new TreeChanged();
    total = page.total;
    current = active;
    for (const raw of page.data) {
      const row = object(raw);
      last = id(row.id);
      const parent = visible.get(leaf(row.parentID));
      if (!parent || visible.has(last)) throw new TreeChanged();
      if (row.type !== 'message' || (row.role !== 'user' && row.role !== 'assistant')) {
        visible.set(last, parent);
        continue;
      }
      if (typeof row.navigable !== 'boolean' || typeof row.onBranch !== 'boolean') throw new Error('Invalid message node');
      const node: TreeNode = {
        id: last, leafID: row.navigable ? id(row.leafID) : null, role: row.role,
        preview: typeof row.preview === 'string' ? row.preview.replace(/\s+/g, ' ').trim() : '',
        depth: 0, branch: 0, onBranch: row.onBranch, navigable: row.navigable,
      };
      visible.set(last, node);
      const siblings = children.get(parent);
      if (siblings) siblings.push(node);
      else children.set(parent, [node]);
    }
    const next = leaf(object(page.cursor).next);
    const count = visible.size - 1;
    if (count > total || (next === null ? count !== total : next !== last || !page.data.length || count >= total)) throw new TreeChanged();
    return next;
  }

  function finish(): TreeSnapshot {
    const selected = visible.get(current);
    if (!selected || !selected.onBranch || visible.size - 1 !== total) throw new TreeChanged();
    const nodes: TreeNode[] = [];
    const stack = [root];
    let active = 0;
    let branch = 0;
    while (stack.length) {
      const node = stack.pop()!;
      if (node === selected) active = nodes.length;
      nodes.push(node);
      const group = children.get(node);
      if (!group) continue;
      if (group.length > 1) {
        for (const child of group) {
          child.depth = node.depth + 1;
          child.branch = ++branch;
        }
      } else group[0]!.depth = node.depth;
      for (let i = group.length - 1; i >= 0; i--) stack.push(group[i]!);
    }
    return { nodes, leafID: current, active };
  }
  return { append, finish };
}

export async function loadSessionTree(lane: SettingsRequestLane, path: string): Promise<TreeSnapshot> {
  const reader = createTreeReader();
  let cursor: Leaf = null;
  do {
    if (!lane.current()) throw new TreeChanged();
    const page = await lane.request(path + '&limit=500' + (cursor ? '&cursor=' + encodeURIComponent(cursor) : ''));
    if (!lane.current()) throw new TreeChanged();
    cursor = reader.append(page);
  } while (cursor);
  return reader.finish();
}

export function branchRequest(tree: TreeSnapshot, index: number) {
  const node = tree.nodes[index];
  if (!node?.navigable || index === tree.active || node.leafID === tree.leafID) return null;
  return { leafID: node.leafID, expectedLeafID: tree.leafID };
}
export type BranchChange = { leafID: Leaf; expectedLeafID: Leaf };

export function restoreRequest(tree: TreeSnapshot | null, original: Leaf | undefined): BranchChange | null {
  if (!tree || original === undefined || original === tree.leafID) return null;
  return { leafID: original, expectedLeafID: tree.leafID };
}

export async function switchTreeBranch(lane: SettingsRequestLane, path: string, change: BranchChange) {
  if (!lane.current()) throw new TreeChanged();
  const ack = object(await lane.request(path, 'POST', change));
  if (!lane.current() || ack.leafID !== change.leafID) throw new TreeChanged();
}
