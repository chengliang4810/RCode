import { expect, it } from 'vitest';
import { editorCopyText, editorText, encodeEditorText } from './desktop-editor-text';

it('preserves the original terminators of edited and unedited lines on save and copy', () => {
  const cases = [
    ['a\r\nb\nc\rd', 'a\nB\nc\nd', 'a\r\nB\nc\rd'],
    ['a\r\nb\nc\rd', 'a\nadded\nb\nc\nd', 'a\r\nadded\r\nb\nc\rd'],
    ['a\r\nb\nc\rd', 'a\nc\nd', 'a\r\nc\rd'],
    ['a\r\nb\nc\rd', 'b\nc\nd', 'b\nc\rd'],
    ['a\r\nb\nc\rd', 'a\nb\nc\nd\n', 'a\r\nb\nc\rd\r'],
    ['a\r\nb\nc\r', 'a\nb\nc', 'a\r\nb\nc'],
    ['a\r\nb\nc\r', '', ''],
    ['a\rb\n', 'a\n\n', 'a\r\r\n'],
    ['a\r\nb\nc\rd\n', 'A\nnew\nb\nc\nD\n', 'A\r\nnew\r\nb\nc\rD\n'],
    ['甲\r\n乙\r\n', '甲\n新\n乙\n', '甲\r\n新\r\n乙\r\n'],
    ['a\rb', 'a\nb\n', 'a\rb\r'],
    ['a\nb', 'a\nb\n', 'a\nb\n'],
    ['', 'x\n', 'x\n'],
  ] as const;
  for (const [source, edited, expected] of cases) {
    expect(encodeEditorText(source, edited)).toBe(expected);
    expect(editorText(expected)).toBe(edited);
    expect(editorCopyText(source, edited, false)).toBe(expected);
    expect(editorCopyText(source, edited, true)).toBe('\ufeff' + expected);
    expect(editorCopyText(source, editorText(source), true)).toBe('\ufeff' + source);
  }
});

it('retains long mixed suffixes and duplicate lines after insertions and deletions', () => {
  const block = '重复\r\n重复\n重复\r'.repeat(20_000);
  const source = block + 'middle\n' + block;
  const edited = editorText(block) + 'edited\n' + editorText(block);
  expect(encodeEditorText(source, edited)).toBe(block + 'edited\n' + block);
  expect(encodeEditorText(source, editorText(block + block))).toBe(block + block);
  const added = 'new\n'.repeat(1000);
  expect(encodeEditorText(source, added + editorText(source))).toBe('new\r\n'.repeat(1000) + source);
});
