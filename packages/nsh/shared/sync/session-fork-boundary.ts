type Row = { id: string; type: string; finish?: string; status?: string }
const input = (row: Row) => row.type === 'user' || row.type === 'shell'

/** Native projection order is seq order. IDs are only lookup keys. */
export function resolveNativeForkBoundary(rows: readonly Row[], selected: string | undefined, live: boolean): string | undefined {
  if (!selected && !live) return undefined
  let index = selected ? rows.findIndex((row) => row.id === selected) : -1
  if (!selected) {
    let start = 0
    for (let i = rows.length - 1; i >= 0; i -= 1) {
      const candidate = rows[i]!
      if (candidate.type === 'idle') { start = i + 1; break }
      if (input(candidate)) { index = i; start = i + 1; break }
    }
    const row = rows[index]
    if (row?.type === 'shell' && row.status === 'running') return row.id
    // Context carriers attached to the prompt (skill/system/synthetic/selection)
    // must survive; the first executing step/checkpoint is the exclusive bound.
    const boundary = rows.slice(start).find((item) => item.type === 'assistant' || item.type === 'compaction' || item.type === 'idle' || input(item))?.id
    if (!boundary) throw new Error('Fork live boundary is not yet available')
    return boundary
  }
  if (index < 0) throw new Error('Fork boundary is not available in authoritative history')
  const row = rows[index]!
  if (row.type === 'user') return row.id
  if (row.type === 'shell') return rows[index + 1]?.id
  for (let next = index + 1; next < rows.length; next += 1) {
    const item = rows[next]!
    if (input(item)) return item.id
    // Native idle is the authoritative execution/turn separator. Include it,
    // but never include later maintenance/compaction from another execution.
    if (item.type === 'idle') return rows[next + 1]?.id
    if (item.type === 'compaction' && rows[next - 1]?.finish === 'stop') return item.id
  }
  if (live) throw new Error('Fork selected turn is still running')
  return undefined
}
