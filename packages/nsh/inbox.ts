import { inlineDataURI } from './attachments';
import { list, record, text, type Attachment, type Row } from './model';
import { restoreNativeComposer, type ComposerRestorationSource, type RestoredComposer } from './composer-restoration';

export type InboxReorderPlan = {
  expectedIDs: string[];
  targetQueue: Row[];
  reorderedAll: Row[];
};

export function planInboxReorder(items: readonly Row[], activeID: string, overID: string): InboxReorderPlan | null {
  if (!activeID || !overID || activeID === overID) return null;
  const queueRows = items.filter(i => !i.suspended && i.delivery === 'queue' && text(i.id));
  if (queueRows.length < 2) return null;
  const from = queueRows.findIndex(i => text(i.id) === activeID);
  const to = queueRows.findIndex(i => text(i.id) === overID);
  if (from < 0 || to < 0 || from === to) return null;

  const targetQueue = [...queueRows];
  const [moved] = targetQueue.splice(from, 1);
  targetQueue.splice(to, 0, moved!);

  let cursor = 0;
  const reorderedAll = items.map(item => (!item.suspended && item.delivery === 'queue' && text(item.id) ? targetQueue[cursor++]! : item));
  return { targetQueue, reorderedAll, expectedIDs: queueRows.map(item => text(item.id)) };
}

/** Editing is a durable draft transfer + DELETE, never a fictional PATCH text. */
export function inboxDraft(item: Row, context: Pick<ComposerRestorationSource, 'directory' | 'sessions'>): RestoredComposer {
  const payload = record(item.payload);
  if (typeof payload.text !== 'string') throw new Error('Invalid queued input');
  const draftText = typeof payload.draftText === 'string' ? payload.draftText : payload.text;
  if (Object.keys(record(payload.metadata)).some(key => !['variant', 'model'].includes(key))
    || list(payload.skills).some(skill => !draftText.includes(`[skill:${text(skill.id)}]`))) throw new Error('此队列包含尚不支持编辑的结构化附件；可取消或立即发送');
  if (payload.files !== undefined && !Array.isArray(payload.files)) throw new Error('Invalid queued attachment list');
  const files = list(payload.files).map(file => {
    const src = record(file.source), uri = text(file.uri) || (src.type === 'uri' ? text(src.uri) : '');
    if (!uri || (/^data:/i.test(uri) && !(item.suspended && inlineDataURI(uri)))) throw new Error('此附件缺少可恢复的文件引用，不能安全编辑队列');
    return { uri, name: text(file.name), mime: text(file.mime) || /^data:([^;]+)/i.exec(uri)?.[1] || 'application/octet-stream' };
  });
  return restoreNativeComposer({ ...context, text: draftText, files, agents: list(payload.agents) });
}

export function stoppedInboxDraft(items: Row[], current: RestoredComposer, context: Pick<ComposerRestorationSource, 'directory' | 'sessions'>): RestoredComposer {
  const result: RestoredComposer = { text: '', files: [], references: [] };
  const append = (part: RestoredComposer) => {
    if (result.text && part.text) result.text += '\n\n';
    const offset = result.text.length;
    result.text += part.text;
    result.files.push(...part.files);
    for (const ref of part.references) result.references.push({ ...ref, start: ref.start + offset, end: ref.end + offset });
  };
  for (const delivery of ['steer', 'queue']) {
    for (const item of items) if (item.delivery === delivery) append(inboxDraft(item, context));
  }
  append(current);
  return result;
}
