# 原生 Relay 互操作回归

在仓库根目录执行：

```sh
bunx --package vitest@4.1.11 vitest run --config packages/nsh/vitest.config.ts packages/nsh/relay-native.test.ts
```

该测试要求 macOS、`xcrun swiftc` 以及 PATH 上的 Bun。其他环境会显示一个显式跳过的套件，其名称中包含缺失的平台/工具链。一旦这些工具可用，编译与运行时失败即为测试失败。不涉及 NSH、模拟器、外部 Relay、凭证或额外依赖。

Vitest 以 Swift 5 模式将生产 `ios/RelayTunnel.swift` 与 `Runner.swift` 一起编译，在随机端口启动 loopback Bun fixture，并运行六个场景：

- 八个并发的 300 KB 请求共享一个通道，跨越 64 KiB 帧预算，并收到交错的、字节完全一致且响应体互不相同的响应。
- SSE 头部先于数据；chunk 在 UTF-8 内部拆分并保留精确字节。
- 1 MiB 媒体范围通过原生 Swift 与 Android 传输保留其字节偏移、总大小、ETag 与字节。
- 取消活动 SSE 会送达 `StreamAbort`；另一个请求与共享连接继续存活。同步等待实际数据，而非启动 sleep。
- 在**全新**计数器上重放的密文与损坏的 GCM tag 均会失败关闭。下一个请求建立全新的加密会话。
- HTTP bearer 保持在加密请求头内。缺失 bearer 返回 401；外层 WebSocket 只接受公开的 v/role/serverId 路由元数据。

该 fixture 导入现有 JS Host 的 `e2ee.js` 与 `tunnel-codec.js`；它不重新实现加密、密钥派生、帧编码或计数器校验。其 HTTP 路由与 bearer 比较是测试 fixture，不是生产 Host 授权门。这些测试证明 macOS 上的原生/JS 线上互操作，而非 iOS 网络、部署路由或生产配对权限。

每个 runner 有 10 秒进程期限；编译 45 秒，fixture 启动 5 秒。所有路径均从测试位置派生，生成的二进制位于 `os.tmpdir()` 任务目录中，teardown 会终止 fixture 并在失败后仍删除该目录。仓库中不生成文件，不持久化任何密钥或凭证。
