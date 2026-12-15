# GCode UI Lint

适用范围是 `packages/nsh` 内的生产 TSX 文件及以 `-style`、`-styles`、`-theme`、`-palette`、`-colors` 结尾的 TS 文件。测试、夹具、演示和构建目录的具体排除项见 [配置](index.mjs)。桌面主题定义文件可以定义颜色。其他平台的 Rust、Swift、Java 及运行时生成的界面不在本检查范围内。

## 本地开发

使用仓库指定的 Node.js 24 和 Bun 1.3.14。执行 `bun install` 后，在 VS Code 中安装推荐的 ESLint 扩展并从仓库根目录打开工程。其他编辑器可使用相同的 [ESLint 配置](../../eslint.config.mjs)。命令行与编辑器使用相同的规则和历史基线。

| 命令 | 用途 |
| --- | --- |
| `bun run lint:ui` | 扫描完整范围，新增问题返回非零退出码 |
| `bun run lint:ui:fix` | 仅将静态数字图标尺寸从字符串改成数值，再检查剩余问题 |
| `bun run lint:ui:audit` | 展示历史和新增问题的文件、位置及原因，存在命中时返回非零退出码 |
| `bun run lint:ui:prune` | 修复后移除已消失的历史记录，不能新增豁免 |
| `bun run test:ui-lint` | 运行规则正反例、自动修复与基线测试 |

## 检查范围

下列名称使用 `gcode/` 前缀。每条规则的可运行示例见 [规则测试](../../packages/nsh/ui-lint.test.mjs)。

| 规则 | 实际检查的代码 |
| --- | --- |
| no-foreign-icons、no-raw-svg-icons、no-text-icons | 直接引入其他图标包、交互控件中的 SVG、用独立字符或 Emoji 作操作图标 |
| no-hardcoded-colors、no-arbitrary-font-size | 颜色属性字面量、固定色板类、任意字号类 |
| require-shared-button、require-shared-controls、no-legacy-components | HTML 或外部按钮、模拟普通按钮的 View、设置页直接使用原始控件、旧 Web 控件导入 |
| require-accessible-label、require-tooltip | 单个 Icon 子节点的按钮缺少无障碍名称，以及桌面文件中此类按钮缺少提示 |
| no-hardcoded-text | Text 和 Button 的静态正文、标签、占位符和提示文案 |
| prefer-autosave、save-on-blur | 设置页直接使用通用保存标签、输入 onChange 中直接调用常见写入方法 |
| no-drag-handle、no-inline-feedback | 专用拖拽手柄、已知临时反馈状态直接插入文本行 |
| no-direct-fetch、no-hardcoded-endpoint | 直接 fetch 和请求函数中的固定服务地址 |
| numeric-icon-size | 图标 size 属性使用纯数字字符串，可自动修复 |

静态分析无法保证跨函数写入时机、动态文案、运行时颜色、控件实际位置或读屏体验。布局、失焦写入、重复请求、切换范围与失败恢复仍按 [原生布局验收](../../packages/nsh/DOCUMENTATION.md#原生布局验收) 和业务合同补测试。

## 提交和持续集成

- 普通克隆执行 `bun install` 时，prepare 在没有自定义钩子的情况下安装 pre-commit。安装器保留已有钩子。使用自定义 hooksPath、独立工作树或禁用了安装脚本时，在实际生效的 pre-commit 中调用 `node scripts/lint-ui.mjs --staged` 并传播失败退出码。提交前只检查暂存版本，不改写文件。
- 根目录 `bun run lint` 和 `bun run build` 都先检查 UI。直接调用底层构建命令不经过此入口。
- [UI Lint 工作流](../../.github/workflows/ui-lint.yml) 在推送和 PR 上运行规则测试与全量扫描。仓库管理员应在主分支保护中将 `ui-lint` 设为必需检查。首次引入基线、创建新分支等缺少旧基线的场景由评审确认。规则、排除项和工作流自身的修改必须评审。

## 存量与例外

[历史基线](baseline.json) 只保存相对路径、规则、所属声明和相关语法片段的摘要及次数，不保存源码。移动行号不会新增问题。改动命中片段、跨文件移动或复制同一违规会重新检查。清理存量后提交缩减的基线。CI 在有对照版本时禁止扩大基线，并要求移除失效记录。禁止行内禁用规则。

若发现误报，先写最小合法示例和对应违规示例，按组件职责缩小检测条件。不要把整页加入排除列表。若问题无法由语法可靠判断，优先补充实际行为测试。
