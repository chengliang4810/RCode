# History 呈现的 flush 前接缝

`createChat(target, { beforeHistoryPresentationFlush(next) })` 是可选的，且仅处理数据。它在现有 history 写入方批次内部同步运行，且在该批次的 signal 写入**之前**。它接收投影后的最终事实，而不是行为依赖于延迟批量读取的 getter。回调异常不会中断采纳。没有监听器时，不会构造呈现事实/scope，也不会执行边界扫描。

完整的 footer 判定式为 `more || !!historyError || boundaryMissing || repairPending || hasGap`。`readError` 与 `resolved` 是相互独立的权威事实。只有 `authority === 'successful-history'` 才允许接纳新的终端 footprint。`presentation`（包括重试错误清除）、`failure` 和 `reset` 不得创建。即使独立的消息页成功，失败的会话边界读取也不能授予 successful-history。无关的状态失败不会抹掉成功的消息权威。

scope 包含 Native Host 身份、JS Host generation、已挂载的 Chat 所有者、history generation、target kind/id 以及 target 目录。UI 还必须检查其实际页面/生命周期门禁和实验开关。history generation/reset 会使测量票据和此前的持有失效。退役/dispose 不得调用已过期的 UI 所有者。同 Host 操作通道恢复会保留回调与已挂载所有者，但在下一次有效采纳时发布新的 Host/history generation。

已覆盖的写入方：主页面采纳；分阶段滑动尾部 gap 及最终采纳；已提交历史修复与失败；分阶段/已清除的 revert；已知/缺失/匿名已提交边界；较早的重试错误清除与失败；畸形/循环页面；带缺失边界的结构化流插入；联系人 reset。普通的同 ID token、输入和精确填充不会发布 footer 状态。`snapshotCommitted` 与 Context message observer 保持其独立的、消息提交之后的语义。

## 最小应用集成（此处未实现）

在 `createChat` 之前创建现有的 footer 辅助函数/signals。在回调中，把提供的 scope 与完整事实喂给该辅助函数，仅在该确切来源上使用 successful-history 权威，然后同步设置 footprint signal。不要在创建回调中访问尚未赋值的 `chat`。自然高度/ref 票据、List offset 采样、生命周期 reset 和开关仍由 UI 所有者负责。该回调中不应出现 `await`、ViewRef、测量请求、滚动命令、inset 或 offset 写入。

`history-presentation.test.ts` 使用真实的 `createChat` 以及依赖追踪的 signal/批量观察者；每次可见 flush 必须同时包含最终事实与对应的 UI footprint/rows。其数值 footprint 是合成的单元测试标记，不是生产高度。这些纯逻辑测试不验证 NSH 引擎批处理、UIKit 发布、真实 Host 53pt 位移或生产开关。生产实验仍由 main 所有者决定是否测量。
