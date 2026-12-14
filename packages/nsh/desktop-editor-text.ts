export function editorText(content: string): string {
  return content.includes('\r') ? content.replace(/\r\n?/g, '\n') : content;
}

function rawOffset(source: string, normalized: number, start = 0): number {
  let end = start + normalized;
  let cursor = start;
  while (cursor < end) {
    const crlf = source.indexOf('\r\n', cursor);
    if (crlf < 0 || crlf >= end) break;
    end++;
    cursor = crlf + 2;
  }
  return end;
}

function nearbyLine(text: string, start: number, limit: number, wanted: string): number {
  for (let distance = 1; distance <= 16 && start < limit; distance++) {
    const end = text.indexOf('\n', start);
    if (end < 0 || end >= limit) break;
    if (end - start === wanted.length && text.startsWith(wanted, start)) return distance;
    start = end + 1;
  }
  return 0;
}

function mixedText(source: string, text: string, first: string): string {
  const before = editorText(source);
  if (before === text) return source;
  let common = 0;
  let head = 0;
  while (common < before.length && before[common] === text[common]) {
    if (text[common] === '\n') head = common + 1;
    common++;
  }
  let oldEnd = before.length;
  let newEnd = text.length;
  let left = oldEnd;
  let right = newEnd;
  while (left > head && right > head && before[left - 1] === text[right - 1]) {
    left--;
    right--;
    if ((left === head || before[left - 1] === '\n') && (right === head || text[right - 1] === '\n')) {
      oldEnd = left;
      newEnd = right;
    }
  }

  const rawHead = rawOffset(source, head);
  const rawEnd = rawOffset(source, oldEnd - head, rawHead);
  const chunks = [source.slice(0, rawHead)];
  const endings = /\r\n?|\n/g;
  endings.lastIndex = rawHead;
  let previous = rawHead ? (source.slice(rawHead - 2, rawHead) === '\r\n' ? '\r\n' : source[rawHead - 1]!) : first;
  let afterCr = rawHead > 0 && previous === '\r';
  let oldAt = head;
  let newAt = head;
  let chunk = '';
  while (newAt < newEnd) {
    const end = text.indexOf('\n', newAt);
    if (end < 0 || end >= newEnd) {
      chunk += text.slice(newAt, newEnd);
      break;
    }
    const line = text.slice(newAt, end);
    const oldBreak = oldAt < oldEnd ? before.indexOf('\n', oldAt) : -1;
    if (oldBreak >= 0 && oldBreak < oldEnd) {
      const oldLine = before.slice(oldAt, oldBreak);
      const changed = oldLine !== line;
      const deleted = changed ? nearbyLine(before, oldBreak + 1, oldEnd, line) : 0;
      const inserted = changed ? nearbyLine(text, end + 1, newEnd, oldLine) : 0;
      if (deleted && (!inserted || deleted < inserted)) {
        oldAt = oldBreak + 1;
        endings.exec(source);
        continue;
      }
      if (!inserted || deleted === inserted) {
        oldAt = oldBreak + 1;
        previous = endings.exec(source)?.[0] ?? previous;
      }
    }
    // A bare CR followed by an empty LF line would collapse into one CRLF.
    if (afterCr && !line && previous === '\n') previous = '\r\n';
    chunk += line + previous;
    afterCr = previous === '\r';
    if (chunk.length >= 16384) {
      chunks.push(chunk);
      chunk = '';
    }
    newAt = end + 1;
  }
  if (afterCr && !chunk.endsWith('\n') && source[rawEnd] === '\n') chunks.push(chunk, '\r');
  else chunks.push(chunk);
  chunks.push(source.slice(rawEnd));
  return chunks.join('');
}

export function encodeEditorText(source: string, content: string): string {
  const text = editorText(content);
  if (!source.includes('\r')) return text;
  if (!source.includes('\n')) return text.replace(/\n/g, '\r');
  if (!/\r(?!\n)|(?:^|[^\r])\n/.test(source)) return text.replace(/\n/g, '\r\n');
  return mixedText(source, text, source.match(/\r\n?|\n/)![0]);
}

export function editorCopyText(source: string, content: string, bom: boolean): string {
  return (bom ? '\ufeff' : '') + encodeEditorText(source, content);
}
