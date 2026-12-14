# Native Wafer 素材

`wafer.ai.png` 完全由 `packages/ui/src/assets/provider-logos/wafer.ai.svg` 中内嵌的 `data:image/png;base64` 载荷生成。它保留原始 PNG 的每一个字节（93×92 像素）；它不是栅格化结果、替代品、下载所得或新 logo。共享的 Web SVG 与 provider/model 匹配逻辑保持不变。

NSH 0.4 不会渲染该 SVG 的 `<image>` 元素。原生 provider 适配器将这张单一 PNG 静态导入为 `Image`，沿用现有的 16×16 contain 布局且不做 template tint。其他 provider 资产保持当前行为。生成器只接受现有的全视口 24×24 wrapper，遇到额外的 SVG 内容或 transform 会直接拒绝，而不是静默丢弃。

从仓库根目录离线重新生成：

```sh
node packages/nsh/scripts/generate-provider-raster.mjs
node packages/nsh/scripts/generate-provider-raster.mjs --check
```

`wafer.ai.generated.json` 声明源文件与输出的 SHA-256、字节长度、尺寸及生成器。`--check` 不会写文件，也不会访问网络。针对性回归检查会验证生产适配器的 Bun 资源图、原始字节一致性及可重新生成性。它不运行 NSH 引擎或 UIKit。

## UIKit 验收边界

在已有会话中，若 Host 配额响应包含 `wafer.ai`、`wafer-ai` 或 `wafer` provider 分组，请打开 `chat-header-metadata`（AX 标签来自 `mobile.header.openMetadataAria`）。在 `chat-metadata-panel` → `chat-quota-panel` 中，分别在浅色和深色模式下目视检查该 provider 名称旁的 16×16 素材。该图片被刻意设为 `accessible={false}`，因此不是独立的 AX 节点；请借助 provider 名称和面板 ID 定位其 frame。确认显示的是原始多色 PNG，而不是空白方块、带色调的剪影或 `stack` 回退。若 Wafer 配额分组不存在，则无法验证此修复；composer 的模型选择器使用另一套 model-brand 解析器，并不是这个生产入口。仅靠静态检查无法确认 UIKit 显示效果。
