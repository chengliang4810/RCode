# 独立的生产全局清除 UIKit 载体

只在 agent 会话中构建此 fixture。Main 负责所有安装、启动与 UIKit 操作。现有 `resource-page-uikit` 输出、ec8c465f 及其构建器均未改动。构建出的 app **不是** UIKit PASS。

实际应用的 AX/显示名称为 **Synthetic Global Clear QA**。构建 05f2b824 存在仅限 fixture 的命中区域失败：enable 位于 x=8/y=8、高 17pt，处于系统状态/面包屑 UI 之下。Main 的点击返回了 HistoryProductionQA；控件保持禁用，仅审计到进入后台。未运行任何资源打开/全屏/全局撤销操作。将那个工件与 本地证据记录 保留为 fixture 命中区域红色证据，而非生产 pre-attach 失败或崩溃。

工具栏后续修改仅将公开的响应式 `nsh.safeArea` 上/下/左/右作为 padding 应用到 fixture 根。四个控件使用两行、每行两个 44pt 高的 Button，带有简短的可见测试标签与完整无障碍标签；所有现有 testID/回调均保留。工具栏不收缩，高 112pt；下方 NavStack 以零最小高度占用剩余空间。不向生产页面或全屏 Dialog 传入任何 padding 或尺寸。fixture 的 Open 按钮同样具有 44pt 最小命中高度。静态帧约束覆盖 402×874、320×568 与 844×390 安全区输入，实际 TSX 回调覆盖显式 enable/audit/单开关/双开关调度。这些检查不是实测 UIKit 帧；main 必须先安装新的唯一构建并在尝试场景前检查其实际 AX 几何。

## 范围与来源

- 真实 `ResourcePreviewPage` → 资源归属者 → HTML viewer、原生 NSH NavStack/NavPage/Dialog、实际 ResourceBridge 与 NativeAnchor。
- 构建器从 `application.tsx` 中提取精确的连接 ID effect。该 effect 调用未改动的 `createResourceConnectionClear`；它不是单独的清除算法。不声称覆盖完整 `Application`/AppRoutes 及其他导航行为。
- 合成内存 RuntimeHostAuthority、精确 GET 允许列表与静态 HTML。没有 RuntimeBridge/ConnectionStore 实例、凭证、网络、真实 Host 或 Host 写入。
- 控件在 `resource-global-enable` 之前保持禁用。不添加任何生产 UI、计时器、sleep、延迟、状态变更或测试标志。

`fixture-build.json` 中记录了两个透明的**仅限 fixture** 适配器：

1. 冻结的 `resource-html-native.tsx` 包装公开原生组件的真实事件 props，先记录日志，再转发原始事件。除匹配的实际原生事件外，它绝不调用 opened/closed。原始适配器字节保留在 `originals/` 下。
2. 生产 Swift anchor 与 ResourceBridge 文件按字节原样作为生成编译单元的前缀包含。同一文件中的测试附录可以构造私有 anchor 并观察真实私有 release 方法，而不改动这些生产主体。不使用任何公开/私有 UIKit API 拦截或 SDK stub。

anchor 载体最初**仅**从其父级扣留实际 anchor UIView。当其自身的 UIKit `didMoveToWindow`/布局证明存在包含它的已呈现控制器时，它检查真实 anchor 没有 window、记录 `preAttachConfirmed`、轮换内存权威并发出连接快照。JS 先改变连接 ID（触发提取出的生产全局 effect）。注册的生产退役端口上的透明转发观察者记录 `globalClearAdmitted`；只有其后续任务发布新作用域并推入较晚路由。这确保较晚路由严格位于实际捕获之后，即使 SDK 批量处理 effect，也防止作用域边界在全局准入之前完成工作。在真实 closing prop/尝试与 connection-applied ACK 到达后，载体插入原始 UIView。UIKit 驱动其实际 attach、opening 观察者、操作注册失败与精确 dismiss。不修改任何生产 anchor 状态，也不合成完成。

`Arm two switches` 在释放 UIView 之前通过同一 effect 重复 ID B → C。较晚的 B 路由属于第二次捕获；较晚的 C 路由必须在旧完成之后幸存。这比测试本地 Back 或仅改变 runtimeScope 更强。

## 仅构建

```sh
NSH_BIN=/path/to/bin/nsh node packages/nsh/scripts/build-resource-global-clear-uikit.mjs
```

可选 `--stage-only` 冻结/类型检查；`--bundle-only` 额外编译 NSH bundle。默认还会冻结真实 SDK、对 Swift 做类型检查/链接，并对模拟器 app 做 ad-hoc 签名。每次调用都会创建唯一的 `.nsh/resource-global-clear-uikit/<build-id>/` 与 bundle ID。不执行任何安装/启动命令。Manifest 包含源码哈希、精确提取 effect 哈希、适配器/生成单元来源、SDK/bundle/可执行文件哈希与源码漂移检查。

只读工件验证（不启动任何东西）：

```sh
node packages/nsh/tests/resource-global-clear-uikit/check-build.mjs /absolute/path/fixture-build.json
```

它验证冻结源码/类型输入、两个显式适配器、未改动的生产 Swift 前缀、精确原始 effect、能力允许列表与 SDK/bundle/可执行文件哈希。其输出有意声明 `actualUIKitValidated: false`。

仅限 fixture 的静态布局/TSX 回调回归（无引擎/设备/Host）：

```sh
bunx vitest run --config packages/nsh/vitest.config.ts packages/nsh/resource-global-clear-fixture.test.ts
```

## Main 操作：预览模式

每个场景都启动全新的 app 实例；不要复用权威已轮换或已进入后台的实例。

首先确认 **Synthetic Global Clear QA** 并检查新工具栏 AX：每个控件高度必须至少 44pt，其帧完全位于原生安全区域内，且不与状态/面包屑或下方原生导航头重叠。不要复用旧的 y≈16 enable 坐标。如果几何错误，保留审计/AX 并停止；该失败不产生任何生产生命周期结论。

1. 按下 `resource-global-enable`（显式选择加入），然后按 `resource-global-open`。它以合成 HTML 打开生产资源页面。
2. 让生产 viewer 保持在预览模式。此计时场景中不要使用 Refresh 或 Save/Share。
3. 在 fixture 工具栏中按下 `resource-global-arm`。或者使用 `resource-global-arm-twice` 测试 B/C 捕获与较晚路由幸存。
4. 按下**生产**的 `resource-html-fullscreen`。无需进一步计时点击：挂载实际 Dialog 会触发阶段门与权威/连接切换。
5. 等待实际 Dialog 关闭。预期目的地是 `resource-global-late-route`，**不是**根，也不是仍然打开的原始资源页面。此场景不包含本地资源 Back。
6. 按下 `resource-global-audit`；从可见较晚路由中的 `resource-global-audit-value` 读取 JSON。将其 AX 快照与 manifest/构建 ID 一并保存。原生读回方法为 `fixture.globalClear.audit`（无参数）；UI 按钮调用该精确处理器。不存在 HTTP 审计服务器。

如果模态框保持待处理，**不要**透过它点击底层的 audit/Back。每条记录还会原子替换隔离 app 的 `Documents/global-clear-audit.json` 中同一有界元数据快照。Main 可以用 `xcrun simctl get_app_container booted <bundle-id> data` 解析 app 的数据容器并直接读取该文件。这不依赖 JS 或模态框关闭，也不暴露任何内容。`auditWriteFailed` 必须为 false；缺失/不可读的审计是未决的。构建器/agent 绝不运行该设备命令。

## Main 操作：无全屏 WK 的源码模式

全新 app；重复 enable/open，然后按下生产 `resource-html-mode`。确认原始 HTML 源码与 View preview 操作。设置一个/两个开关，然后按下 `resource-html-fullscreen`。生产源码全屏路径必须通过同一实际 NativeAnchor 与 UIKit dismiss 完成来关闭，即使没有全屏 WK。读回同一审计。

## 证据与失败边界

Journal 容量为 **64**，最旧优先逐出。记录仅包含固定 `Event` 枚举、序列、弱控制器 token、generation、attempt 与数字路由 token。不存储内容、文件正文、用户路径、原始回执、owner 字符串、凭证或原始错误。弱控制器 token 不会使控制器保持存活。AX 审计仅为元数据。

必需序列（部分重复的意图/布局观察无害）：

| 记录 | 权威来源 |
| --- | --- |
| `resourceRead` | 转发的实际 ResourceBridge.startRead 调用；不记录读取载荷 |
| `controllerMounted`、`preAttachConfirmed` | UIKit 载体的 window/responder 祖先链与实际 anchor.window == nil |
| `authorityRevoked` | 在插入 anchor UIView 之前实际原生 RuntimeHostAuthority 轮换 |
| `globalClearAdmitted` | 对原始 clear 注册的生产 retireForConnection 调用的转发观察 |
| `connectionApplied`、`lateRouteAdded` | 实际全局准入/捕获之后的后续；测试自有的较晚 NavStack 路由 |
| `closeIntent`、`anchorAttached` | 观察/转发原始 anchor props；实际 UIView 仅在意图与 ACK 之后插入 |
| `actionRegistrationFailure` | 严格捕获回执注册后实际生产原生组件的 `failed` 事件；无伪造回调 |
| `controllerOpened` | 实际原生 opening 过渡事件；JS 可能已撤销显示 |
| `dismissCompleted` | 实际原生 `closed` 事件，其生产源仅在 UIKit dismiss 完成时发出 |
| `leaseRelease` | 实际 ResourceBridge release 移除了先前存在的租约 |
| `routeRemoved` | 生产 clear 完成后观察到从真实 NavStack 路由中移除 |

`dismissCompleted` 必须先于最终 `leaseRelease` 与原始资源 `routeRemoved`。使用两个开关时，两个 connection-applied 观察都必须在 anchor 插入之前；较晚的 C 路由仍然保留。已撤销的 anchor 不得出现 `actionRegistrationReady`。控制器 token 与 generation 必须在 mount/intent/failure/completion 之间匹配。不要使用 Refresh：预期资源读取次数为一，撤销后不再有 `resourceRead`。作用域轮换不得创建第二次挂载或授权操作；最终路由计数应为根 + 幸存的较晚路由（2）。

任何 `gateMissed`、`nativeFailure`、`backgrounded` 或 `closeFailed` 都不接受为 PASS。缺失阶段、保留的模态框/路由、缺少完成，或必要证据缺失/被逐出，均为**未决/失败**，绝不是合成成功。如果 UIKit 在此 SDK 上未提供稳定的包含控制器阶段，保留工件/AX/审计并报告该边界；不要点击陈旧的底层 Back 或伪造生命周期事件。`closeFailed` 是有用的失败证据，但此载体不声称设备级拒绝/重试接受。现有受控原生测试覆盖该分支。

正常加载的全屏 WK 与保存/分享取消由单独的 ec8c 资源页面运行覆盖。此载体专门针对实际 pre-attach 权威撤销加全局路由清除；它不替代那些场景、后续 Loading 字幕重建运行、真实 Host/Relay 或完整 AppRoutes 接受。

## Main 实际 UIKit 运行：0882ce12

Main 在确认 Enable 的实际帧 `(8,70,189,44)`（避开系统状态区域）后安装并运行了此重建载体。两个全新进程场景通过了其记录的排序检查：

- 预览、单连接切换：实际 dismiss 序列 15、租约释放 16、原始路由移除 17；较晚路由 2 幸存。
- 全屏前确认原始源码、双连接切换：两个 connection-applied 观察都先于 anchor 插入；实际 dismiss 序列 19、租约释放 20、移除 21/22；较晚 C 路由 3 幸存，最终路由计数为 2。

每个审计包含一次资源读取、attach 到实际 dismiss 之间相同的弱控制器 token/generation、撤销后的操作注册失败，且没有 `gateMissed`、`nativeFailure`、`backgrounded`、`closeFailed` 或 `actionRegistrationReady`。Main 读取了原生沙盒审计并独立检查了序列、计数与幸存条件。证据：本地证据记录 与 本地证据记录；源码模式已在 `global-0882ce12-source-mode/settled.json` 中独立确认。

这些是针对所述隔离内存权威场景的实际 UIKit 结果。它们不证明完整 AppRoutes、真实 Host/Relay 或设备级关闭拒绝/重试。较早的 05f2b824 Enable 位于 y=8，命中了系统面包屑并使 fixture 进入后台而未启用；该历史失败仍是 fixture 命中区域失败，而非生产 pre-attach 失败。
