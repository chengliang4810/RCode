import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import ts from 'typescript';
import { spawnSync } from 'node:child_process';
import { describe, expect, it } from 'vitest';
import * as helpers from './chat-models-helpers';
import * as model from './model';
import { getProviderModelDisplayName } from './shared/lib/modelDisplay';

const directory = path.dirname(fileURLToPath(import.meta.url));
function resolveDisplayNameFn() {
  const source = ts.createSourceFile('model-picker.tsx', readFileSync(path.join(directory, 'model-picker.tsx'), 'utf8'), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
  const declaration = source.statements.find((node): node is ts.FunctionDeclaration => ts.isFunctionDeclaration(node) && node.name?.text === 'resolveModelPickerDisplayName')!;
  const code = ts.transpileModule(declaration.getText(source).replace('export function', 'function'), { compilerOptions: { target: ts.ScriptTarget.ES2023 } }).outputText;
  return new Function('getProviderModelDisplayName', `${code}; return resolveModelPickerDisplayName;`)(getProviderModelDisplayName) as (
    selected: helpers.ModelRef,
    providers: readonly model.Row[],
    emptyLabel: string,
  ) => string;
}

describe('shared ModelPicker & ChatModels controlled mode', () => {
  it('resolves human-readable display names from provider catalog with clean fallbacks', () => {
    const resolve = resolveDisplayNameFn();
    const providers: model.Row[] = [
      { id: 'example', name: 'Example Group', models: { 'deepseek-flash': { id: 'deepseek-flash', name: 'Auto Deepseek Flash' } } },
    ];
    expect(resolve({ providerID: '', modelID: '' }, providers, 'Not selected')).toBe('Not selected');
    expect(resolve({ providerID: 'example', modelID: 'deepseek-flash' }, providers, 'Not selected')).toBe('Auto Deepseek Flash');
    expect(resolve({ providerID: 'custom', modelID: 'my-model' }, providers, 'Not selected')).toBe('custom/my-model');
  });


  function run(steps: string[]) {
    const result = spawnSync(process.env.NSH_BIN || 'nsh', ['test', 'controlled-model-picker-fixture.tsx'], {
      cwd: directory, input: steps.join('\n'), encoding: 'utf8', timeout: 60_000,
    });
    expect(result.status, result.stdout + result.stderr).toBe(0);
  }

  it('shares a single row between the model and a long custom effort in a narrow picker', () => {
    run([
      'await app.setViewport(320, 720);',
      'await app.waitFor("id:narrow >> text:Second");',
      'const row = app.layout("id:narrow");',
      'const model = app.layout("id:narrow >> text:Second");',
      'const effort = app.layout("id:narrow >> text:Extended-reasoning-high-for-long-running-work");',
      'expect(row.height).toBe(app.layout("id:regular").height);',
      'expect(model.width).toBeGreaterThan(0);',
      'expect(effort.width).toBeGreaterThan(0);',
      'expect(effort.y).toBe(model.y);',
      'expect(effort.x).toBeGreaterThan(model.x + model.width);',
      'expect(effort.x + effort.width).toBeLessThan(row.x + row.width);',
    ]);
  }, 75_000);

  it('controlled mode loads only preferences, hides variants, clears selection and skips Tab agent cycling', () => {
    run([
      'await app.press("id:summary");',
      'await app.waitFor("id:model-local-second");',
      'await app.keyboard.press("Tab");',
      'expect(app.shows("id:model-local-second")).toBe(true);',
      'expect(app.shows("id:model-variant-local-second")).toBe(false);',
      'await app.press("id:model-local-second");',
      'await app.waitFor("text:Preferences loaded");',
      'await app.waitFor("text:Selection second/none");',
      'await app.waitFor("text:Recent second/none");',
      'await app.press("id:summary");',
      'await app.waitFor("id:model-picker-clear");',
      'await app.press("id:model-picker-clear");',
      'await app.waitFor("text:Selection /none");',
      'expect(app.shows("id:model-picker-clear")).toBe(false);',
      'expect(app.shows("text:Unexpected request")).toBe(false);',
    ]);
  }, 75_000);

  it('controlled mode preserves thinking variant selection by default', () => {
    run([
      'await app.press("id:regular");',
      'await app.waitFor("id:model-variant-local-second");',
      'await app.press("id:model-variant-local-second");',
      'await app.waitFor("id:model-effort-local-second-high");',
      'await app.press("id:model-effort-local-second-high");',
      'await app.waitFor("text:Selection second/high");',
      'await app.waitFor("text:Recent second/high");',
      'expect(app.shows("id:model-variant-local-second")).toBe(false);',
      'expect(app.shows("text:Unexpected request")).toBe(false);',
    ]);
  }, 75_000);

  it('all settings and editor model selectors delegate to the shared ModelPicker and keep thinking variants enabled except Summary AI', () => {
    for (const file of ['settings-basics.tsx', 'features-model-picker.tsx']) {
      const content = readFileSync(path.join(directory, file), 'utf8');
      expect(content, file).toContain("from './model-picker'");
      expect(content, file).toContain('<ModelPicker');
      expect(content, `${file} must not disable showVariants globally`).not.toContain('showVariants={false}');
    }
    expect(readFileSync(path.join(directory, 'settings-projects.tsx'), 'utf8')).not.toContain('<ModelPicker');
    const pickerSource = readFileSync(path.join(directory, 'model-picker.tsx'), 'utf8');
    expect(pickerSource).toContain("from './chat-models'");
    expect(pickerSource).toContain('<ChatModels');
    expect(pickerSource).toContain('<Popover');
    expect(pickerSource).toContain('<NativeSheet');
    // Session and new-session composers render thinking intensity beside the model name aligned with Electron
    const desktopChatSource = readFileSync(path.join(directory, 'desktop-chat.tsx'), 'utf8');
    const desktopNewSessionSource = readFileSync(path.join(directory, 'desktop-new-session.tsx'), 'utf8');
    expect(desktopChatSource).toContain('testID="desktop-composer-model-variant"');
    expect(desktopChatSource).toContain("fontSize: 14, fontWeight: '400'");
    expect(desktopNewSessionSource).toContain('testID="desktop-new-session-model-variant"');
    expect(desktopNewSessionSource).toContain("fontSize: 14, fontWeight: '400'");
    // Desktop model picker renders floating model detail overlay and side thinking submenu (no secondary page on desktop)
    const chatModelsSource = readFileSync(path.join(directory, 'chat-models.tsx'), 'utf8');
    expect(chatModelsSource).toContain('testID="model-detail-tooltip"');
    expect(chatModelsSource).toContain('testID="model-detail-card"');
    expect(chatModelsSource).toContain('testID="model-detail-copy-id"');
    expect(chatModelsSource).toContain('testID="model-variant-submenu"');
    expect(chatModelsSource).toContain('testID="model-variant-submenu-card"');
    expect(chatModelsSource).toContain('desktopVariantMenu.set(');
  });
});
