# GCode

GCode 是面向 Windows、macOS、Android 和 iOS 的原生编程客户端。桌面端内置 Rust 编程助手，在电脑上读写项目文件、运行命令和保存会话。手机配对后可以继续同一会话、查看执行结果、发送会话附件和下载电脑上的文件。

## 开始使用

1. 在桌面端打开本地项目，在设置中添加模型。可选协议为 OpenAI Chat Completions、OpenAI Responses 和 Anthropic Messages。
2. 填写服务地址和模型 ID。通常只需填写服务根地址，例如 `https://api.example.com`。也可填写 `https://api.example.com/v1`。如果服务商要求使用完整端点，在地址末尾加 `#`，例如 `https://api.example.com/custom/chat#`，客户端会按原路径发送请求。
3. 新建会话，选择模型并描述任务。助手可以直接修改文件和运行命令，请在可信项目中使用。需要先审阅方案时可用 `/plan`，持续推进多步任务可用 `/goal`。
4. 手机和电脑在同一局域网时，可用手机扫描桌面端配对码。跨网络连接可选用[私有 Relay](packages/relay-native/README.md)，在启动桌面端前通过环境变量 `GCODE_RELAY_URL` 指定中继地址。手机连接和定时任务都需要桌面端保持运行，Windows 可将客户端保留在托盘中。

## 项目与会话

- 在文件浏览器中打开项目文件，使用语法高亮编辑器、内置终端和代码差异视图。可用 Git 工作树隔离并行改动。
- 会话以 JSONL 保存。桌面端右键单击会话可克隆会话，也可在 AI 回复下方分叉新会话。分叉和回退对话保留工作区文件，撤销某一轮代码改动需要单独操作。
- 编程助手可以委派子任务，使用 Skills、Hooks 和 MCP 工具。可通过语音输入任务，按会话查看模型用量与费用。

## 本地开发

在仓库根目录运行以下命令。准备 Bun 1.3.14、Node.js 22 或更高版本、支持 Rust 2024 的工具链和 Clippy。NSH 使用仓库[锁定的版本](packages/nsh/scripts/nsh-toolchain.mjs)，可通过 `NSH_BIN` 指定对应的可执行文件。Windows 还需要 MSVC 和 Windows SDK。

```sh
bun install
bun run dev:desktop
```

开发脚本构建原生宿主并启动 NSH 热重载服务，默认使用独立的开发数据目录。首次构建需要下载工具链依赖。

| 目标 | 命令 | 条件 |
| --- | --- | --- |
| 桌面发布包 | `bun run --cwd packages/nsh desktop:build` | Windows 或 macOS，产物位于 `packages/nsh/.nsh/out/desktop` |
| Android 安装包 | `bun run --cwd packages/nsh android:build` | JDK 17、Android SDK 35、Build Tools 和 NDK |
| iOS 模拟器 | `bun run --cwd packages/nsh ios:dev` | macOS、Xcode 26 或更高版本及匹配的 NSH iOS 开发包 |

## 验证

根 Cargo 工作区包含 `crates/gcode-*`，负责模型协议、编程助手、会话、工具、自动化与设备连接。以下命令分别检查核心、原生界面与品牌标识。

```sh
cargo test --workspace --locked --release
cargo clippy --workspace --locked --release --all-targets -- -D warnings
bun run --cwd packages/nsh nsh:check
bun run --cwd packages/nsh test
bun run check:brand
```

桌面宿主使用单独的 Cargo 清单。先运行一次 `bun run --cwd packages/nsh desktop:build`，再进入 `packages/nsh/desktop`，按平台复用构建生成的 NSH 补丁。

**Windows（PowerShell）**

```powershell
$patches = "paths = ['target/window-appearance/crates/nsh-core', 'target/window-appearance/crates/nsh-engine', 'target/windows-input/crates/nsh-platform-windows', 'target/windows-input/crates/nsh-base']"
cargo test --config $patches
cargo clippy --config $patches --all-targets -- -D warnings
```

**macOS**

```sh
patches="paths = ['target/window-appearance/crates/nsh-core', 'target/window-appearance/crates/nsh-engine', 'target/window-appearance/crates/nsh-platform-macos']"
cargo test --config "$patches"
cargo clippy --config "$patches" --all-targets -- -D warnings
```

[Relay](packages/relay-native/README.md) 使用独立工作区。回到仓库根目录，运行 Relay 服务端测试和静态检查可使用以下命令。

```sh
cargo test --manifest-path packages/relay-native/Cargo.toml --workspace
cargo clippy --manifest-path packages/relay-native/Cargo.toml --workspace --all-targets -- -D warnings
```

默认测试跳过需要独立 Relay 或模型服务的集成用例。桌面端的 Relay 预览和 Android 配对测试需要将 `GCODE_RELAY_URL` 指向本机回环地址上的测试中继。Android 配对测试还需要 JDK 17。

[贡献指南](CONTRIBUTING.md) · [反馈问题](https://github.com/example/gcode/issues) · [版本发布](https://github.com/example/gcode/releases)
