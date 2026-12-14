# 品牌图标清单（已补齐）

沿用 V1 的 GC 矢量标记。更换标记时同步更新 NSH 内嵌副本和 `packages/nsh/desktop-tour-stage.tsx` 中的引导动画轮廓。

## 1. 图形标记（Mark）

| 文件 | 规格 | 位置 |
|---|---|---|
| `gcode-b-mark-black.svg` | SVG，透明底，viewBox `0 0 100 100`，单色黑 `#000000` | `assets/brand/gcode/` |
| `gcode-b-mark-white.svg` | 同上，单色白 `#FFFFFF` | `assets/brand/gcode/` |
| `gcode-b-mark-black-1024.png` | 1024×1024，透明底，黑色图形 | `assets/brand/gcode/` |
| `gcode-b-mark-white-1024.png` | 1024×1024，透明底，白色图形 | `assets/brand/gcode/` |
| `gcode-b-mark-black.svg` / `gcode-b-mark-white.svg` | 与上面同名同规格（NSH 打包内嵌副本） | `packages/nsh/assets/brand/` |

## 2. 应用图标（App Icon）

| 文件 | 规格 | 位置 |
|---|---|---|
| `gcode-b-icon-light-1024.png` | 1024×1024 PNG，浅色模式（浅底深图形），**方形无圆角**（系统裁圆角） | `assets/brand/gcode/` |
| `gcode-b-icon-dark-1024.png` | 1024×1024 PNG，深色模式（深底浅图形） | `assets/brand/gcode/` |
| `gcode-b-icon-light-16.png` / `-32.png` | 16×16、32×32，由 1024 等比缩放导出 | `assets/brand/gcode/` |
| `gcode-b-icon-dark-16.png` / `-32.png` | 同上 | `assets/brand/gcode/` |
| `gcode-b-icon-light.svg` / `gcode-b-icon-dark.svg` | SVG 矢量版（iOS 构建必需，viewBox `0 0 100 100`） | `assets/brand/gcode/` |

iOS 通过 `generate-branding.swift` 读取 SVG 的两个渐变色和路径填色，使用黑色标记 PNG 作为蒙版。桌面构建直接使用 `packages/nsh/scripts/macos-app.icns` 和 `packages/nsh/scripts/windows-installer.ico`，需单独更新。

## 3. 站点 / 移动端杂项

| 文件 | 规格 | 位置 |
|---|---|---|
| `favicon.png` | 256×256 PNG，透明底 | 仓库根目录 |
| `ic_launcher.png` | 1024×1024 PNG（Android 传统图标位图） | `packages/nsh/android/res/mipmap-xxxhdpi/` |
| `launch_mark.png` | 1024×1024 PNG，浅色启动图标记 | `packages/nsh/android/res/drawable-nodpi/` |
| `launch_mark_dark.png` | 1024×1024 PNG，深色启动图标记 | `packages/nsh/android/res/drawable-nodpi/` |
| `gcode-logo-dark.png` / `.svg`、`gcode-logo-light.svg` | 徽标用 Logo（可选） | `docs/references/badges/` |

## 4. 字标（Wordmark，已有可用版本）

当前为 Segoe UI 粗体 "GCode"（由 `assets/brand/gcode/build_wordmark.py` 生成）。如需更换设计：

- 直接覆盖 `assets/brand/gcode/gcode-wordmark-{black,white,current}.svg` 及 `gcode-wordmark-{black,white}.png`（≥1600px 宽，透明底）
- 同步覆盖 `gcode-lockup-{black,white,current}.svg` 与 `gcode-lockup-{black,white}.png`（GC 标记与 GCode 字标横向组合）
- 同步 `packages/nsh/assets/brand/gcode-wordmark-{black,white}.svg`
- 或修改 `build_wordmark.py` 中的 `FONT_CANDIDATES` 换字体后重新运行

## 约束

- 所有 PNG 透明底（除应用图标需自带底色/渐变外）
- 黑白两版成对提供；SVG 使用 `fill` 继承色（`currentColor` 版本用于跟随主题）
- 文件名必须与上表完全一致
