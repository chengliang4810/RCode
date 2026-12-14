# realtime-io JVM 测试

针对 Agent 4 Android 桥接层（`Terminal*`、`NativeTerminal*`、`RemoteDesktop*`、`VoiceRecognition*`）的纯逻辑检查。需要 JDK 和 Android 平台 `android.jar`；不需要设备、模拟器、Gradle 或网络。

```sh
sh packages/nsh/android/tests/realtime-io/run.sh
# ANDROID_JAR=/path/to/android-35/android.jar sh ... when the SDK lives elsewhere
```

| 测试 | 覆盖范围 |
| --- | --- |
| `TerminalProtocolTest` | loopback URL 准入，整数/标识符/目录/大小校验，v2 控制帧编码，规范化 chrome JSON |
| `TerminalCatalogStoreTest` | 元数据 journal 默认值、严格 schema 校验、remember/forget/contains、目录边界 |
| `TerminalStreamInboxTest` | 有界消息/字节队列、打开顺序、失败与结束的区分、接收截止时间 |
| `TerminalTransportTest` | `x-gcode-file-exists` 优先、404 回退、text/plain + UTF-8 准入、有界读取、固定失败码 |
| `VoiceRecognitionPayloadTest` | WAV 容器、RIFF chunk 遍历、转写文本长度限制、已保存设置的权威性、请求准入 |
| `RemoteDesktopInputTest` | 指针/滚轮钳制、文本与按键白名单、拒绝未知输入 |
| `RemoteDesktopTransportTest` | Relay/WS 错误码投影（`authentication_required`/`disabled`/`occupied`/`unsupported`）、`RemoteDesktopInbox` 已知失败保留、4001 关闭投影 |

`stub/com/longbridge/nsh` 保存了本地未构建发行版时使用的 `nsh.aar` API 的仅编译签名；它永远不会被打包。

`bash packages/nsh/android/tests/realtime-io/run-relay-cancellation.sh` 使用 Bun 和现有的 loopback Relay fixture。它验证取消进行中的响应会唤醒 JVM 等待方、向 fixture 投递一次 `StreamAbort`，并为另一个 HTTP 请求保留共享载体。

此处未覆盖（因为需要 AAR/设备）：`WebView` 文档准入、`AudioRecord` 权限与采集、`BitmapFactory` 帧解码、`ConnectivityManager` 可达性以及所有 Host 交互。
