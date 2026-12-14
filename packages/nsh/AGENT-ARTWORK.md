# Native Agent 素材

## 归属与身份

`chat-identity-core.ts` 保留四个生成的 `build` / `plan` / `explore` / `general` 模板及其按 seed 分流的调色板快速路径。其他身份调用 `agent-avatar-runtime.generated.js`，该文件由未改动的共享模块 `packages/ui/src/lib/agentAvatarDataUri.ts` 构建。归一化、Bottts Neutral 几何形状、署名信息、确定性 ID、URI 序列化以及共享的 128 项 / 1 MiB LRU 仍归该渲染器所有。空身份使用其现有的 `default` seed；任意名称和含特殊属性的名称各自保留自己的面孔。非法的底板颜色会在进入任一渲染路径之前被拒绝。

## 内嵌运行时边界

DiceBear core 10.7.0 在经校验的 Style/Options 数据中要求使用 `structuredClone`。其公开构造函数不接受传入克隆实现。`scripts/generate-agent-artwork.mjs` 打包现有渲染器与上游校验器，只在固定版本的、会用到克隆的模块内部注入对 `cloneAgentArtworkData` 的词法导入。它绝不修改已安装的包或运行时全局对象，也不替换任何绘制/选择算法。

`agent-avatar-clone.ts` 递归克隆被准入的纯数据域。与 JSON 序列化不同，它保留实际存在的 `undefined`、数值（包括负零）、稀疏数组、自有可枚举属性以及共享/循环引用。对原型敏感的键会以数据属性的方式定义。非纯对象、函数以及作为值出现的 symbol 会被显式拒绝；这不是通用的 structured-clone polyfill。两个上游 schema 校验器仍保留在生成的运行时中。

生成器会审计全部六个上游克隆点；渲染器加载的三个模块中包含其中五个。未使用的 OptionsDescriptor 会被 tree-shaking 移除。版本或克隆点发生变化会使生成失败，而不是静默扩展适配层。生成的元数据记录源文件哈希、克隆点、版本、输出摘要以及无外部导入这一事实。JS 产物保留上游 MIT 许可证与内嵌素材的署名信息。Web 调用方保持原有的 API 与依赖路径。

## 重新生成与校验

```sh
bun packages/nsh/scripts/generate-agent-artwork.mjs
bun packages/nsh/scripts/generate-agent-artwork.mjs --check
bunx vitest run --config packages/nsh/task-editor-vitest.config.mts \
  packages/nsh/agent-avatar-clone.test.ts \
  packages/nsh/chat-identity-neutral.test.ts \
  packages/nsh/chat-identity-runtime.test.ts \
  packages/nsh/transcript-tools-identity.test.ts \
  packages/nsh/chat-models-runtime.test.ts
```

测试会把真实的 Native 输出与 Web 素材进行比对，保留禁止引入 React / DiceBear 的守卫，禁止访问全局克隆，检查依赖闭包并统计重复读取的工作量。在缺少相关全局对象的 Node VM 中运行以及 NSH 静态编译，并不能证明 QuickJS 执行或 UIKit 呈现；这些串行运行时检查由 main 负责。
