# 参与 GCode 开发

## 快速开始

仓库开发使用 **Bun 1.3.14**、**Node.js 24**（见 `.nvmrc`）与 **Rust**（edition 2024，用于 `packages/gateway-native`、`packages/relay-native` 与 `packages/nsh/desktop`）。iOS 构建需要 macOS、Xcode 26+ 与固定版本的 NSH CLI（见 `packages/nsh/README.md`）。

```bash
git clone https://github.com/example/gcode.git
cd gcode
nvm use
bun install
```

## 问题反馈与防回归

所有贡献者处理缺陷时，请说明如何复现、哪些入口共用同一实现、怎样防止复发。优先补强漏报的检查。语法问题配 Lint 正反例，交互和状态问题配行为测试。难以自动验证的情况请给出设备、操作和预期结果，便于他人复验。

前端改动遵循 [前端布局与交互约束](AGENTS.md#前端布局与交互约束)。安装依赖后，提交前检查暂存的 UI 文件。运行 `bun run lint:ui` 检查整个 UI 范围，运行 `bun run test:ui-lint` 验证规则。编辑器、历史问题和 CI 配置见 [UI Lint 指南](scripts/eslint-plugin-gcode/README.md)。

## 开发脚本

### 仓库布局

- workspace 级配置与贡献者入口放在根目录。
- 可执行的维护脚本放在 `scripts/`，Vite 辅助脚本放在 `scripts/vite/`。
- Relay 部署文件位于 `packages/relay-native/`（Rust 原生与 Cloudflare Workers WASM）。
- `deploy/dev/` 包含可选的本地代理示例。
- `.scratch/` 是被忽略的本地工作材料，不是受版本管理的文档目录。
- 业务依赖声明在所属 workspace。根依赖只用于共享工具与 workspace 级 override。
- 浏览器 Vite 入口是 `packages/web/vite.config.ts`；后端网关从 `packages/gateway` 编译到 `packages/web/dist-gateway/`。

除非某节另有说明，命令都在项目根目录执行。

### NSH 原生客户端（`packages/nsh`）

```bash
bun run --cwd packages/nsh desktop:dev   # Rust 桌面宿主 + NSH 热重载 + 本地 Gateway（隔离的开发数据）
bun run --cwd packages/nsh desktop:build # 打包原生桌面应用（macOS / Windows）
bun run --cwd packages/nsh ios:dev       # iOS 模拟器热重载（macOS + Xcode 26+）
bun run --cwd packages/nsh ios:build     # 构建 iOS 模拟器 .app
bun run --cwd packages/nsh android:build # 构建 Android APK
bun run --cwd packages/nsh nsh:check     # NSH TSX 类型/语法检查
```

工具链与平台细节见 [`packages/nsh/README.md`](./packages/nsh/README.md) 与 [`packages/nsh/DOCUMENTATION.md`](./packages/nsh/DOCUMENTATION.md)。

### 后端网关与 Rust 原生引擎

```bash
bun run --cwd packages/gateway dev               # 直接运行 Effect v4 + Bun 网关
bun run --cwd packages/gateway type-check        # 网关 TS 类型检查
bun run --cwd packages/gateway test              # 运行网关 Vitest 套件
bun run --cwd packages/web build:gateway         # 打包 dist-gateway/（Bun + Node >= 22.13）

cargo test --manifest-path packages/gateway-native/Cargo.toml
cargo clippy --manifest-path packages/gateway-native/Cargo.toml --all-targets -- -D warnings

bun run --cwd packages/relay-native test         # cargo test + 原生/wasm 构建 + Vitest
```

### Web

| 脚本 | 说明 | 端口 |
|------|------|------|
| `bun run dev:web:server` | 启动 Vite 开发服务与 Gateway API。 | `5180`（Vite）、`3902`（API） |
| `bun run start:web` | 通过 `gcode serve` 启动打包后的 web/gateway 服务。 | 默认 `3000` |

端口可通过环境变量配置：`GCODE_PORT`、`GCODE_HMR_UI_PORT`、`GCODE_HMR_API_PORT`。SQLite 使用内置 `bun:sqlite` / `node:sqlite`（无需 `better-sqlite3` ABI 重建）。

### 原生桌面端

桌面端通过原生 NSH 宿主（`packages/nsh/desktop`）支持 macOS 与 Windows；构建命令见 `packages/nsh/README.md`。

macOS 构建生成 `dmg` 与 `zip` 文件；公证打包与图标资源制作需要 Xcode/构建工具。

Windows 构建生成 NSIS 安装包；未设置签名环境变量时，构建脚本生成未签名安装包。

## 构建与打包命令

| 命令 | 作用 |
|---------|------|
| `bun run build` | 构建所有 workspace |
| `bun run build:web` | 只构建 `packages/web` |
| `bun run build:ui` | 只构建 `packages/ui` |
| `bun run pack:web` | 为 `@jimuqu/web` 创建包归档 |
| `bun run pack:portable` | 创建 Linux 便携包 |

## 平台构建说明

桌面安装包通常需要在目标平台构建。

macOS：

```bash
bun run --cwd packages/nsh desktop:build
```

Windows：

```bash
bun run --cwd packages/nsh desktop:build
```

Linux 支持 Web/CLI 开发；Linux 桌面应用仍在计划中。

## 提交前

```bash
bun run lint                               # 品牌、UI 规则、Rust、NSH 和 Relay 检查
bun run --cwd packages/gateway type-check  # 修改 packages/gateway 时
bun run --cwd packages/nsh nsh:check       # 修改 packages/nsh 时
bun run build                              # 构建 workspace 包
```

Rust crate（`packages/gateway-native`、`packages/relay-native`、`packages/nsh/desktop`）请运行 `cargo clippy --manifest-path <Cargo.toml> --all-targets -- -D warnings` 与 `cargo test`。

仅文档变更时运行：

```bash
bun run check:brand
bun run docs:validate   # 修改 packages/docs/ 时
```

## 代码风格

- 只使用函数式 React 组件（`packages/ui` / `packages/web`；`packages/nsh` 使用 NSH 信号，不用 React）
- TypeScript 严格模式——没有正当理由不要使用 `any`
- 使用 `packages/ui/src/lib/theme/` 中已有的主题颜色/字体——不要新增
- 组件必须同时支持浅色与深色主题
- 优先使用提前返回与 `if/else`/`switch`，避免嵌套三元表达式
- 样式使用 Tailwind v4；字体通过 `packages/ui/src/lib/typography.ts`

## Pull Request

1. Fork 并创建分支
2. 完成修改
3. 运行上述验证命令
4. 提交 PR，清晰说明改了什么以及为什么

## 项目结构

```
packages/
  nsh/            原生客户端（iOS、Android 与 Rust 桌面宿主 desktop/）
  gateway/         Effect v4 + Bun 后端网关（OpenCode 2、渠道、插件）
  gateway-native/  Rust 原生数据面引擎（E2EE、隧道编解码、FS 扫描、Git）
  relay-native/    Rust Layer 1 私有 Relay 与 APNs 推送（原生二进制 + Workers WASM）
  web/             浏览器/PWA 前端（Vite）、gcode CLI 与 dist-gateway/ 包
  ui/              共享 React 组件、Hook、Store 与主题系统
  docs/            产品手册内容
```

架构细节见 [AGENTS.md](./AGENTS.md)。

## 不是开发者？

你仍然可以帮忙：

- 报告 bug 或 UX 问题——哪怕只是"这里让人困惑"也是宝贵的反馈
- 在不同设备、浏览器或 OS 版本上测试
- 通过 issue 提出功能或改进建议
- 帮助他人

## 有问题？

提交 [issue](https://github.com/example/gcode/issues)。
