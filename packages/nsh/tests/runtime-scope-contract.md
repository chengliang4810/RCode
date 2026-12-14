# 原生租约 / 操作归属者契约

## 线上格式与固定 API

Native 从 `connection.list` 与成功的 `connection.select` 返回 `{ connections, selected, runtimeScope: { hostID, lease } | null }`。租约是 Native 签发的权威；JS 绝不从 id、epoch、时间戳或 URL 推导它。`runtimeScopeFrom` 仅出于旧版只读兼容接受缺失/null，拒绝格式错误的非 null 值并冻结副本。非 null 快照作用域必须匹配其实际选择。

`bindRequest(scope)` 与 `bindRawRequest(scope)` 捕获一个冻结副本。两者都返回 `(path, method = 'GET', body?)`；每个带作用域的 GET 还包含 `expectedHost`。每个非 GET 都需要作用域，包括以 POST 实现的 RPC 读取。Raw 即使在 HTTP 错误时也为专用解析器保留 `{status, body}`。普通 `request` **仅** 是未绑定 GET 兼容；写入会在到达 Native 之前以 `scope_required` 失败。`native()` 不注入任何内容。Native 必须在 dispatch 之前与挂起之后检查 expectedHost；JS 工厂不会给陈旧调用者授予新凭证。

`app.runtimeScope` 包含已采用的作用域；`captureHostRequest()` 是新建**操作归属者**的工厂，不是每次 await 之后要再次调用的函数。捕获一个 sender 并将其传播到 compiler/materializer/helpers。绝不用当前工厂结果替换旧 continuation 的 sender。

`captureHostOperation()` 是小型页面归属者装配接口：它返回冻结的 `{ scope, generation, request, current }`。仅在确认前台快照之后构造它，将其指定为替换操作对象，并在每个操作入口捕获该对象。其 `current()` 检查已准入的 Host、origin、实际 authorizationID、JS generation、租约与前台/就绪状态；页面还必须额外检查自身生命周期/活动状态与 `assignedOperation === capturedOperation`。在就绪间隙期间创建的对象永久无效。即使 `current()` 变为 false，request 仍固定。这不会重新绑定任何先前创建的 Settings 事务/控制器。纯测试覆盖重复其旧租约的前台 fixture：旧操作仍因 generation 变化而保持无效，而新构造的操作变为 current。

此操作对象的 `request` 还会在 dispatch 之前与响应之后检查其捕获准入，退役时以 `host_operation_stale` 拒绝且不 dispatch。因此，即使 fixture 重复其旧租约，也不能仅因调用者忘记 Host generation 检查而让已退役页面操作写入。底层 sender 仍绑定其旧作用域；没有任何请求被重定向到替换 lane。页面处置/路由替换仍需要所属页面的 token/active 栅栏。

## 根生命周期与 Chat 恢复

原生 `setForeground(false)` 同步退役其租约。JS 根 `runtimeLifecycle()` 同时清除其采用的作用域/就绪状态、栅栏快照回复并退役操作权威。前台首先读取新的 `connection.list`；在该快照待处理期间，不启动任何全局 stream 或 Chat 需求。快照读取 ticket 会栅栏较早的回复。成功的 select 直接采用其返回快照，不丢弃它再做第二次 list。失败的 select 重新读取实际 Native 权威；它不能仅为了触发重连而创建租约或克隆旧连接。同租约 label/lastUsed 元数据刷新仅更新元数据列表，不重启传输。

**同 Host 前台不是实际的 Host 变更。** Chat 保留其消息 signal、已加载 window/cursor、行引用、草稿/引用/附件、UI 选择与已挂载 List 归属者。只有其操作 lane 被挂起。`chat.rebuildOperationLane()` 在根确认同一 Host 的前台快照之后显式创建新 lane。`resumeChatOperations()` 是根向已挂载挂起 Chat 扇出的 seam；现有根前台获取在快照采用后调用它。两者对已重建、已处置或实际切换 Host 的情况均返回 no-op。消息作用域 getter 与 lane revision 前进，重启现有 poll/stream 归属者而无需重新挂载 Chat/NavStack。经过验证的旧版快照可以重建只读 lane；它不能授权写入、Goal POST 或 ASR。

同 Host 前台还保留 `app.connection()` 对象身份；替换租约通过 `app.runtimeScope` 发布，而不是通过伪造的连接变更。显式凭证重连仍重新绑定其连接权威。持久 Tabs 必须观察已确认的运行时作用域以重建操作，而不是依赖 connection-id 或 connection-object 重新挂载。

每个异步 Chat 操作在入口捕获其 lane/sender，并传播到嵌套辅助程序。除 Host epoch/租约之外还检查 lane 身份，因此旧的 read/prepare/ACK/finally 不能变更已恢复 lane、清除其 flight、消费其草稿或使用其租约 dispatch。Goal 在挂起时取消 read/command 版本；单请求传输调用在准入时捕获显式重建的 lane。Materializer 取消排队工作并为每次准入读取捕获 sender。重建的操作 lane 获得新的租约/generation 限定作用域的历史/发送门。关闭旧门仅释放其历史 token；旧的在途发送 release 仍只释放其原始 token。它不能阻塞或解锁新门。未知写入保留现有持久 journal，绝不由根/lane 恢复重放。

实际选择/凭证重新绑定/Host 变更会永久退役旧 Chat 操作权威。挂起的 Chat 不能通过 A→B→A 或后续同 id 租约复活。由现有导航/Host 变更归属者决定显示内容；此模块不重新挂载 UI，也不将旧 Host 状态转移到不同 Host。

## 其他持久页面：显式操作重建，而非页面重新挂载

根/应用归属者可以观察已采用的 `app.runtimeScope`（或其现有 Host epoch/page 门），在**快照确认之后**替换每个页面的操作对象。保留页面的数据、选择、导航与 UI signal；仅替换其操作 lane。每个 lane 拥有其捕获 sender、active/current 栅栏与在途槽位。在指定替换之前退役该 lane。将该 sender 传递给所有子变更并 await continuation。先前捕获的回调在写入本地状态之前必须检查其原始 lane。无作用域的旧版 GET 成功不能证明持久变更归属者已被重建。ASR 与其他 Native 操作需要它们自己的显式作用域归属；`native()` 有意不能隐式修复它们。

根/导航集成顺序是精确的：

1. 在同一 Host 前台期间保持已挂载 `Route`、`NavStack`、`Chat`、List ref 与行投影器身份稳定。**不要**将其生命周期绑定到 `epoch()`；它也会因挂起而前进，而挂起是操作栅栏而非导航重置。
2. 后台时，退役每个页面的操作归属者及其回调/ticket。保留其渲染快照与本地选择。`app.runtimeScope === null` 从不表示所选 Host 已变更或其先前数据为空。不要在此间隙期间创建带作用域的变更归属者。
3. 前台时，等待 `loadConnections()` 采用实际 Native 快照。`runtimeLifecycle()` 已执行此操作，并为符合条件的 Chat 调用 `resumeChatOperations()`。如果 main 拥有额外的显式前台路径，只在 await 采用**之后**调用同一扇出；它是幂等的。不要在现有异步闭包上安装笼统的作用域变更 sender。
4. 将确认的 Host 身份/origin 与已挂载页面的身份比较。同 Host：仅从新的 `app.runtimeScope` 替换每个页面的操作对象，捕获一个 request 与一个不可变 lane token。实际 Host 变更：永久退役旧操作归属者，并让现有 Host 导航拥有新内容。A→B→A 不是前台恢复。
5. 向现有事件处理器发布新操作 token/就绪状态，而不重新挂载持久 Home Tab 或次级页面。每个用户操作在首次 await 之前捕获该操作对象。其 `current()` 必须检查该精确对象仍被指定、实际页面处于活动状态、快照已确认且 `sameRuntimeScope` 仍匹配。来自旧对象的回调不能调用新对象的 sender 或任何 `chat.revert`/`chat.historyBusy.set`/草稿 setter。
6. 具体到 `application.tsx`，构造函数 `pageScope()` 结果与构造函数 `request = captureHostRequest()` 不能自动成为前台恢复。稳定的 Chat UI 生命周期需要同 Host 显示门，而 transcript-history、speech/ASR、准入、元数据及其他 command/read 归属者需要显式可替换的操作门。在替换其回调**之前**取消旧 transcript-history 归属者：其迟到的 `onPending(false)` 绝不能释放新历史门。在确认作用域后使用保留的 UI 数据重建这些归属者；不要为了恢复归属而重新运行未知准入/变更。Context 的 `chat.messageScope` getter 提供重建后的作用域；不要保留旧值并当作仍为当前。

此任务未修改 application/业务页面或 Swift。它们的归属者在替换构造函数捕获的页面操作归属者时必须使用此 seam；整页/Chat/NavStack 重新挂载不是恢复机制。

### Voice 生命周期红色：具体集成位置

提供的生产引擎日志显示后台 `speech.stop/release` 完成，前台 `connection.list`/根目录/stream 成功，但没有第二次 `voiceRecognition.capabilities`。当前源码解释了永久门：`settings-controls.tsx` 在 `settingsLifetime` 中捕获 `generation = epoch()`；`settings-basics.tsx` 从该固定 `state.current` 推导 `voiceCurrent`，当其谓词为 false 时，其能力获取在调用 Native 之前返回。`settings-basics.tsx` 还别名 `state.request` 并在构造时捕获 `expectedHost`。`application.tsx` 的通用 `pageScope()` 单独冻结同一 epoch。

main/Settings 归属者需要在确认快照之后进行**显式仅操作**重建。保留 Settings Scroll、data/changes signal、编辑修订与 Voice 确认待处理 journal。使用 `captureHostOperation()` 替换 Settings 操作对象，并用该捕获对象准入每个 `perform/load/confirm`。确认在 PUT 之后的 GET 必须使用同一捕获对象的 sender；不要通过改变请求代理或更新旧回调读取的 epoch 变量来实现。稳定的确认归属者需要 lane 捕获/替换 seam 或保留状态重建，以保持其待处理确认/未知写入 journal；盲目处置它会丢失该 journal 且不等价。

旧 tester/捕获清理完成后，从替换对象的精确 `scope` 构建新的识别适配器，然后重新获取能力并恢复就绪状态。即使 fixture 重复相同租约字符串，这也是必需的，因为前台操作 generation 是新的。现有 `voiceTestVersion` 只能退役瞬态测试控制器/会话；它不得重新挂载 Settings 编辑器/Scroll 或重放 Save/未知写入。根 Host/路由显示门必须为同 Host 前台使用稳定已挂载身份，并具有单独的可替换操作门。此任务建立状态/工厂契约与纯栅栏；实际 Settings 集成与 main 归属者的单引擎重跑仍然必需，且不在此声明为通过。

## 纯证据与剩余验收

`runtime-scope.test.ts` 覆盖严格解析、不可变绑定、带作用域 GET、raw 响应、非 GET 拒绝与无隐式 Native 注入/重放。`runtime-scope-state.test.ts` 使用严格 Native fixture：未知操作抛错、非 GET 需要作用域、陈旧作用域被拒绝。它覆盖 A→B→A、前台快照排序、行/window/草稿身份保留、陈旧 flight/prepare/ACK、不自动重放未知写入、元数据、失败的 select、旧快照与旧版只读模式。

这些是 JS/状态契约测试，不是 Swift/setForeground、实际 Host、Relay、UIKit、ASR 或物理设备接受。原生校验与 application/业务操作归属者迁移需要其归属者提供单独证据。
