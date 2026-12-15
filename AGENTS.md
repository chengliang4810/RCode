# GCode 代理指南

## 目的

GCode 为 OpenCode 提供共享的 Web、桌面与原生移动端 UI 界面。

本文件只包含常驻的仓库规则与路由。详细工作流属于项目技能与模块文档。

## 指令顺序

编辑前：

1. 遵循本根指南。
2. 加载所有匹配的项目技能。
3. 阅读最近的 `DOCUMENTATION.md` 与包内 `README.md`（若存在）。
4. 遵循本地代码与测试先例。

如果这些来源存在实质性冲突，停止并解决冲突，不要静默选择其一。

## 运行时边界

- `packages/nsh`：原生客户端（iOS、Android，以及 macOS AppKit / Windows Win32 上的 Rust 桌面宿主 `packages/nsh/desktop`）。原生信号拥有其 UI/同步状态；Swift/Java/Rust 宿主拥有凭据、传输、本地 PTY 与原生语音。修改前阅读 `packages/nsh/DOCUMENTATION.md` 与 `packages/nsh/README.md`；共享 React Hook/store 规则适用于 `packages/ui`，不适用于 NSH。
- `packages/gateway`：Effect v4 + Bun TypeScript 后端网关（共享服务或内置 OpenCode 2、多运行时租户编排、完整 8 域能力，含企业微信/微信/飞书/钉钉助理渠道、GCode/OpenCode 插件宿主）。参见 `packages/gateway/DOCUMENTATION.md`。
- `packages/gateway-native`：Rust 原生数据面引擎（字节兼容的 Relay 端到端加密与隧道编解码、快速文件系统/内容扫描与指纹、快速只读 Git 状态/差异/工作树快照），通过 C-ABI FFI（`bun:ffi`）与独立 NDJSON sidecar 二进制（`gcode-gateway-native`）暴露。参见 `packages/gateway-native/DOCUMENTATION.md`。
- `packages/relay-native`：Rust 原生 Layer 1 私有 Relay 与 APNs 推送中继（`crates/relay-core` Sans-I/O + 原生二进制 `gcode-relay`/`gcode-push-relay` + Cloudflare Workers WASM `worker/`）。参见 `packages/relay-native/DOCUMENTATION.md` 与 `docs/specs/gcode-relay-native.md`。
- `packages/web`：浏览器/PWA 前端（`src/`）、`gcode` CLI（`bin/`），以及编译后的双运行时网关分发边界（`dist-gateway/`，由 `packages/gateway` 构建）。
- `packages/ui`：面向浏览器、NSH 桌面与移动端的共享 React UI、状态、同步与运行时契约。
- `packages/docs`：产品文档；不是 Bun workspace。

共享 UI 通过 `@opencode-ai/sdk/v2` / `@opencode/client` 调用官方 OpenCode API。GCode 自有能力使用 `RuntimeAPIs`、`runtimeFetch` 与共享浏览器/实时传输辅助模块。服务端上游集成放在 `packages/gateway`。

除非行为本身属于原生，否则领域后端放在 `packages/gateway`。

共享 React UI 契约必须为每个适用运行时定义有意的行为：Web、NSH 桌面与移动端。

发布产物与仓库链接使用 `example/gcode`。

## 原生、Rust 与调试工具链

- **SQLite（零 C++ ABI）：** `packages/gateway` 使用内置 `bun:sqlite`（主选）与 `node:sqlite`（Node >= 22.13 / Vitest 回退）。`better-sqlite3` 已移除；新的 gateway/NSH 工作不要运行 `ensure-node-better-sqlite3.mjs`。
- **Rust crate：**
  - `packages/gateway-native`：`cargo test --manifest-path packages/gateway-native/Cargo.toml`、`cargo clippy --manifest-path packages/gateway-native/Cargo.toml --all-targets -- -D warnings`、`cargo build --release --manifest-path packages/gateway-native/Cargo.toml`，以及 `bun packages/gateway-native/scripts/cross-compat.mjs`。
  - `packages/relay-native`：`bun run --cwd packages/relay-native test`（运行 `cargo test`、原生与 wasm 构建、Vitest）与 `cargo clippy --manifest-path packages/relay-native/Cargo.toml --workspace --all-targets -- -D warnings`。
  - `packages/nsh/desktop`：`cargo check --manifest-path packages/nsh/desktop/Cargo.toml` 与 `cargo clippy --manifest-path packages/nsh/desktop/Cargo.toml --all-targets -- -D warnings`。
- **本地调试：**
  - NSH 桌面热重载：`bun run --cwd packages/nsh desktop:dev`（重建 `dist-gateway`，运行 `nsh dev --server-only --release`，在 `GCODE_DEV=1` 下把数据隔离到 `com.jimuqu.gcode.nsh.dev`，避免抢占生产 Relay 锁）。
  - NSH iOS 模拟器热重载：`bun run --cwd packages/nsh ios:dev`（需要 macOS + Xcode 26+ 与固定版本 `NSH_BIN`）。
  - 网关独立开发：`bun run --cwd packages/gateway dev`（或 `bun run dev:web:hmr` 使用 Vite HMR + Gateway API）。

## 常驻约束


- 不要修改 `../opencode`；它是独立仓库。
- 除非用户明确要求，不要运行 git 或 GitHub 命令。
- 除非明确要求，不要新增依赖。
- 绝不要添加或记录密钥、bearer token、配对凭据或敏感用户数据。
- 仓库产物不得包含个人域名、机器路径与容器镜像仓库命名空间；使用中性示例与环境驱动的部署引用。
- 保持改动最小，并保留无关的工作区改动。
- 所有主要操作按钮遵循 `packages/ui/src/components/ui/DOCUMENTATION.md#default-action-buttons`；桌面与移动端（包括新功能）统一使用共享的中性实心 `Button` 默认样式。
- 在核心/运行时逻辑中落实安全与正确性，而不仅是 UI 可见性或提示。
- 保持入口与桥接层轻薄；领域逻辑放在职责明确的模块中。
- 当模块所有权、契约或不变量变化时，更新对应文档。

## 问题反馈与预防复发

用户、开发者或评审指出问题时，先复现或核实，再排查共享实现和同类入口。主动提出一条能防止同类问题再次出现的具体检查建议，说明检查对象、触发条件和验证方法。已有检查漏报时优先补强原检查。一次性或无法可靠自动判断的问题，说明原因并给出可重复的人工验收步骤。

修复任务中，能用语法精确判断的约束补 Lint 规则及正反例，涉及状态、时序、布局或交互的补行为回归测试。只要求解释时给出建议即可。交付时简要区分本次修复、已验证的防回归检查和仍需人工确认的范围。适用于所有模块和贡献者。

## 前端布局与交互约束

所有新增或修改的界面都要遵守以下规则。按改动范围验证受影响的平台，NSH 参见 [原生布局验收](packages/nsh/DOCUMENTATION.md#原生布局验收)。

1. **动态内容保持稳定。** 计时、计数、用量等更新不得挤动相邻标题和操作按钮。按需要预留列宽、使用等宽数字，覆盖位数和单位变化。
2. **同级内容共用对齐线。** 同级行的标题起点、数值列和操作区边缘保持一致。混排文字按基线对齐，图标与文字按视觉中心对齐。
3. **按优先级渐进披露。** 空间不足时先收起次要说明，保留核心内容、关键状态和主要操作。收起的信息必须有可发现的查看入口，触屏端不得依赖悬停。
4. **适应实际可用宽度。** 考虑窄窗口、分栏、长文本和多语言。明确哪些内容换行、省略或折叠，截断后仍能查看完整信息。不得出现控件重叠、主要操作被挤出或无法点击。
5. **状态切换保持操作位置。** 加载、运行、完成和失败时，保持无关控件及阅读位置稳定。允许必要的内容展开，错误原因和恢复入口必须可见或可直接访问。

6. **操作图标统一使用 Lucide。** NSH 使用 [Icon](packages/nsh/Icon.tsx) 和项目共享 SVG 图标集。相邻操作统一尺寸、描边、颜色与中心间距。禁止用字符、Emoji、系统图标字体或另一套图标库替代操作图标。原生自绘按钮复用同一份路径，保留平台交互。品牌标志、内容插画、动态进度图与键盘按键标记按各自语义呈现。详见 [图标规范](packages/nsh/DOCUMENTATION.md#操作图标规范)。

7. **列表排序统一采用整行拖拽。** 所有前端列表排序遵循 [拖拽排序规范](.agents/skills/drag-to-reorder/SKILL.md#列表排序交互规范)。整行含留白可起拖，不显示专用拖拽图标。拖动时保持列表原位，用浮动预览和插入线表示落点，松手后一次提交。保留点击和触屏滚动。

8. **禁止临时信息造成布局偏移（Layout Shift）。** 悬停、点击问号、聚焦、复制和保存反馈不得改变原控件、相邻行、滚动位置或可点击区域。简短悬停说明使用工具提示（Tooltip），可点击或触屏说明使用锚定浮层（Popover），短暂操作反馈使用轻提示（Toast）。禁止在普通文档流中临时插入说明、改变行高或扩宽按钮。必须常驻的状态预留稳定空间。主动展开的内容和带恢复操作的持久错误应保留可达入口。验收时对比显示前、显示中、关闭后相邻控件的位置与尺寸，覆盖窄窗口、长文本、触屏和键盘关闭。

9. **双栏列表与详情（List–Detail）应有默认选中项（Default Selection）。** 首次进入或切换数据范围后，列表成功加载且无明确目标时，按分组、筛选和排序后的显示顺序选中第一条可选记录，同步高亮并展示详情。不得抢走键盘焦点、触发写入或覆盖深链接、创建状态、用户选择和草稿。空列表、加载中与失败分别呈现。单栏逐级导航保留列表入口。回归测试应验证无需额外点击即可查看首项、刷新不抢选、切换范围不显示旧详情。

10. **可独立生效的编辑默认自动保存（Autosave）。** 不显示常驻“保存”按钮。开关、单选、下拉、颜色等在用户确认选择时立即保存（Save on Change）。文本、数字、多行输入和代码编辑器在失去焦点时保存（Save on Blur），输入和输入法组词期间只更新草稿。初始加载、回填和未修改的失焦不写入。切换详情、返回或关闭时不得静默丢失修改。校验或写入失败保留草稿并提供重试，旧请求不得覆盖新值。创建、发布、不可逆操作和必须整体校验的表单可保留明确提交，按钮应说明操作目的。

## 正确性不变量

- 优先使用权威状态，而非启发式推断。
- 实时活动从实时通道派生，而不是持久化历史。
- 临时回退要窄范围限定，并在权威状态到达时清除。
- 绝不让请求失败伪装成权威的空成功。
- 让部分结果、回滚、清理与过期数据行为显式可见。
- 一个实体失败不得抹除或阻塞无关的完整实体。
- 按集合自身的顺序来源排序，而不是按身份排序，除非身份顺序就是契约。
- 运行时差异必须是有意的，并在代码中可见。

## UI 状态与运行时所有权

- TanStack Query 拥有运行时作用域的拉取式服务端状态。
- `@reactuses/core` 已安装，拥有标准浏览器、DOM、事件、定时器、观察器与存储交互 Hook。
- Zustand 与组件状态拥有 UI 选择、草稿与变更编排。
- `RuntimeAPIs`、`runtimeFetch` 与 relay 传输拥有跨运行时与实时边界。
- 使用 `useEffect` 同步外部系统。派生值在渲染期间计算，变更由事件处理器触发。
- 共享 UI 绝不使用 `React.useCallback` 或 `useCallback`。事件处理器与传给子组件或外部订阅、需要稳定身份的 callback 使用 `@reactuses/core` 的 `useEvent`。
- 渲染期选择器、同步派生计算与 callback 工厂使用 `useMemo`、模块级纯函数或普通函数。`useEvent` 仅用于事件时回调，因为其最新实现在布局阶段变化。
- Effect 重跑条件表达真实的语义依赖。`useEvent` 的身份绝不用来控制 effect 的重跑条件。

## 会话索引与性能不变量

- Composer 响应性是发布阻断级不变量。输入处理器、草稿订阅、自动补全、相邻控件或其共享 store 的改动必须加载 `performance-engineering`，并遵循 `packages/ui/src/composer/DOCUMENTATION.md#input-responsiveness-contract` 中的输入预算与验证契约。
- 运行时会话索引由 SQLite 支撑，拥有持久的冷启动会话摘要。
- 服务端拥有的刷新调度器执行有界的目录刷新；会话内容、子会话与消息变更抢占索引刷新工作。
- 侧边栏列表所有权保持索引驱动。显示快照保持有界，而目录级清理使用权威完整目录。
- 跨目录选择器只订阅窄范围的子 store 字段。每会话状态读取器只订阅其会话条目。
- 为未变化的状态保留稳定引用，并把高频消费者与外壳和布局订阅者隔离。

## 文档发现

修改模块前，搜索最近的 `DOCUMENTATION.md`；包级工作前，阅读其 `README.md`。在 `packages/**/DOCUMENTATION.md` 下动态发现文档，而不是依赖静态穷举映射。

高价值锚点：

- NSH 原生客户端（iOS / Android / Rust 桌面）：`packages/nsh/DOCUMENTATION.md`、`packages/nsh/README.md`
- 后端网关（Effect v4 + Bun）：`packages/gateway/DOCUMENTATION.md`、`packages/gateway/README.md`
- Rust 网关原生引擎（FFI / sidecar）：`packages/gateway-native/DOCUMENTATION.md`
- Rust 原生 Relay（Docker / Workers WASM）：`packages/relay-native/DOCUMENTATION.md`、`packages/relay-native/README.md`
- 应用路由（path 模式）：`packages/ui/src/router/DOCUMENTATION.md`
- 同步：`packages/ui/src/sync/DOCUMENTATION.md`
- Store：`packages/ui/src/stores/DOCUMENTATION.md`
- 共享 UI 原语（Select / 可搜索选择器、对话框、移动端弹层）：`packages/ui/src/components/ui/DOCUMENTATION.md`
- CLI：`packages/web/bin/lib/DOCUMENTATION.md`
- 测试（Vitest 项目）：`vitest.config.ts`

## 项目技能

项目技能位于 `.agents/skills/*/SKILL.md`。编辑前加载所有匹配的技能；可能同时适用多个技能。技能是其详细工作流与检查清单的权威来源。

| 触发条件 | 必需技能 |
|---|---|
| 任何源码、依赖、导出、构建配置、生成资源、包契约或模块所有权变更 | `gcode-change-discipline` |
| CLI 命令、提示、终端输出、非 TTY、`--quiet` 或 `--json` 行为 | `clack-cli-patterns` |
| 共享 UI 数据访问、React Hook、`@tanstack/react-query`、query key/缓存/失效、`@reactuses/core`、浏览器 Hook、OpenCode SDK、`RuntimeAPIs`、运行时 fetch/认证/URL、桥接/代理、运行时切换或服务端 API 路由 | `ui-api-decoupling` |
| 会话同步、引导/重连、reducer、轮询、乐观状态、队列、实时状态、对账或目录作用域缓存 | `sync-state-invariants` |
| Composer 输入/相邻控件、渲染/store/事件热路径、大列表、缓存/索引、高 CPU/内存、卡顿、冻结或性能回归 | `performance-engineering` |
| 转录滚动、历史前插/加载更多、阅读锚点、自动跟随、行渲染 key 或视口跳动 | `scroll-anchoring` |
| WebSocket、SSE、流式传输、运行时传输内部或私有 relay | `relay-transport` |
| UI 组件、样式、颜色、按钮或图标 | `theme-system` |
| 面向用户或可访问的 UI 文本、标签、aria、toast、对话框或导航文案 | `locale-ui-patterns` |
| 设置 UI、设置对话框、配置界面或设置搜索 | `settings-ui-patterns` |
| 可排序或拖拽重排行为，尤其是 `@dnd-kit` 与触摸/换行布局 | `drag-to-reorder` |
| NSH iOS 模拟器构建、启动、预览、手势或 `serve-sim` 控制 | `serve-sim` |

纯代码阅读或解释不需要实现技能，除非需要理解专门的子系统。

## 测试

JS/TS workspace 测试运行在 Vitest 4（`vitest.config.ts` 的 `projects`）。Rust crate 运行 `cargo test`。不要使用 `bun test` 或 `node --test` 作为 JS/TS 运行器。

| 命令 | 范围 |
|---|---|
| `bunx vitest run --project <name> <file>` | 单个 Vitest 项目，可选文件（聚焦运行首选） |
| `bun run --cwd packages/<pkg> test` | 该包完整测试套件（`relay-native` 含 Rust） |
| `bun run test:ui` | `@jimuqu/ui` |
| `bun run test` | 所有 workspace 包的 `test` 脚本 |
| `cargo test --manifest-path packages/<crate>/Cargo.toml` | Rust crate 测试（`gateway-native`、`relay-native`、`nsh/desktop`） |

Vitest 项目名（`vitest.config.ts`）：`@jimuqu/ui`、`@jimuqu/gateway`、`@jimuqu/web`、`@jimuqu/nsh`、`@jimuqu/relay-native`。

- 新的 JS/TS 测试从 `vitest` 导入。`bun:test` 仍可通过 `scripts/test/bun-test-shim.ts` 工作；必须优先于静态导入的模块 mock 使用 `vi.hoisted` + `vi.mock`，而不是 `mock.module`。
- `packages/ui` 使用 `happy-dom`。不要用 `new URL(..., import.meta.url)` 读取本地文件（它不是 `file:` URL）；使用 `path.join(path.dirname(fileURLToPath(import.meta.url)), ...)`。
- `packages/gateway` 测试使用内置 `bun:sqlite` / `node:sqlite`（无 `better-sqlite3` ABI 步骤）。注意：根 `bun run test:vitest` 目前仍先运行 `ensure-node-better-sqlite3.mjs`；优先使用 `bunx vitest run --project <name>` 或 `bun run --cwd packages/<pkg> test`。

## 验证

- 品牌审计：`bun run check:brand` 必须保持通过（无已移除的身份标记）。
- 前端变更运行 `bun run lint:ui`，规则改动另运行 `bun run test:ui-lint`。不得通过扩充历史基线或禁用规则绕过检查。见 [UI Lint 指南](scripts/eslint-plugin-gcode/README.md)。
- 以 `package.json` 脚本作为命令的权威来源，注意当前覆盖边界：
  - **Lint（`bun run lint`）**：运行品牌审计、UI Lint、Rust 工作区 Clippy、NSH 检查与 relay-native lint。静态检查通过仍需按变更范围验证原生布局和交互。
  - **死代码（`bun run dead-code`）**：在 JS/TS workspace（`ui`、`web` 与 `nsh` 的 TS 部分）上运行 `knip`。它**不**覆盖 `packages/gateway`、`packages/gateway-native`、`packages/relay-native` 或 Rust 代码（Rust 使用 `cargo clippy` / `rustc` 的 `dead_code` lint）。在覆盖的 TS/JS workspace 中新增/删除/重命名文件或导出时，把 `bun run dead-code` 视为建议性检查。
- 优先对触及面运行聚焦的 Vitest / `cargo test`，契约更广时再运行所属包的 `test` 脚本。
- 仅文档或孤立配置变更时，运行最窄的相关验证（`bun run check:brand`；`packages/docs/` 变更时运行 `bun run docs:validate`）。
- 如实报告哪些已验证、哪些未验证。静态检查本身不能证明运行时、relay、性能或平台正确性。

## 代理技能

### Issue 追踪

工单以本地 Markdown 形式存放在 `.scratch/<feature>/issues/`。参见 `docs/agents/issue-tracker.md`。

### 领域文档

使用单一的 `CONTEXT.md` 与 `docs/specs/`。参见 `docs/agents/domain.md`。
