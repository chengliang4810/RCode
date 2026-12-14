<h1 align="center">GCode</h1>

<p align="center">
  <strong>原生、极速、精致的 AI 工作台。</strong><br />
  基于 OpenCode，以 NSH 与 Rust 原生构建（零 Electron）。<br />
  macOS · Windows · Linux CLI · iOS · iPadOS · Android · Apple Watch
</p>

## 核心特性

- **彻底原生，零 Electron**：基于 `NSH` 与 Rust 构建——原生 macOS AppKit、Windows Win32、iOS / iPadOS UIKit 与灵动岛、原生 Android、Apple Watch 推送，以及自包含 Linux CLI。
- **基于 OpenCode**：完整支持多模型提供商、Agent、Skills、斜杠命令、MCP、Magpie 模型与 `/goal` 目标工作流。
- **精致克制的原生美学**：macOS 26 / iOS 26 液态玻璃质感、20+ 套深浅色主题（Cursor、Tokyo Night、Vitesse、Nord 及自定义 JSON）、JetBrains Mono 语法高亮 Diff 与内置实时预览。

## 性能与实测

同一台 **Apple M4 Pro**（12 核 · 64 GB RAM · macOS）下，在 60 模块 TypeScript 仓库内单实例并发实测（整棵进程树串行独占采样）：

| 桌面 ADE | 20 并发峰值内存 | 空载 CPU | 5 路并发耗时 | 冷启动 |
| --- | ---: | ---: | ---: | ---: |
| **GCode (Native / NSH)** | **454 MB** | **1.0%** | **3.9 s** | **210 ms** |
| Codex | 2,004 MB | 41.6% | 67.5 s | 5,123 ms |
| T3 Code | 2,153 MB | 35.9% | 67.7 s | 1,177 ms |
| Cursor | 4,060 MB | 47.9% | 25.2 s | 1,843 ms |

<details>
<summary>展开完整 6 款桌面 ADE 实测数据</summary>

| 桌面 ADE | 空载 CPU | 空载内存 | 5 路并发耗时 | 20 并发峰值内存 | Post-GC 稳态 | 冷启动 TTI |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| **GCode (Native / NSH)** | **1.0%** | **398 MB** | **3.9 s** | **454 MB** | **451 MB** | **210 ms** |
| DeepSeek Harness | 5.9% | 1,010 MB | 28.1 s | 994 MB | 813 MB | 641 ms |
| Paseo | 7.2% | 1,291 MB | 26.3 s | 1,164 MB | 1,034 MB | 1,596 ms |
| Codex | 41.6% | 1,584 MB | 67.5 s | 2,004 MB | 1,626 MB | 5,123 ms |
| T3 Code | 35.9% | 1,828 MB | 67.7 s | 2,153 MB | 1,571 MB | 1,177 ms |
| Cursor | 47.9% | 3,392 MB | 25.2 s | 4,060 MB | 3,368 MB | 1,843 ms |

</details>

## 可以做什么

- **原生级编码与审查**：按项目组织会话，用 Git Worktree 隔离改动，查看多段 Diff、直接暂存提交，并内置本地服务实时预览。
- **远程项目直连**：通过 **SSH**、**局域网扫码** 或 **端到端加密中继（E2EE Relay）** 挂载 Linux、Windows 与 GPU 服务器，远端原机执行、零本地克隆。
- **多渠道常驻助理**：接入**微信、企业微信、飞书、钉钉**直接派活，支持持久记忆与实时会话回执卡。
- **移动、语音与用量**：桌面与手机同款按住说话，单手左滑置顶/归档，灵动岛与 Apple Watch 实时进度推送，并聚合多模型花费、Token 趋势与套餐余量。
- **自动推进与定时任务**：用 `/goal` 持续完成多步目标，按天或 Cron 定时执行巡检并保留完整运行日志。

## 开始使用

1. 安装 GCode 桌面端（macOS / Windows / Linux），手机端安装 Android APK。
2. 打开本机或 SSH 远端项目，在设置中连接模型提供商即可开始会话。
3. 需要手机接续时，通过局域网扫码或加密 Relay 与主机配对。

文件与代码执行始终留在主机上，远程访问与定时任务需要主机保持在线。

## 参与开发

需要 Bun 1.3.14、Node.js 24、Rust 以及 OpenCode 2 运行时。

```bash
git clone https://github.com/example/gcode.git
cd gcode
bun install
bun run --cwd packages/nsh desktop:dev
```

- **原生桌面端（macOS / Windows）**：`bun run --cwd packages/nsh desktop:dev`
- **原生 iOS 模拟器**：`bun run --cwd packages/nsh ios:dev`
- **本地网关服务**：`bun run dev:web:server`

仓库结构：

- `packages/nsh` — 跨平台原生客户端（iOS UIKit/Swift、Android 与 `packages/nsh/desktop` Rust 桌面宿主）
- `packages/gateway` & `packages/gateway-native` — Effect v4 + Bun 后端网关与 Rust 原生数据面引擎
- `packages/relay-native` — Rust Layer 1 私有端到端加密中继与 APNs 推送中继（原生二进制及 Cloudflare Workers WASM）
- `packages/ui` — 面向原生端复用的纯领域逻辑、主题与多语言字典
- `packages/web` — `@jimuqu/web` CLI、自包含 Linux 便携包与 `dist-gateway` 分发入口
- `packages/docs` — 中文使用手册

[贡献指南](CONTRIBUTING.md) · [反馈问题](https://github.com/example/gcode/issues) · [版本发布](https://github.com/example/gcode/releases)

## 致谢

感谢 [OpenCode](https://opencode.ai) 提供的开源基础。
