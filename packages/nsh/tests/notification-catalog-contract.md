# 根通知目录回执

`app.notificationCatalog()` 是只读的当前权威状态：`{ scope, refreshGeneration, complete, domains, error, sessionIssues? }`。可选的 `sessionIssues` 包含用于本地展示的、规范化后的失败/待定目录身份，它不是第二个写入方，也不是通知权威。其 scope 捕获 Host id、JS generation、真实的可选 `authorizationID` 以及 Native runtime lease。domains 为 projects/sessions/bots/tasks，各自取 `unknown | pending | complete | failed`。只有现有的根 `refresh()` 写入方可以发布它们的成功回执。`online`、`loading`、先前非空的数组以及被捕获的 refresh promise 都不能授予完整性。

`awaitNotificationCatalogReady(scope, current): Promise<void>` 接受通知根的 `{hostID,generation}` scope（或 null）。它校验实际捕获的 lease/authorization，加入现有刷新 flight，或在不存在成功的当前回执时通过同一根 `refresh()` 进行**一次**尝试。它不拥有 HTTP 读取器、定时器、轮询通道或隐藏的重试循环。await 之后，它复核调用方/当前 scope、refresh generation、全部四个 domain、当前权威数组引用以及不存在 dirty catalog tip。它会拒绝 `notification_catalog_stale`、`notification_catalog_unsupported` 或 `notification_catalog_incomplete`；绝不会返回形状虚假的成功。失败后，显式的后续调用会通过同一根写入方重试。

成功的空数组是有效的。畸形/部分 projects、待定/失败的 session-index 同步、畸形/部分 assistants 以及 schedule 中失败的 project ID 都不能产生完整回执。Sessions 通过 `session-catalog` 按目录采纳展示数据：确认完整的目录可以替换或清空；失败/待定/未证实的目录保留先前行，其中失败索引的已保存行只能作为冷启动展示种子。全局不完整标记或无法解释的已完成/总数缺口不能授权空替换。这种部分展示返回时不会抛出一个整根加载错误，但 sessions domain 保持 failed/unknown，且完整回执仍为 false。Schedules 保留现有的按 project 部分采纳：成功的 project 可以更新，而失败的 project 保留先前行，tasks domain 整体保持 failed。其他失败的 domain 保留先前的数据。任何 catalog tip 都会立即使其 domain 失效；在 refresh 期间到达的 tip 会使该次读取无法恢复为 complete。旧的 Host/authorization/lease/refresh generation 不能发布新回执。不同页面写入任何 catalog 数组都无法借用根的旧回执：引用不匹配会暴露 `complete:false`，直到根权威再次确认。

至少一个已完成的 domain 可以确立可达性（`online`），但不能确立目录完整性。Projects 通过现有根读取器与页面读取器暴露本地提示和显式重试。通知恢复只把确切的 `notification_catalog_incomplete` 失败归类为 `waitingReady`，同时保持成功的 settings 读取为 ready；其他读取失败仍视为错误。在就绪之前不存在 peek/claim。现有的 live 准入 pending map 会在不误报 settings 失败的情况下保留事件；显式的根恢复会在启动恢复之前重试该 map，同时保持去重以及 Host/authorization/generation 栅栏。

Session-index 数据仍为端点提供的有限根摘要；`complete` 并不意味着已抓取全部历史会话/transcript。根通知解析已对缺失的子项/会话使用一次精确的元数据读取，并拒绝重复身份。未添加额外的 history/index 分页。Bot 与全局 schedule 目录都是整体快照集合；跨 project 的重复 task ID 会保留在集合中，由 resolver 在 project 校验之前拒绝。

`Connection.authorizationID` 现在保留真实的可选 Native 快照字段。同 Host 前台仅在该 authorization 未变化时才保留 connection/UI 身份。真实的 authorization 变化即新的权威，即使 Host id 或畸形 fixture 的 lease 恰好重复。任何内容都不会从 epoch、lease、editor version 或 id 推导 authorization。

## 最小 main 应用 props

使用现有通知根和现有已解析的 runtime observer。添加以下 props（现有的 resolve/open 保持不变）：

```ts
captureRequest: captureHostRequest,
authorizationID: nativeNotificationAuthorization,
catalogReady: current =>
  awaitNotificationCatalogReady(nativeNotificationScope(), current),
catalog: (_target, current) => {
  if (!current() || !app.notificationCatalog().complete)
    throw new Error('notification_catalog_incomplete');
  return [
    ...app.bots().map(bot => ({
      target: { kind: 'assistant' as const, id: text(bot.id) },
    })),
    ...app.tasks().map(item => ({
      target: { kind: 'schedule' as const, id: text(record(item.task).id) },
      projectID: text(item.projectId),
    })),
  ];
},
```

移除遗留的 `settingsRead` prop。不要按来源 project 预过滤 catalog 条目。在现有的根权威/生命周期 effect 中，观察已发布的回执并在完整权威发布时调用 `notifications.recover()`；不要创建另一个 runtime observer 或 stream。根已经会重试 settings/Basic/reconnect 与回执恢复，而 await 接缝通过根 refresh 对 catalog 访问去重。页面操作恢复契约是独立的：同 Host 前台不得仅为获得新 sender 而重新挂载 Chat 或常驻 Settings/Tab UI。

## 证据边界

`notification-catalog-state.test.ts` 使用严格的 Native fixture 执行真实的根 refresh 写入方，包括成功空、并发 await、各 domain 失败、部分 schedules、畸形快照、读取期间到达的 tip、重试、page/Host/authorization/lease/refresh 栅栏以及数组写入方所有权。它不执行任何引擎/Host/网络/设备操作。应用 props、Native 通知/授权处理以及 Voice 引擎生命周期由其他所有者负责，并需要各自的集成证据。
