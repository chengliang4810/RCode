import { describe, expect, it } from 'vitest';
import { ESLint } from 'eslint';
import { createHash } from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { ruleNames, uiConfig } from '../../scripts/eslint-plugin-gcode/index.mjs';
import { prune, validateBaseline } from '../../scripts/eslint-plugin-gcode/baseline.mjs';
import { lintStaged, stagedPaths } from '../../scripts/eslint-plugin-gcode/staged.mjs';

const cwd = fileURLToPath(new URL('../../', import.meta.url));
function lint(source, { file = 'settings-example.tsx', baseline, inventory, fix = false } = {}) {
  const eslint = new ESLint({ cwd, overrideConfigFile: true, overrideConfig: uiConfig({ baseline, inventory }), fix });
  return eslint.lintText(source, { filePath: 'packages/nsh/' + file }).then(([result]) => result);
}

const examples = {
  'no-foreign-icons': ['import { X } from "lucide-react";', 'import { Icon } from "./Icon";'],
  'no-raw-svg-icons': ['<Button><svg /></Button>', '<View><svg /></View>'],
  'no-text-icons': ['<Button><Text>✕</Text></Button>', '<Text>↑{count}</Text>'],
  'no-hardcoded-colors': ['<Text style={{color: dark ? "#abc" : token("foreground")}} />', '<Text class="text-foreground" />'],
  'no-arbitrary-font-size': ['<Text class="text-[13px]" />', '<Text class="text-sm" />'],
  'require-shared-button': ['<View role="button" onPress={save}/>', '<Button onPress={save}/>'],
  'require-shared-controls': ['<Input />', '<SettingsTextInput />'],
  'require-accessible-label': ['<Button><Icon name="add" /></Button>', '<Button accessibilityLabel={t(key)}><Icon name="add" /></Button>'],
  'require-tooltip': ['<Button accessibilityLabel={t(key)}><Icon /></Button>', '<Button accessibilityLabel={t(key)} tooltip={t(key)}><Icon /></Button>'],
  'no-hardcoded-text': ['<Text>编辑项目</Text>', '<Text>{t(key)}</Text>'],
  'prefer-autosave': ['<SettingsConfirmButton label={t("sidebarFilesTree.menu.save")} />', '<SettingsConfirmButton label={t("common.retry")} />'],
  'save-on-blur': ['<SettingsTextInput onChange={v => { void save(v); }} />', '<SettingsTextInput onChange={setDraft} onBlur={save} />'],
  'no-drag-handle': ['<View testID="row-drag-handle" />', '<View onDragStart={start} />'],
  'no-inline-feedback': ['<If when={justSaved()}><Text>{t(key)}</Text></If>', '<NativeToast message={message()} />'],
  'no-direct-fetch': ['window.fetch(path)', 'runtimeFetch(path)'],
  'no-hardcoded-endpoint': ['runtimeFetch("https://example.invalid")', 'runtimeFetch("/api/settings")'],
  'no-legacy-components': ['import { Button } from "@/components/ui/button"', 'import { Button } from "nsh/base"'],
  'numeric-icon-size': ['<Icon size="16" />', '<Icon size={16} />'],
};

describe('UI Lint', () => {
  it('checks staged content with spaces and Unicode, skipping tests and unrelated files', async () => {
    const file = 'packages/nsh/项目 标签.tsx';
    const read = (cmd, ...args) => {
      if (cmd === 'diff') return [file, 'packages/nsh/hidden.test.tsx', 'packages/nsh/README.md', ''].join('\0');
      expect([cmd, ...args]).toEqual(['show', ':' + file]);
      return '<Text color="#123"/>';
    };
    const eslint = new ESLint({ cwd, overrideConfigFile: true, overrideConfig: uiConfig() });
    const result = await lintStaged(eslint, stagedPaths(read), read);
    expect(result).toHaveLength(1);
    expect(result[0].messages[0].ruleId).toBe('gcode/no-hardcoded-colors');
  });

  it('covers the entire enabled rule set', () => {
    expect(Object.keys(examples).sort()).toEqual([...ruleNames].sort());
  });

  for (const [rule, [bad, good]] of Object.entries(examples)) {
    it(rule, async () => {
      const file = rule === 'require-tooltip' ? 'desktop-example.tsx' : 'settings-example.tsx';
      const failed = await lint(bad, { file });
      expect(failed.messages.map(m => m.ruleId)).toEqual(['gcode/' + rule]);
      expect((await lint(good, { file })).messages).toEqual([]);
    });
  }

  it('fixes only the static numeric size, without guessing the theme or translation', async () => {
    const result = await lint('<Icon size="18" color="#fff"/>', { fix: true });
    expect(result.output).toBe('<Icon size={18} color="#fff"/>');
    expect(result.messages.map(m => m.ruleId)).toEqual(['gcode/no-hardcoded-colors']);
  });

  for (const [name, before, after] of [['LF to CRLF', '\n', '\r\n'], ['CRLF to LF', '\r\n', '\n']]) {
    it('preserves historical occurrences across ' + name + ' but rejects edits and copies', async () => {
      const inventory = {};
      const lines = ['<Text>', '  编辑项目', '</Text>;'];
      const rule = ['gcode/no-hardcoded-text'];
      const original = await lint(lines.join(before), { inventory });
      expect(original.messages.map(m => m.ruleId)).toEqual(rule);
      const source = lines.join(after);
      expect((await lint(source, { baseline: inventory })).messages).toEqual([]);
      for (const changed of [source.replace('编辑项目', '删除项目'), source + source]) {
        expect((await lint(changed, { baseline: inventory })).messages.map(m => m.ruleId)).toEqual(rule);
      }
    });
  }

  it('retains the matching historical key during pruning and never stacks LF and CRLF allowances', async () => {
    const key = 'packages/nsh/settings-example.tsx:no-hardcoded-text';
    const hash = text => createHash('sha256').update('\n' + text).digest('hex').slice(0, 20);
    const lf = '\n  编辑项目\n', crlf = lf.replaceAll('\n', '\r\n');
    const source = '<Text>' + lf + '</Text>;', copy = '<Text>' + crlf + '</Text>;';
    const historical = { [key]: { [hash(crlf)]: 1 } };
    const inventory = {};
    expect((await lint(source, { baseline: historical, inventory })).messages).toEqual([]);
    expect(prune(historical, inventory)).toEqual(historical);
    const both = { [key]: { [hash(lf)]: 1, [hash(crlf)]: 1 } };
    for (const baseline of [historical, both]) {
      const result = await lint(source + copy, { baseline });
      expect(result.messages.map(m => m.ruleId)).toEqual(['gcode/no-hardcoded-text']);
    }
  });

  it('does not let same-count replacements, copies or file moves inherit a historical exception', async () => {
    const inventory = {}, source = '<Text class="text-red-500" />;';
    await lint(source, { inventory });
    expect((await lint('\n' + source, { baseline: inventory })).errorCount).toBe(0);
    expect((await lint(source + source, { baseline: inventory })).errorCount).toBe(1);
    expect((await lint(source.replace('red', 'blue'), { baseline: inventory })).errorCount).toBe(1);
    expect((await lint(source, { file: 'other.tsx', baseline: inventory })).errorCount).toBe(1);
    expect(() => validateBaseline(inventory, {})).toThrow('禁止扩充');
    expect(prune(inventory, {})).toEqual({});
    expect(prune({}, inventory)).toEqual({});
  });

  it('prevents inline bypasses and keeps theme definitions and tests out of business rules', async () => {
    expect((await lint('/* eslint-disable */\n<Text color="red"/>')).errorCount).toBe(1);
    expect((await lint('const palette = {color:"#fff"}', { file: 'desktop-theme.ts' })).errorCount).toBe(0);
    expect((await lint('const theme = {color:"#fff"}', { file: 'other-theme.ts' })).errorCount).toBe(1);
    expect((await lint('<Text color="red"/>', { file: 'demo.test.tsx' })).errorCount).toBe(0);
  });
});
