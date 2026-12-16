import { describe, expect, it } from 'vitest';
import type { TextViewInline } from 'nsh/base';
import { decorateFileLinks, fileLinkNode, transcriptFileCandidates } from './transcript-file-links';

const text = (value: string): TextViewInline => ({ type: 'text', text: value });
function links(...content: TextViewInline[]) {
  const block = decorateFileLinks({ blocks: [{ type: 'paragraph', content }] }).blocks[0]!;
  if (block.type !== 'paragraph') throw new Error('expected paragraph');
  return block.content.flatMap(node => node.type === 'custom' && node.name === fileLinkNode ? [node.data] : []);
}

describe('desktop transcript link detection', () => {
  it('preserves drive letters, CJK paths, line and column references and punctuation', () => {
    expect(links(text('查看：D:\\项目\\src\\main.ts:12:3，参考 ./src/app.rs#L8-L10。'))).toEqual([
      { path: 'D:\\项目\\src\\main.ts', line: 12, column: 3 }, { path: './src/app.rs', line: 8 },
    ]);
  });
  it('abbreviates code paths without losing copy text, destinations or distinguishing folders', () => {
    const files = ['a/src/main.ts:12', 'b/src/main.ts', 'src/unique.rs', 'src/unique.rs'];
    const block = decorateFileLinks({ blocks: [{ type: 'paragraph', content: files.map(code => ({ type: 'code' as const, code })) }] }, true).blocks[0];
    if (block.type !== 'paragraph') throw new Error('expected paragraph');
    const nodes = block.content.filter(node => node.type === 'custom');
    expect(nodes.map(node => node.attributes?.label)).toEqual(['a/src/main.ts', 'b/src/main.ts', 'unique.rs', 'unique.rs']);
    expect(nodes.map(node => node.text)).toEqual(files);
    expect(nodes[0].data).toEqual({ path: 'a/src/main.ts', line: 12 });
  });
  it('accepts inline code paths with spaces and explicit file URLs', () => {
    expect(links({ type: 'code', code: 'D:/My Project/hello.go:19' },
      { type: 'link', url: 'file:///D:/My%20Project/hello.go#L2C3', content: [text('source')] })).toEqual([
      { path: 'D:/My Project/hello.go', line: 19 }, { path: 'D:/My Project/hello.go', line: 2, column: 3 },
    ]);
  });
  it('routes website and loopback paths without matching nested filenames', () => {
    expect(links(text('https://example.org/test.ts?q=1#L3，http://localhost:8000/guide.'))).toEqual([
      { url: 'https://example.org/test.ts?q=1#L3' }, { url: 'http://localhost:8000/guide' },
    ]);
  });
  it('leaves prose, email, versions, code commands, anchors and code blocks alone', () => {
    expect(links(text('1.23 0.4.1 example.com hello@example.com'), { type: 'code', code: 'cat src/file.ts' },
      { type: 'link', url: '#readme', content: [text('README.md')] })).toEqual([]);
    const block = { type: 'codeBlock' as const, code: 'cat src/file.ts' };
    expect(decorateFileLinks({ blocks: [block] }).blocks[0]).toBe(block);
  });
});


describe('transcript filename resolution', () => {
  const dir = 'D:/work/project';
  const name = 'desktop-sidebar.test.ts';
  it('resolves only exact filenames and keeps every candidate when ambiguous', async () => {
    const request = async (url: string) => url.startsWith('/api/fs/stat?') ? { exists: false } : {
      files: ['packages/nsh/' + name, 'old-' + name, '../' + name, 'test/' + name].map(relativePath => ({ relativePath, type: 'file' }))
    };
    expect(await transcriptFileCandidates(request, dir, name)).toEqual([dir + '/packages/nsh/' + name, dir + '/test/' + name]);
  });
  it('preserves an exact root file, absolute path or explicit relative path', async () => {
    const request = async (url: string) => {
      expect(url).toContain('/api/fs/stat?');
      return { isFile: true };
    };
    expect(await transcriptFileCandidates(request, dir, name)).toEqual([dir + '/' + name]);
    const unexpected = async () => { throw new Error('unexpected request'); };
    for (const path of ['packages/nsh/' + name, dir + '/packages/nsh/' + name]) {
      expect(await transcriptFileCandidates(unexpected, dir, path)).toEqual([dir + '/packages/nsh/' + name]);
    }
  });
  it('does not infer a unique target from an incomplete search', async () => {
    await expect(transcriptFileCandidates(async () => ({ exists: false, files: [], truncated: true }), dir, name)).rejects.toThrow();
  });
});
