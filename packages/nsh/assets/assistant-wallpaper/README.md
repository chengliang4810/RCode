# 助手壁纸

`telegram-pattern.svg` 是来自 [Telegram Web K](https://github.com/morethanwords/tweb) 的 `public/assets/img/pattern.svg`，为未经修改、单独授权的壁纸素材，获取日期为 2026-11-11。

上游版权归 Telegram Web K 的贡献者所有。该素材依据上游 GNU GPL v3 许可证分发；详见 `LICENSE`。可编辑的 SVG 即其源文件形式。其中不包含任何 Telegram 应用代码。GCode 的布局与 CSS 是基于 GCode 现有 UI 组件独立实现的。

Web 将该 SVG 用作 CSS mask。NSH 的 `assistants-workspace.tsx` 使用同一原始素材作为带色调的原生 Image，并在相同的 504 × 1036 图块尺寸下使用渐变遮罩；整个原生壁纸采用 6% 不透明度，以便即使各平台的渐变遮罩不同也能保持淡雅。两者都跟随当前主题，且不会修改素材或在运行时拉取它。原生 fixture 使用生产环境的资源暂存路径。
