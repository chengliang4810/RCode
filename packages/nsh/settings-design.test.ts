import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { expect, test } from 'vitest';
import { nativeLayoutDensity } from './native-density';
import { runSettingsEngineFixture } from './tests/settings-engine-fixture-runner.mjs';

test('Settings keeps fixed mobile insets and scales the row minimum only', () => {
  for (const padding of [50, 100, 200]) {
    const { page, group, groupMaterial, row, control, dividerWidth, dividerInset, navigationDividerInset } = nativeLayoutDensity(padding).settings;
    expect(page).toEqual({ paddingHorizontal: 16, paddingTop: 12, paddingBottom: 24, gap: 20 });
    expect(group).toEqual({ gap: 7 });
    expect(groupMaterial).toEqual({ borderRadius: 26, borderWidth: 0.5 });
    expect(dividerWidth).toBe(0.5);
    expect(dividerInset).toBe(16);
    expect(navigationDividerInset).toBe(58);
    expect(row).toMatchObject({ minHeight: 52 * Math.sqrt(padding / 100), paddingHorizontal: 15, paddingVertical: 11 });
    expect(control).toMatchObject({ minHeight: 36, paddingHorizontal: 8, borderRadius: 10 });
  }
});

test('the native Settings fixture lays out at mobile width and adopts only new Off/On values', () => {
  const root = path.dirname(fileURLToPath(import.meta.url));
  const { page, row, control, switchOption } = nativeLayoutDensity(100, 'android').settings;
  const result = runSettingsEngineFixture(root, 'settings-design-fixture.tsx', 'tests/settings-outer-host.js', [
    'await app.setViewport(350, 750);',
    'await app.waitFor("id:fixture-style-toggle-off");',
    'const group = app.layout("id:fixture-style");',
    'const row = app.layout("id:fixture-setting-row");',
    'const off = app.layout("id:fixture-style-toggle-off");',
    'const on = app.layout("id:fixture-style-toggle-on");',
    'expect(group.x).toBe(16);',
    'expect(group.width).toBe(318);',
    'expect(app.layout("id:fixture-actions").y).toBe(12);',
    `expect(group.y).toBe(app.layout("id:fixture-actions").y + app.layout("id:fixture-actions").height + ${Math.round(page.gap)});`,
    'expect(Math.abs(row.x - 16.5) <= 0.5).toBe(true);',
    `expect(Math.abs(row.height - ${control.minHeight + row.paddingVertical * 2})).toBeLessThan(1);`,
    `expect(app.layout("id:fixture-value-row").height).toBe(${Math.round(row.minHeight)});`,
    'expect(app.spanStyle("text:Personalization").lineHeight).toBe(16);',
    'expect(app.spanStyle("text:Preset").fontSize).toBe(13);',
    'expect(app.spanStyle("text:Preset").lineHeight).toBe(22);',
    'const model = app.layout("id:fixture-model");',
    'const emptyFill = app.viewStyle("id:fixture-model").backgroundColor;',
    'expect(!!emptyFill && !emptyFill.endsWith("00")).toBe(true);',
    'expect(model.width).toBe(160);',
    `expect(model.height).toBe(${Math.round(control.minHeight)});`,
    'expect(Math.abs((model.x + model.width) - (group.x + group.width - 15.5)) <= 0.5).toBe(true);',
    `expect(Math.abs(off.width - ${switchOption.minWidth})).toBeLessThan(1);`,
    `expect(Math.abs(on.width - ${switchOption.minWidth})).toBeLessThan(1);`,
    `expect(off.height).toBe(${Math.round(switchOption.minHeight)});`,
    'expect(on.height).toBe(off.height);',
    'expect(off.x + off.width + 2).toBe(on.x);',
    'expect(Math.abs((on.x + on.width + 3) - (group.x + group.width - 15.5)) <= 0.5).toBe(true);',
    'expect(app.accessibility("id:fixture-style-toggle-off").label).toBe("Off");',
    'expect(app.accessibility("id:fixture-style-toggle-off").checked).toBe("true");',
    'expect(app.accessibility("id:fixture-style-toggle-on").label).toBe("On");',
    'expect(app.accessibility("id:fixture-style-toggle-on").checked).toBe("false");',
    'expect(app.enabled("id:fixture-disabled-toggle-off")).toBe(false);',
    'await app.press("id:fixture-style-toggle-off");',
    'expect(app.texts().includes("0")).toBe(true);',
    'await app.press("id:fixture-style-toggle-on");',
    'expect(app.accessibility("id:fixture-style-toggle-on").checked).toBe("true");',
    'expect(app.texts().includes("1")).toBe(true);',
    'await app.press("id:fixture-style-toggle-on");',
    'expect(app.texts().includes("1")).toBe(true);',
    'await app.press("role:button[Enable voice input]");',
    'expect(app.accessibility("id:fixture-style-toggle-off").checked).toBe("true");',
    'expect(app.texts().includes("2")).toBe(true);',
    'await app.type("id:fixture-editor", "A real native draft");',
    'expect(app.value("id:fixture-editor")).toBe("A real native draft");',
    'await app.type("id:fixture-model", "demo/model");',
    'expect(app.value("id:fixture-model")).toBe("demo/model");',
    'await app.press("id:fixture-preset");',
    'await app.waitFor("label:Detailed");',
    'await app.waitUntil(() => app.enabled("label:Detailed"));',
    'await app.press("label:Detailed");',
    'await app.waitFor("label:Detailed", { state: "gone" });',
    'expect(app.texts().includes("Detailed")).toBe(true);',
    'expect(app.viewStyle("id:fixture-style-toggle-off").backgroundColor).toBe("#ffffffff");',
    'await app.type("id:fixture-editor", "Focus moved");',
    'expect(app.viewStyle("id:fixture-model").backgroundColor).toBe(emptyFill);',
    'await app.setColorScheme("dark");',
    'const darkFill = app.viewStyle("id:fixture-model").backgroundColor;',
    'expect(!!darkFill && !darkFill.endsWith("00") && darkFill !== emptyFill).toBe(true);',
    'expect(app.viewStyle("id:fixture-style-toggle-off").backgroundColor).toBe("#ffffff2e");',
    'expect(app.layout("id:fixture-style-toggle-off").width).toBe(off.width);',
    'await app.setViewport(320, 950);',
    'const header = app.layout("id:fixture-long-actions");',
    'const action = app.layout("id:fixture-long-action");',
    'expect(action.width <= header.width * 0.7 + 1).toBe(true);',
    'expect(action.x + action.width <= header.x + header.width + 1).toBe(true);',
    'expect(app.accessibility("id:fixture-long-action").label).toBe("Preview configuration · no credentials");',
    'await app.press("id:fixture-long-action");',
    'const loading = app.layout("id:fixture-long-action");',
    'expect(loading.width).toBe(action.width);',
    'expect(loading.height).toBe(action.height);',
    'expect(loading.x).toBe(action.x);',
  ], 40_000, [], 'android');
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
}, 50_000);

test('iOS Off and On have separate, nonoverlapping press and accessibility targets', () => {
  const root = path.dirname(fileURLToPath(import.meta.url));
  const result = runSettingsEngineFixture(root, 'settings-design-fixture.tsx', 'tests/settings-outer-host.js', [
    'await app.setViewport(402, 874);',
    'const track = "id:fixture-style-toggle", off = track + "-off", on = track + "-on";',
    'await app.waitFor(on);',
    'const group = app.accessibility(track);',
    'expect(group.role).toBe("group");',
    'expect(group.label).toBe("Enable voice input");',
    'expect(group.children.map(node => [node.role, node.label, node.checked, node.selected])).toEqual([["radio", "Off", "true", true], ["radio", "On", "false", false]]);',
    'const left = app.layout(off), right = app.layout(on);',
    'expect(Math.abs(left.width - right.width) <= 1).toBe(true);',
    'expect(left.height).toBe(38);',
    'expect(left.x + left.width + 2).toBe(right.x);',
    'expect(right.clipped).toBe(false);',
    'await app.press(on, { position: { x: right.width - 4, y: 18 } });',
    'expect(app.accessibility(on).checked).toBe("true");',
    'expect(app.texts()).toContain("1");',
    'await app.press(on);',
    'expect(app.texts()).toContain("1");',
    'await app.press(off, { position: { x: 4, y: 18 } });',
    'expect(app.accessibility(off).checked).toBe("true");',
    'expect(app.texts()).toContain("2");',
    'await app.press("role:button[Enable voice input]");',
    'expect(app.accessibility(on).checked).toBe("true");',
    'expect(app.texts()).toContain("3");',
    'await app.press(off);',
    'await app.press(on);',
    'expect(app.texts()).toContain("5");',
    'expect(app.accessibility("id:fixture-disabled-toggle-off").disabled).toBe(true);',
    'expect(app.accessibility("id:fixture-disabled-toggle-on").disabled).toBe(true);',
    'await app.press("id:fixture-preset");',
    'await app.waitFor("label:Detailed");',
    'expect(app.shows("label:Close")).toBe(false);',
    'await app.keyboard.press("Escape");',
    'await app.waitFor("label:Detailed", { state: "gone" });',
    'await app.press("id:fixture-preset");',
    'await app.press("label:Detailed");',
    'await app.waitFor("label:Detailed", { state: "gone" });',
    'expect(app.texts()).toContain("Detailed");',
  ], 40_000, [], 'ios');
  expect(result.error, result.stdout + result.stderr).toBeUndefined();
  expect(result.status, result.stdout + result.stderr).toBe(0);
}, 50_000);
