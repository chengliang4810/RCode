# 联系人附件：冻结的消费方接口

Host 协议权威仍为 `packages/web/server/lib/assistants/DOCUMENTATION.md` 的 § 联系人上传回执与退役 HTTP 契约。本所有者不修改任何 Host 实现或资源/Observer 代码。

## 生产接口

- `state.captureAttachment(pageOperation)` 会捕获确切的 page 对象、运行时 lane、不可变 target、权威联系人 generation、文本/引用编辑 revision 以及完整的本地草稿 revision。缓存种子或未知 generation 无法授权选择器。`prepare()` 会等待现有持久草稿所有者的 `checkpoint()` 并重新检查每一道栅栏；它返回 `contactGeneration`、临时的 `draftIdentity`、稳定的 `draftRevision` 以及不透明的 `pageOperation` 元数据。
- `adopt(raw)` 在单次 append 之前校验描述符 generation 以及所有原始栅栏。文本/引用/附件编辑、reset、scope 变化或页面 A-B-A 都会拒绝该结果。`commit()` 会等待原始持久附件写入完成后，才允许原生元数据被确认。`recover(raw, savedRevision)` 仅在显式冷启动 GET 对账之后使用；它要求相同的 checkpoint，或者确认一个已持久化的完全相同描述符而不重复 append。
- `attachment-pick` 在 ACK 丢失期间保留原始 adopter。再次按下现有的 Attach 按钮会触发 GET 对账，而不是再开一个选择器或重复 PUT。被拒绝/过期的结果会走精确退役。原始已接受的草稿可以在 lease 退役后完成一次本地精确 ACK；它不会发送任何 Host 请求。
- `runtime.pickAttachment` 接收 `kind`、`assistantID`、`requestId`、`expectedHost` 以及上述捕获的上下文。在回执探测/呈现之前，原生 GET generation 必须与捕获的 JS 值一致。新的 PUT 始终携带标记与捕获的 generation。即使是 201，在采纳前也要求一次精确的回执 GET。
- `runtime.pendingAttachments` 接收 `expectedHost`、`assistantID` 以及捕获的草稿上下文。它只列出完全匹配连接/assistant/哈希草稿的回执，最多 64 条，包含 `requestId`、`uploadID`、`generation`、`draftRevision` 和 `phase`。仍存活但属于旧的原生所有者会被标记为 `retiring` 并带有 `cleanupHost`；新的 JS 页面只能使用该原始 scope 将其退役，绝不能继承它的 adopter。
- `runtime.reconcileAttachment({requestId, expectedHost})` 只执行精确 GET。返回 null 表示未决的 not_found/inflight，而不是取消 ACK。恢复的原生操作不具备 PUT 能力。它们的 GET/DELETE 仅使用原始的 Keychain 连接/传输/授权/记录版本身份。
- `runtime.cancelAttachment({requestId, expectedHost, assistantID})` 等待精确 DELETE 并校验完整的退役信封。清理失败会保持可见/可重试。`runtime.acknowledgeAttachment` 会在 adopter 的持久写入之后比对精确描述符，并且只释放该操作的元数据。所有 handler 和 NSH capability 条目均已在生产环境安装。

## 冷恢复本地 ACK 生命周期（oracle P2）

一次成功的冷启动已提交 GET 现在只保留其精确的本地确认闭包，存放于 `AttachmentBridge` 中，以原始 request ID 和捕获的 scope 为键。`acknowledgePick` 消费该所有者，而不是通过 `admit(expectedHost)` 重建一个操作。该闭包会检查原始连接/传输/授权/记录版本以及精确描述符，然后执行 request/upload-CAS 元数据移除。在已接受草稿完成持久写入后，它不再要求 lease 仍然有效。未知/inflight/not_found 结果不会创建该所有者；也不会通过它保留任何 GET 或 PUT 能力。显式退役会吊销本地 ACK 所有者。

存储移除失败会保留该所有者与 journal 以便精确重试。实际的原始授权被吊销或记录版本变化仍会在不产生网络流量、不删除元数据的前提下拒绝本地 ACK。迟到的清理无法抹掉另一个复用了同一 request ID 的上传。公开的桥接契约与 journal schema 均未改动。

`cold-ack.swift` 运行真实的生产 Bridge 以及抽取出的生产 Runtime 方法和原始授权查找：冷启动已提交 GET → 延迟的持久草稿写入 → 后台/新的 Host lease → 本地 ACK。它还覆盖失败的清理/重试、吊销/记录变化、外部描述符、替换元数据、未知非 ACK 以及新的同联系人选择器。配套的 `attachment-pick.test.ts` 回归测试执行生产 pending-cleanup 队列，并验证旧 scope 的 ACK 会在新的 Attach 读取 journal 之前排空，且不会重复 PUT 或重复采纳。

## 设备 journal 与失败状态

`AttachmentReceiptJournal.swift` 使用 NSH 现有的设备 `storageDirectory` 接口和原子元数据写入。记录 schema 为版本 1，上限为 64 条回执 / 256 KiB。必填字段包括 `requestID`、`uploadID`、`assistantID`、`connectionID`、`transportID`、`authorizationID`、`connectionVersion`、`generation`、`draftID`（原始持久键的 SHA-256）、`draftRevision`、`pageOperation`、`phase` 与 `descriptor`（null 或一个类型化的精确 Host 描述符）。phase 取值为 `prepared`、`unknown`、`retiring`、`retired`。凭据、URL、原始字节、用户路径、消息文本和闭包永远不会被序列化。

prepared 记录必须在呈现之前持久化。unknown 记录必须在 PUT 之前持久化；若此阶段失败，则发送零次 PUT。实际发生了 dispatch 但随后 ACK 丢失或存储失败，则保持 unknown。描述符持久化先于采纳。精确退役会在 DELETE 之前持久化其不可逆的本地栅栏；经校验的 Host ACK 才允许精确的本地移除。移除失败会重试，绝不会当作成功的空 journal。每次 update/remove 都会比对 requestID 加上 uploadID；迟到的回调无法复活旧元数据，也无法抹掉一个替代操作。

原始授权或连接记录版本缺失/被吊销/发生变化时，返回 `attachment_original_authorization_unavailable`，且不产生任何恢复网络流量。如果原始连接恢复，该记录仍保持 pending 以便显式重试；任何任意的当前 Host、新 lease 或替换凭据都不能上传它。journal 不可读/损坏时返回 `attachment_receipt_storage_failed`；任何失败都不会被归一化为空目录。容量已满时会拒绝新所有者而不做驱逐。零 dispatch 的错误与 `attachment_upload_unknown` 严格区分。现有的 Chat/全局错误界面会在所有已发布的 locale 中提供已翻译的重试指引。

原始 Photos/provider 文件、会话临时文件以及共享对象永远不会被删除。退役会禁止新的准入，且绝不报告物理删除。相同哈希但不同 uploadID 仍属于彼此独立的归属。

## 校验与剩余验收边界

```sh
bunx vitest run --config packages/nsh/vitest.config.ts packages/nsh/attachment-upload-swift.test.ts packages/nsh/attachment-pick.test.ts packages/nsh/attachments.test.ts packages/nsh/state.test.ts --testTimeout=15000
bunx tsc --noEmit -p packages/nsh/tsconfig.json
```

Swift fixture 执行生产策略、journal、抽取出的真实 Runtime 附件方法以及生产 ConnectionStore 的精确查找，并注入 send/current/storage 和临时原始文件。它们在没有活动闭包的情况下重建 journal/runtime，覆盖 ACK 丢失仅 GET、选择器之前/PUT 期间/commit 之后的 reset、commit 前退役、dispatch 前/后的持久化失败、清理重试、授权/记录变化、迟到的精确清理、同哈希隔离、noReplay 以及 64 所有者上限。生产选择器委托在带有延迟的 UIKit 替身下运行。真实 state 测试覆盖规范 generation 未知、文本 ABA、精确 page-operation 与 Host A-B-A、单次 append、持久恢复以及通过真实选择器重试入口的 storage-before-ACK。已安装 NSH 检查、tsc、iOS SDK 类型检查以及完整的 Swift 编译/链接属于独立的构建检查，而非设备证据。

Main 负责真实的 UIKit/Photos 以及独立的 oracle。这些测试不使用任何真实 Host、socket、模型、设备、Git 操作或依赖变更。15 秒的 runner 超时用于覆盖共享构建机器上冷启动 TypeScript 模块导入的耗时；没有放宽任何操作计数、CAS、协议或生命周期断言。

需要资源所有者处理的已知冻结接口冲突：按当前实现，`ios/ResourceBridge.swift` 的 ContactAttachmentResource 描述符白名单不接受 `generation`，而 `resources-request.ts` 会转发类型化的规范描述符。本所有者保留 generation 并让该冻结源保持原样。因此，在资源所有者解决这一确切边界之前，新的联系人附件预览不会被接受；不得通过静默丢弃描述符元数据来掩盖该问题。
