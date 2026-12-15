---
name: settings-ui-patterns
description: Use when creating or modifying GCode Settings pages, dialogs, controls, configuration surfaces, responsive Settings layouts, or Settings search behavior.
---

# Settings UI Patterns

## 自动保存（Autosave）

- 遵循根目录 AGENTS.md 的自动保存规则。按字段判断能否独立生效，避免因同页存在需要确认的操作而让整页手动保存。
- 选择类控件在确认变更后提交。输入类控件失焦时比较当前值和已确认值，校验通过再提交。不要逐键保存或通过停顿计时替代失焦。搜索、筛选等临时输入不写入配置。
- 保存成功后留在当前编辑位置。区分写入失败与写入已确认但回读失败，后者只重试读取。切换记录时将未完成的写入绑定到原记录。
- 验收时检查初始加载与未修改失焦零写入、一次选择只写一次、输入期间零写入、失焦后重新打开值一致，以及失败重试、快速切换和连续修改不丢数据。

## 临时提示与布局稳定性

- 问号、字段解释和补充信息不占用表单布局空间。悬停使用 Tooltip，点击或触屏使用锚定 Popover。弹层随视口限宽、换行，支持点外部或 Escape 关闭，提供无障碍名称和说明。
- 复制、保存等即时反馈使用已有 Toast 或等尺寸图标。不得临时插入行、增加表单间距、改变操作按钮宽度或移动滚动锚点。需要修复的持久错误和用户主动展开的编辑区保留独立入口。
- 在常规和窄窗口下记录触发前、显示时、关闭后相邻字段的 x、y、宽和高，断言一致。参考 `settings-provider-removal-ui.test.ts` 与 `settings-outer.test.ts`。

## Required Companion Skills

- Load `theme-system` for colors, buttons, icons, and visual states.
- Load `locale-ui-patterns` for every visible string, tooltip, placeholder, and accessible label.
- Load `ui-api-decoupling` when a setting reads/writes runtime data or adds a capability.

When examples conflict, shared component/theme and localization contracts win. Stop on unresolved material conflicts.

## Canonical Direction

- Build ordinary configuration surfaces from shared `SettingsGroup`,
  `SettingsField`, and `SettingsRow` primitives.
- Use one section label outside one grouped material card. Do not recreate the
  contract with local headings, margins, padding, borders, or shadows.
- Keep controls compact and align stable values in the shared right column.
- Put Boolean switches in the right value column; radio state precedes labels.
- Use subtle, stable selected-state styling without layout shifts.
- Preserve responsive wrapping/stacking and long-text behavior.
- Treat
  `packages/ui/src/components/sections/shared/SETTINGS_DESIGN_SPEC.md` as the
  normative implementation specification.

## Load References By Task

| Task | Required reference |
|---|---|
| Page hierarchy, typography, spacing, columns, responsive grids | `references/layout.md` |
| Chips, radios, checkboxes, numeric overrides, inputs, icon actions, pickers | `references/controls.md` |
| Adding/moving controls, pages, availability, anchors, or search entries | `references/search.md` |

Load every matching reference before editing.

## Quick Control Selection

| Need | Shared pattern |
|---|---|
| Short selectable options | `Button variant="chip" size="xs"` + `aria-pressed` |
| Mutually exclusive mode list | `Radio` rows |
| Boolean | `SettingsToggleRow` / `SettingsSwitch` |
| Numeric value/override | `NumberInput` |
| Text/path | `Input` with shared adjacent actions |
| Icon-only action | `Button size="icon"` + sprite `Icon` + localized `aria-label` |

Do not introduce `ButtonSmall`, direct Remixicon components, hardcoded user-facing strings, or one-off color/button systems.

## Settings Search Contract

Every stable Settings control addition or move must consider search in the same change:

- explicit registry item in `packages/ui/src/lib/settings/search.ts` when searchable;
- matching `data-settings-item` anchor;
- localized title/description keys;
- availability matching actual render conditions;
- state preparation before highlighting conditional targets.

Dynamic entity rows normally are not indexed. Load `references/search.md` for exact rules.

## Review Checklist

- Ordinary settings use shared group/field/row primitives and tokenized cards.
- Shared controls are used with localized visible/accessibility text.
- Desktop alignment degrades cleanly on narrow/mobile layouts.
- Disabled state affects the control, not unrelated labels, unless intentional.
- Long labels and adjacent actions do not overflow.
- Search registry, anchor, localization, and availability agree.
- Nearby Settings precedent and relevant tests remain consistent.

Run `bash scripts/audit-settings-ui.sh <changed-page.tsx> [...]` on revised
Settings pages. Treat each hit as a required migration unless it is an
intentional page title or runtime/entity surface allowed by the design
specification.
