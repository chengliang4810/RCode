import { describe, expect, it } from 'vitest';
import { resolveTypography } from './desktop-typography';

describe('desktop typography', () => {
  it('follows fonts but isolates sizes and line spacing', () => {
    const faces = resolveTypography({
      uiFont: 'local:Inter', uiFontCjk: 'local:楷体', fontSize: 120,
      chatFontLine: 2, composerFontSize: 90, monoFont: 'local:JetBrains Mono', terminalFontSize: 16,
    });
    expect(faces.chat).toEqual({ fontFamily: 'Inter, 楷体', size: 100, line: 2 });
    expect(faces.composer).toEqual({ fontFamily: 'Inter, 楷体', size: 90, line: 0 });
    expect(faces.editor.fontFamily).toBe('JetBrains Mono');
    expect(faces.terminal).toEqual({ fontFamily: 'JetBrains Mono', size: 16, line: 1.55 });
  });
  it('supports replacing a secondary face and detaching from the parent', () => {
    const faces = resolveTypography({
      uiFont: 'local:Inter', uiFontCjk: 'local:楷体', chatFontCjk: 'local:宋体',
      composerFont: 'system', monoFont: 'local:JetBrains Mono', terminalFont: 'local:Cascadia Mono',
    });
    expect(faces.chat.fontFamily).toBe('Inter, 宋体');
    expect(faces.composer.fontFamily).toBe('system-ui');
    expect(faces.terminal.fontFamily).toBe('Cascadia Mono');
  });
  it('uses system defaults when a family is missing and rejects invalid scales', () => {
    const faces = resolveTypography({
      uiFont: 'local:Removed', editorFont: 'local:Missing', chatFontLine: 4, terminalFontSize: 0,
      composerFontSize: Infinity, uiFontCjk: 'local:Missing',
    }, new Set(['Inter']));
    expect(faces.chat).toEqual({ fontFamily: 'system-ui', size: 100, line: 1.625 });
    expect(faces.composer.size).toBe(100);
    expect(faces.editor.fontFamily).toBe('monospace');
    expect(faces.terminal.size).toBe(13);
  });
});
