# GCode Native Relay (`@jimuqu/relay-native`)

Rust 原生高性能 GCode Private Relay（Layer 1 隧道中继 + APNs Push Relay），支持 GCode Host 与各端客户端直连。


## 核心特性

- **统一 Sans-I/O Rust 内核（`crates/relay-core`）**：协议解析、P-256 ECDSA 验签、防重放、准入限流、Host/Client 配对路由与背压核算统一实现，同时编译至原生二进制与 `wasm32-unknown-unknown`。
- **极简静态二进制与 Distroless 镜像**：`gcode-relay` 与 `gcode-push-relay` 通过 musl 全静态编译（内嵌 SQLite），运行镜像基于 `gcr.io/distroless/static-debian12:nonroot`，无需 Node.js 运行时，内置 `--healthcheck` 探针。
- **零 `nodejs_compat` 的 Cloudflare Workers WASM**：控制面在 `gcode_relay_wasm.wasm` 中运行，数据面帧在 Durable Object V8 中直接零拷贝 `peerWs.send(data)` 透传，并可选用 WebSocket Hibernation。
- **独立多端发布**：通过 `relay-native/v*` 标签独立发布 5 端原生二进制（含 `SHA256SUMS.txt`）、`linux/amd64` + `linux/arm64` 多架构 Docker 镜像与 Cloudflare Workers WASM bundle。

---

## 快速部署

### 1. Cloudflare Workers（仅 Layer 1，零 `nodejs_compat`）

Cloudflare Workers 部署使用单 Durable Object（`GCodeRelay` / `relay-v1`）承载全局 Layer 1 状态，不加载 `nodejs_compat`，也不持有任何 Apple APNs 私钥（如需推送，请单独部署 `gcode-push-relay` 并在 GCode Host 上配置 `GCODE_PUSH_RELAY_URL`）。

#### 从源码构建并部署

```sh
cd packages/relay-native
bun run build:wasm
npx --yes wrangler@4.156.1 login
npx --yes wrangler@4.156.1 deploy --config wrangler.jsonc
```

#### 从 GitHub Release Worker Bundle 部署

```sh
curl -fsSLO https://github.com/example/gcode/releases/download/relay-native/v<version>/gcode-relay-native-worker-v<version>.tar.gz
curl -fsSLO https://github.com/example/gcode/releases/download/relay-native/v<version>/SHA256SUMS.txt
sha256sum --ignore-missing -c SHA256SUMS.txt
tar -xzf gcode-relay-native-worker-v<version>.tar.gz
cd gcode-relay-native-worker-v<version>
npx --yes wrangler@4.156.1 deploy --config wrangler.jsonc
```

#### Worker 部署说明

[`wrangler.jsonc`](./wrangler.jsonc) 固定 Worker 名称（`gcode-relay-worker`）、Durable Object 绑定（`GCODE_RELAY` / `GCodeRelay`）与 `v1` SQLite migration，执行 `wrangler deploy` 即可发布；Host 会在重连后自动恢复路由。

- 默认 `GCODE_RELAY_HIBERNATION="false"`（普通接受模式）。
- 如需启用 Durable Object WebSocket Hibernation（`acceptWebSocket` + `alarm`），在本地配置或 Cloudflare 控制台设置 `GCODE_RELAY_HIBERNATION="true"`。
- 生产环境建议通过自定义域名（如 `wss://relay.example.invalid/ws`）与 Cloudflare WAF/速率限制配合使用。

---

### 2. Docker & Docker Compose

官方多架构镜像同时提供 `linux/amd64` 与 `linux/arm64`，包含 `/usr/local/bin/gcode-relay`（默认入口）和 `/usr/local/bin/gcode-push-relay`。

#### Layer 1 Private Relay（推荐默认：loopback 绑定 + 外部 TLS 反代）

```sh
cd packages/relay-native
GCODE_RELAY_SERVER_PUBLIC_URL=wss://relay.example.invalid/ws \
GCODE_RELAY_PUBLISHED_PORT=8787 \
docker compose -f docker-compose.yml up -d --build
```

使用已发布镜像（不触发本地编译）：

```sh
GCODE_RELAY_NATIVE_IMAGE='<dockerhub-username>/gcode-relay-native:<version>' \
GCODE_RELAY_SERVER_PUBLIC_URL=wss://relay.example.invalid/ws \
docker compose -f docker-compose.yml up -d --no-build
```

#### 独立 APNs Push Relay（隔离进程与持久化 SQLite 卷）

APNs `.p8` 密钥应仅授予独立 Push 容器，Layer 1 容器不接触密钥与设备 Token 数据库：

```sh
cd packages/relay-native
GCODE_PUSH_RELAY_APNS_KEY_ID='<apns-key-id>' \
GCODE_PUSH_RELAY_APNS_TEAM_ID='<apns-team-id>' \
GCODE_PUSH_RELAY_APNS_BUNDLE_ID='com.jimuqu.gcode' \
GCODE_PUSH_RELAY_APNS_P8="$(cat /etc/gcode-relay/AuthKey.p8)" \
docker compose -f docker-compose.push.yml up -d --build
```

也可通过只读 bind mount 挂载 `.p8` 文件并设置 `GCODE_PUSH_RELAY_APNS_P8_PATH=/run/secrets/apns_p8`（参见 [`docker-compose.push.yml`](./docker-compose.push.yml) 注释）。

#### 反向代理要点（Nginx / Caddy）

将公共 TLS 流量按路径转发到 loopback 端口，并**覆盖**（而非追加）`X-Forwarded-For` 为真实来源 IP：

- `/`（含 `/ws`）→ `127.0.0.1:8787`
- `/v1/push/*` → `127.0.0.1:8788`（或单端口 Combined 模式下的 `127.0.0.1:8787`）
- 启用 `GCODE_RELAY_SERVER_TRUST_PROXY=true`（及 `GCODE_PUSH_RELAY_TRUST_PROXY=true`）
- 将 `GCODE_RELAY_SERVER_MAX_RAW_SOCKETS_PER_IP` 调高至代理聚合并发上限（如 `4096`），因为该阈值按直连 TCP 对端 IP（即反代）计数。

---

### 3. Linux systemd（单二进制原生部署）

#### 一键安装二进制（自动校验 `SHA256SUMS.txt`）

```sh
curl -fsSL https://raw.githubusercontent.com/example/gcode/main/packages/relay-native/deploy/install.sh | sudo bash
```

可指定版本或安装目录：

```sh
./deploy/install.sh --version <version> --install-dir "$HOME/.local/bin"
```

#### 配置 systemd 服务

```sh
# 1. 创建非特权系统用户（Layer 1）
sudo useradd --system --home-dir /nonexistent --shell /usr/sbin/nologin gcode-relay
sudo install -d -m 0755 /etc/gcode-relay
sudo install -m 0640 -o root -g gcode-relay deploy/systemd/gcode-relay.env.example /etc/gcode-relay/gcode-relay.env
sudo cp deploy/systemd/gcode-relay.service /etc/systemd/system/gcode-relay.service

# 2. 编辑 /etc/gcode-relay/gcode-relay.env（设置 GCODE_RELAY_SERVER_PUBLIC_URL 等）
sudo systemctl daemon-reload
sudo systemctl enable --now gcode-relay
sudo systemctl status gcode-relay
```

如需同时运行隔离的 APNs Push Relay：

```sh
sudo useradd --system --home-dir /var/lib/gcode-push-relay --shell /usr/sbin/nologin gcode-push-relay
sudo install -m 0640 -o root -g gcode-push-relay /path/to/gcode-push-relay.env /etc/gcode-relay/gcode-push-relay.env
sudo install -m 0400 -o gcode-push-relay -g gcode-push-relay /path/to/AuthKey.p8 /etc/gcode-relay/AuthKey.p8
sudo cp deploy/systemd/gcode-push-relay.service /etc/systemd/system/gcode-push-relay.service
sudo systemctl daemon-reload
sudo systemctl enable --now gcode-push-relay
```

---

### 4. macOS（单二进制 + launchd）

```sh
# 安装 darwin-arm64 或 darwin-x86_64 静态二进制
./deploy/install.sh --install-dir /usr/local/bin

# 前台验证
gcode-relay --public-url wss://relay.example.invalid/ws

# 使用 launchd 常驻（系统级 LaunchDaemon）
sudo cp deploy/launchd/com.gcode.relay.plist /Library/LaunchDaemons/com.gcode.relay.plist
sudo chown root:wheel /Library/LaunchDaemons/com.gcode.relay.plist
sudo chmod 0644 /Library/LaunchDaemons/com.gcode.relay.plist
sudo launchctl bootstrap system /Library/LaunchDaemons/com.gcode.relay.plist
```

作为当前用户 LaunchAgent 运行时，复制到 `~/Library/LaunchAgents/com.gcode.relay.plist`，将日志路径改为当前用户可写目录，然后执行 `launchctl bootstrap "gui/$(id -u)" ~/Library/LaunchAgents/com.gcode.relay.plist`。

---

### 5. Windows（单二进制）

从 GitHub Releases 下载 `gcode-relay-native-v<version>-windows-x86_64.zip` 与 `SHA256SUMS.txt`：

```powershell
# 1. 校验 SHA-256
(Get-FileHash .\gcode-relay-native-v<version>-windows-x86_64.zip -Algorithm SHA256).Hash.ToLower()
Get-Content .\SHA256SUMS.txt | Select-String "windows-x86_64.zip"

# 2. 解压并启动 Layer 1 Relay
Expand-Archive .\gcode-relay-native-v<version>-windows-x86_64.zip -DestinationPath .\gcode-relay
.\gcode-relay\gcode-relay-native-v<version>-windows-x86_64\gcode-relay.exe --public-url wss://relay.example.invalid/ws

# 3. 可选：独立启动 APNs Push Relay
$env:GCODE_PUSH_RELAY_APNS_KEY_ID = "<apns-key-id>"
$env:GCODE_PUSH_RELAY_APNS_TEAM_ID = "<apns-team-id>"
$env:GCODE_PUSH_RELAY_APNS_BUNDLE_ID = "com.jimuqu.gcode"
$env:GCODE_PUSH_RELAY_APNS_P8_PATH = "C:\gcode\AuthKey.p8"
.\gcode-relay\gcode-relay-native-v<version>-windows-x86_64\gcode-push-relay.exe --host 127.0.0.1 --port 8788
```

---

## Combined Push 与多 App APNs

- **单端口 Combined 模式**：向 `gcode-relay` 提供任意非空 `GCODE_PUSH_RELAY_APNS_*` 环境变量时，会在同一 HTTP 监听器自动挂载 `/v1/push/*`（此时忽略 `GCODE_PUSH_RELAY_HOST`/`PORT`，缺必填 APNs 字段会直接拒绝启动）。生产环境仍推荐通过独立进程隔离 APNs 密钥。
- **多 App 推送**：使用 `GCODE_PUSH_RELAY_APNS_APPS_JSON` 配置最多 32 个附加应用，例如 `[{"bundleId":"com.jimuqu.gcode.beta"}]`（共享默认密钥）或提供独立 `keyId`/`teamId`/`p8Path`（或 `p8`），不可与主 `GCODE_PUSH_RELAY_APNS_BUNDLE_ID` 重复。
- **SQLite 单写约束**：同一个 `push-relay.sqlite` 文件只能由单个 Push 进程独占打开，请使用持久化卷而非临时目录。

---

## 本地开发、测试与基准压测

```sh
# 1. Rust 单元测试
cargo test --manifest-path packages/relay-native/Cargo.toml --workspace

# 2. 构建原生二进制与 Cloudflare Workers WASM
bun run --cwd packages/relay-native build

# 3. 黑盒契约测试（Native Layer 1 + Push + Workers WASM）
bunx vitest run --project @jimuqu/relay-native

# 4. 本地 Cloudflare Workers 联调与干跑构建
bun run --cwd packages/relay-native worker:dev
bun run --cwd packages/relay-native worker:build

# 5. 同环境 Head-to-Head 基准压测（Node.js vs Rust / WASM）
bun run --cwd packages/relay-native bench
```

完整架构、线协议对照表、31 项限额变量、安全不变量与 Release 门禁规范见 [`DOCUMENTATION.md`](./DOCUMENTATION.md)。
