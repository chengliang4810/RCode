# 队列 / Goal 恢复证据

## 归属与变更

`state.ts` 仍然是原生会话收件箱变更与持久化 `queueEdit` 转移的唯一归属者。`chat-queue.tsx` 调用该归属者；Goal 继续使用原生命令/RPC 归属者，而不是 prompt 或第二个队列。本次变更未修改任何存储格式、传输 API、输入处理器、UI 布局或共享 Web 行为。

此前编辑重试会在检查先前的 DELETE 是否成功之前重复 DELETE。因此，一次已提交但响应丢失的取消操作会变成持续的 404 循环。修复前，`state.test.ts` 中的回归在第二次 `editInbox('q')` 处失败（`expected false to be true`）。

现在重试会首先使用现有的精确消息与收件箱对账：

| 权威来源 | 结果 |
| --- | --- |
| 精确消息不存在；收件箱条目不存在 | 持久清除转移标记；保留文本/文件；不发送新的 DELETE 或 prompt |
| 精确消息存在 | 视为已消费；绝不重发已消费的输入；保留后续用户编辑 |
| 任一读取失败 | 保持恢复未解决并阻止发送；不得推断为空成功 |
| 精确消息不存在；同一条目仍待处理 | 在再次 DELETE 之前冲刷恢复记录；然后再次对账 |
| 捕获的运行时租约在读取/写入期间退役 | 拒绝旧的完成结果；不得将其采纳到新租约中 |

Web 对照特指 `packages/ui/src/sync/session-inbox-edit.ts` 与 `session-prompt-api.ts` 中的原生收件箱路径，而不是 GCode 自有的独立服务器/本地消息队列。`QueuedMessageChips.tsx` 还包含额外的收件箱转移（包括将消息重新引导回队列）；本批次不声称覆盖这些未经测试/原生缺失的操作，也不声称完全功能对等。

## 已执行的验证

```sh
NSH_BIN=/path/to/nsh/bin/nsh bunx vitest run \
  --config packages/nsh/vitest.config.ts \
  packages/nsh/state.test.ts \
  packages/nsh/chat-goal-state.test.ts \
  packages/nsh/chat-goal-model.test.ts \
  packages/nsh/queue-goal-recovery.test.ts \
  packages/nsh/chat-queue.test.ts \
  packages/nsh/chat-queue-presentation.test.ts \
  --testTimeout 20000
```

2026-11-08 结果：**6 个文件 / 170 个测试通过**，本次运行无跳过测试。20 秒的 Vitest 超时用于容纳冷模块转换；它不是 UI 响应性或帧时间预算。首次隔离的红色运行触发了默认的 5 秒超时；后续运行才到达实际失败的布尔断言。

- 生产状态：丢失的取消 ACK、带/不带后续编辑的已提升输入、精确消息/收件箱失败、仍待处理的重试、持久化写入失败、已退役租约，以及冷模块/Storage 恢复。
- 真实 NSH 无头引擎中的生产 App：在已有 Goal 旁放置三个收件箱条目；编辑/取消失败/重试并保留附件；重试前后均为 `delete=1`；显式发送产生 `prompt=1` 且恰好一行替换队列行。Prompt 线上格式按现有 `sessionFiles` 契约检查（`uri`/`name`，而非仅草稿的 MIME 字段）。
- 独立 App 交互：Goal 暂停/恢复/清除，重新引导一个条目，另一次移除先失败后重试；无关草稿和幸存条目保持完好；回执为 `delete=0 remove=2 steer=1 prompt=0`。
- 隔离 Host 通过严格 base fixture 验证捕获的运行时作用域，并拒绝意外的方法/路由。它不执行任何 fetch、模型、语音、Git 或用户目录写入。生成的每次运行驱动由各自的归属辅助程序删除。
- 使用包内现有 tsconfig 对生产 `state.ts` 及其传递导入进行聚焦 TypeScript 检查，已通过。此时完整的 `nsh:check` 在并发编辑的 `chat-changes.tsx` 中失败：`Clipboard.writeText` 上的 TS2339，以及其拒绝参数上的 TS7006。为获得绿色检查并未改动该表面。
- `bun run dead-code` 已完成；报告已检查：132 个未使用文件、795 个未使用导出、613 个未使用导出类型、已使用命名空间中的 12 个导出类型，以及 6 个重复导出组。两个新增恢复 fixture 文件均未被报告为未使用。未移除任何无关条目；这些仓库级发现不构成清洁代码或运行时通过。

## 无头批次未接受的内容

这是 C/F 与生产 App 的**无头**证据，不是 UIKit/Safari/物理设备证据。没有完整的 iOS 构建/安装，没有模拟器访问，没有真实 Host 队列或付费生成。同 Host/主题/视口帧比较、键盘/IME、重新入队、拖拽排序、实际进程终止、真实消费以及重连/Relay 仍未接受。带有后续编辑的已消费条目仍会阻塞，等待显式解决；本测试不证明该情形有完整的 UI 恢复出口。性能护栏通过并不等于已测量输入延迟。因此 C16/F19 与全部 73 个矩阵行仍不完整。

## 后续：完整 UIKit / 真实 Safari、隔离 HTTP 权威

2026-11-08：`PROJECTS-SESSION-ACCEPTANCE.md` 中的批次 P 补充（而非追溯扩大）上述无头结果。完整生产构建 `2026-11-08T01-33-19-349Z-78eaed1d` 使用了 53 个冻结 Swift 输入、生产 RuntimeBridge 与常规连接 UI、全部 App UI/资源/GUI 预览/品牌，且无业务源码覆盖。构建退出码 0，`FeedbackLayoutBridge.swift` 中存在既有 MainActor 警告。安装哈希与记录的可执行文件及字节码哈希一致。独立模拟器未与并行 SDK 调查共用。未涉及物理设备、模型运行器、付费生成或真实用户项目。

证据保留在 本地证据记录 下：

| 证据 | 实际观察 |
| --- | --- |
| `native-final-baseline.json`、`safari-final-baseline.json` | 同一 loopback Host、目录、三个收件箱身份、Goal、选中的 Fixture Model、深色主题与 402×874 设备屏幕 |
| `native-final-lost-ack.json`、`native-final-recovered.json` | 真实触摸编辑 → 已提交 DELETE/503 → 显式恢复；`editDelete=1`、`prompt=0`，文本与 `queued.txt` 保留 |
| `native-final-requeued.json`、`safari-final-requeued.json` | 每个平台各一次成功的手动重新准入，两个无关原始条目与活动 Goal 保留；`editDelete=1`、`prompt=1`，一行替换 |
| `native-goal-{paused,resumed,cleared}.json`、Safari 对应文件 | 实际面板/行控件改变权威 Goal；清除后无关队列条目保持完好 |
| `native-remove-{failed,retried}.json`、Safari 对应文件 | 首次移除 503 保留条目，第二次成功；`removeDelete=2`，独立 `steer=1` |
| `native-final-process-reopen.json` | 实际进程终止/启动与常规项目/会话导航；同一队列，`prompt=1`，无额外 DELETE |
| `verification-summary.json` | 针对捕获的 AX/审计的断言：上述两个平台流程均通过；真实运行器、内容视口一致与像素对齐标志仍为 false |
| `build-install-verification.json` | 已安装可执行文件/字节码与冻结构建一致；状态、草稿及所有队列/Goal 源码哈希与当前文件一致 |

按捕获 basename 引用的截图保留在已批准的 OS 临时证据目录中，并已对基线、失败与恢复状态进行目视检查。原始 `native-baseline` / `safari-baseline` 文件**不是**最终配对：它们包含不完整的 fixture 路由/目录。

### Fixture 修正与真实差异

- 添加了有效的权限/语音读取、原始会话响应与 provider 目录 `partial:false`。目录解析器要求该标志。修正前，Safari 没有选中模型；这些帧不是已接受的同状态证据。
- GCode 自有队列能力 **501** 是仅原生收件箱 Host 的现有 Web 切换契约。`capability:false` 是阻塞状态，不是旧版模式。初始禁用的操作是 fixture 缺陷，而非已证实的产品故障。
- 初始合成的 `attachment://` URI 不是 Web 恢复构建器支持的持久 URL。最终重复流程在两个平台上使用相同的有效 `file:///isolated/queue-goal/queued.txt` 引用。此 fixture 中没有实际文件读取。
- 原生在新 prompt 中保留 URI/名称。Web 有意将非图片 `.txt` 编译为现有的合成 Host 路径提醒与诊断选择元数据（`packages/ui/src/lib/opencode/client.ts`、`promptFilePart`）。其最初的拒绝是 fixture 期望过严，而非文件丢失的证据。最终 HTTP 验证接受任一精确生产表示，并拒绝任意 prompt/选择写入。成功的 Web 线上数据包含精确原始路径。这**并不**证明真实运行器消费等价。
- Safari 还会尝试辅助的 `message-sent` 路由，fixture 以 405 拒绝。其最终 `blocked=1` 即为该路由；prompt 本身成功一次。没有为了隐藏重复而计入任何后续成功的 prompt。
- 原生显示附件数量/名称与显式未知状态恢复。Safari 在捕获的紧凑视图中不显示相同的文件名/恢复控件；它保留草稿并编译其引用。这些是已记录的交互差异，不是像素或恢复 UX 对等接受。
- 两者共享 402×874 **屏幕**，而非相同的可用内容视口：Safari 存在浏览器 chrome。原始队列行/操作几何与排版不同；不要减去绝对 Y 坐标就称之为布局回归或通过。

### 仍未关闭

并行 Changes 工作之后，当前完整包 `nsh:check` 再次通过，未编辑该归属者的代码。然而源码复检发现 `FeedbackLayoutBridge.swift`、`ResourceBridge.swift`、`SheetPresentation.swift`、`error-notice.tsx`、`chat-changes.tsx`、`transcript-tools.tsx` 和 `transcript-tools-model.ts` 存在后续漂移。这是一次冻结的全 App 运行，**不是**对最新完整 App 或当前 Sheet 实现的接受。Web 生产 dist 已提供并记录其 HTML 哈希；本次后续未重新构建，因此其当前源码等价性未建立。

最终焦点点击未建立可见软键盘。完整键盘/IME、内容视口一致比较、当前构建叠加层、取消前已消费恢复、重新引导回队列、拖拽排序、Relay/物理设备及其他 Projects/Session 入口仍未接受。`realRunner:false` 是明确的证据边界，不是已完成的队列消费测试。全部 73 个矩阵行仍不完整。`cleanup-verification.json` 确认自有端口已关闭、专用模拟器已关闭（未删除）、证据保留，且并行模拟器保持启动。此前的 170 测试套件未为本次 fixture/文档后续重新运行；当前完整包类型检查与运行时/审计断言是新的验证。

## 批次 Q：共同冻结源码、独立 Web 与实际键盘

两个平台均从同一 6419 输入快照重建。完整 UIKit 构建 `2026-11-08T02-24-31-769Z-ec7076cf` 成功，使用 53 个 Swift 输入且无业务覆盖。已安装可执行文件与字节码哈希一致；暂存 app 输入与冻结清单一致。最终 Web CSS 为 457818 字节，包含生成的工具类，而非此前不完整的 PostCSS 输出。已检查所提供最终静态哈希。

从 `/` 安装的 Web app 在会话导航期间保持独立，402×812 根/视觉视口、比例 1。从 `mobile.html` 安装未保持导航无 chrome，不是比较基线。只读 LLDB 测得 UIKit 窗口/根 402×874，安全区 top62/bottom34：顶部排除后的画布为 402×812，但完全安全内容为 402×778。这消除了浏览器 chrome 的不确定性，但不消除剩余布局/安全区差异。未应用任何视口/布局覆盖。最终同状态基线检查完整收件箱数组与 Goal 相等性。

`q-native-*` / `q-web-*` 保留以下实际交互：

- 已提交 DELETE/503、保留草稿，然后每个平台恰好一次重新准入；原生在其真实键盘可见时发送，Web 在关闭键盘后发送。
- 真实系统拼音按键：`n` → 中文候选 `你` → 删除回原始内容。记录的组合/候选值与键盘按键证明的不只是焦点；组合期间未发送 prompt。未使用听写/模型请求。
- 通过各平台实际控件进行 Goal 暂停/恢复。
- 共享 Projects 菜单顺序，以及原生编辑图标草稿 → 脏关闭确认 → 取消留在编辑器 → 丢弃后返回且未保存。

恢复后的 Web 焦点最初将发送按钮与 OS 输入附件 Done 按钮置于相交的 AX 帧中，并将聊天头部滚出视图。原生保持其头部/发送可见。后续就绪状态的 Web 输入 `你` 将 composer 移到附件上方，因此这是**特定阶段的证据，需要复现**，不是 Web 发送总会被遮挡的声明。fixture 中缺少 `/api/info`；添加其只读版本响应后消除了虚假初始化错误。较早的失败/恢复输入证据保留该限制；就绪状态基线/键盘证据是独立的。临时最终字符探测已移除，未发送。

验证：`python3 本地证据记录` 写入 `q-verification-summary.json`，断言冻结源码与安装哈希、当前提供的资产、共同画布尺寸、同状态收件箱/Goal、真实键盘/候选变化、各一次 DELETE/一次 prompt、菜单/脏取消，以及 73 个不完整行。它还记录实时源码漂移（包括并行实现工作与本批次的验收文档），但不回滚。`q-native-viewport.json` 是实际原生测量；原生捕获的 `viewportEvidence` 仅属于 Web 观察者。

未接受：完整 UI 对等、真实运行器消费、所有恢复分支、此新构建上的 Goal 失败/清除/引导/删除分支、所有 Projects 编辑器分支、物理设备/Relay、连续键盘动画、多行、选择/撤销/外接键盘与输入延迟预算。先前的 170 个无头测试未重新运行或重新计为 Q 证据。完整批次细节与下一批行在 `PROJECTS-SESSION-ACCEPTANCE.md` 批次 Q。

清理已在 `q-cleanup.json` 中验证：自有 HTTP/辅助端口关闭、专用模拟器关闭、并行模拟器未动。`q-image-index.json` 在 `q-screenshots/` 下保留 41 张截图及其哈希。源码快照、完整审计、设备数据与测试 Web Clips 均保留；未提交或发布任何内容。
