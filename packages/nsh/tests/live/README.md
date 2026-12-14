# 真实 Host 验收

```sh
node packages/nsh/tests/live/run.mjs
```

这个需显式启用的测试使用正在运行的 loopback GCode Host（默认 `127.0.0.1:57123`），并从 settings 读取现有已授权的桌面凭据到内存中。它会在当前 worktree 中使用已配置的 `openai/gpt-6.1-sol` 创建一个新的隔离会话。它不会改动现有会话、全局配置、密码或正在运行的服务。一次简短的真实模型回合会消耗 provider 用量。生成的 prompt 要求输出短文本并执行无害的 `printf NSH_LIVE_TOOL_OK` 工具调用，随后仅针对新会话执行原生 `/goal clear` 命令。

环境变量覆盖：`NSH_LIVE_ORIGIN`（仅限 loopback）、`NSH_LIVE_SETTINGS`（settings 路径）、`NSH_LIVE_PROVIDER`、`NSH_LIVE_MODEL`。绝不要把凭据放入参数或这些变量。不会保存任何凭据、模型配置、现有用户消息或原始工具结果。本地证据记录仅包含 origin/version/model/session ID、event/data 键形状、时间、内容长度、工具名称/状态以及请求计数。

同一批真实 HTTP 请求支撑 NSH state 模块的 `runtime.request` 边界；真实 Host SSE 使用 Swift 的 `{ key: 'chat', data: JSON.stringify(event) }` 形状转发。断言要求不依赖 history GET 的直接内容增长、原生工具成功、执行成功、空闲状态以及重新打开后文本一致。该测试不是 UIKit 或物理设备渲染测试，也不证明 Relay。命令断言预期 `/goal clear` 在这个新会话上因没有 goal 而以 HTTP 500 失败；它检查恰好发生一次 command POST、未发送重复 prompt，且失败的命令草稿仍然可用。

## 原生 state 接口

- `chat.messages()` 保持现有形状，现在会从原生 `session.text.*`、`session.reasoning.*`、`session.tool.*` 和 `session.step.*` 更新。`message.content` 保留有序的原生 part 身份以及按 kind 的序号。输出按 32ms 合并；token 事件不触发任何 history GET。
- `chat.retry()` 是当前原生重试载荷，或为 null。完成或恢复输出会将其清除。`busy()` 仍是实时执行的权威来源。
- `chat.executionError()` 即使尚无 assistant 行也会保留实时执行失败；它同样通过现有 `chat.error()` 暴露，并由下一次执行开始/成功清除，而不是由一次成功的空 GET 清除。
- `chat.streamState()` 为 `inactive | connecting | live | disconnected`。
- `await chat.loadCommands()` 从带作用域的原生目录刷新 `chat.commands()`。选择器条目使用这些行中的 `name` 和 `description`。
- `await chat.command(name, args)` 会把命令放入草稿并调用 send；`send()` 也能识别草稿中的 slash 命令。两者都会校验实时目录，然后向原生 `/command` POST `{ name, text, delivery, files? }`，绝不会再发一个 `/prompt`。未注册的命令（包括在被测 Host 上的 `/explore`）会连同错误留在草稿中，而不会变成普通 prompt。
- 原生命令响应为 204，且**不接受任何 caller id**。因此有歧义的命令响应会留在 `pendingSend()` 中，`retrySend()` 必须**不得**重发它。UI 应展示这种不确定性并让用户核对权威状态；它无法承诺 prompt 式的 exactly-once 重试。普通 prompt 保持其现有的稳定 message id 与对账机制。

History 对账仍会在初次打开、准入、终止回执、重连、显式重新加载和安全轮询时发生。在健康的 busy 流期间，4 秒一次的安全轮询只读取 status/inbox/forms/permissions，而不读取整页文本。迟到的 HTTP 结果无法覆盖在该读取开始之后收到的增量。隐藏或后台 chat 会停止流/轮询，并在回到前台激活时进行对账。
