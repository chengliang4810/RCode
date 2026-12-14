# Native iOS Host

该 UIKit host 内嵌来自 `../scripts/nsh-toolchain.mjs` 中固定的 NSH 修订版本的静态 `NativeShell.xcframework`，并加载 `nsh/bundle.nshc`。它与 Capacitor app 相互独立：其 bundle identifier 为 `com.jimuqu.gcode.nsh`，产物为 `.nsh/out/GCodeNative.app`。

在仓库根目录下：

```sh
NSH_BIN=/path/to/nsh/bin/nsh node packages/nsh/scripts/build-ios.mjs
NSH_BIN=/path/to/nsh/bin/nsh node packages/nsh/scripts/build-ios.mjs --device
bun packages/nsh/scripts/check-native-bridge.mjs
```

`NSH_BIN` 默认取 PATH 上的 `nsh`。`NSH_DIST` 可选出包含 `embed/ios` 的发行版根目录；否则会相对于可执行文件的真实路径解析。构建需要带 iOS 26 或更新 SDK 的 Xcode，使用 Swift 5 模式并目标为 iOS 15。设备与模拟器产物均为 arm64。模拟器产物使用嵌入 Mach-O `__TEXT,__entitlements` 段的模拟 Keychain entitlements 进行 ad hoc 签名，与 Xcode 的模拟器行为一致；设备产物默认不签名。脚本会构建 TSX、编译所有 `ios/*.swift`、链接静态 framework 与系统 framework、复制 bundle 资源并写入 Info.plist。编译失败会保留上一次成功构建的 app。不会动态嵌入任何 framework。

该 host 声明一个 UIKit window scene。`GCodeSceneDelegate` 负责挂载窗口、路由启动与活动 URL 打开，并把前台与后台事件转发给当前根控制器。`AppDelegate` 在 scene 连接之前安装通知委托，并把 APNs 注册转发给当前 scene。


## GCode 品牌资源

`scripts/generate-branding.swift` 使用系统 CoreGraphics/ImageIO，不依赖 NPM 或 Python 图像库。它从已批准的 `assets/brand/gcode/gcode-b-icon-{light,dark}.svg` 渐变色以及对应的 1024px B 标记 alpha 派生 iOS 图标。素材保留其已批准的比例，但没有桌面端外缘留白、阴影或预圆角遮罩：该遮罩由 SpringBoard 负责。构建会在其临时暂存目录中生成 catalog。`actool` 编译两种图标外观，其 primary-icon plist 会在签名前合并进 app Info.plist。Keychain Mach-O 模拟器 entitlements 保持不变。

`LaunchScreen.storyboard` 会在整个窗口上居中 120×120pt 的自适应 `GCodeMark`，与 NSH 加载视图和移动 WebView 启动屏保持一致。该标记使用现有的 1x/2x/3x 品牌 PNG 导出，并采用移动端回退主题的背景。`ibtool` 会把启动屏编译进 app。

TSX 消费方从 `../branding` 导入 `GCodeMark`、`GCodeWordmark` 与 `gcodeBrandSizes`（调用方需调整相对路径）。两个组件都接受 `size: 'compact' | 'standard' | 'hero'`、`decorative?: boolean` 和 `testID?: string`。标记尺寸为 32/64/96pt；wordmark 宽度为 80/112/160pt，并保持原始宽高比。它们使用 NSH 的 `Image` 和直接本地 SVG 导入，并通过 `colorScheme()` 响应式选择黑/白素材。构建会将四个已批准的 SVG 同步到 NSH 包内的 `assets/brand/`：NSH 0.4 不会把项目根之外的导入资源复制到输出 bundle。不使用 WebView、网络 URL、emoji 或替代字体排版。当 welcome/About 调用方导入这些组件时，NSH 会打包这些导入的资源。

独立的 `scripts/branding-preview.tsx` 入口在不修改应用屏幕的前提下演练这些导入：

```sh
nsh build packages/nsh/scripts/branding-preview.tsx --release --out packages/nsh/.nsh/branding-preview
node packages/nsh/scripts/verify-branding.mjs
```

该预览是无头组件测试入口，不是可安装包。`verify-branding.mjs` 会检查真实 app bundle（包括全部四个导入的 SVG）、自适应 AppIcon/启动 catalog 条目、编译后的 storyboard、代码签名以及内嵌的模拟器 Keychain entitlements。它会把可检查的 JSON/文本证据写入 `.nsh/out/branding-evidence/`，且不接触 Simulator。

在主会话结束任何实时对话后，安装成功构建的 app、返回 Home 并截图 SpringBoard。不要为了刷新图标而卸载 app：那可能销毁本地数据。安装与启动有意不属于构建脚本的一部分。

```sh
xcrun simctl install booted packages/nsh/.nsh/out/GCodeNative.app
# Return to Home using Simulator controls, then capture the actual Home screen:
xcrun simctl io booted screenshot packages/nsh/.nsh/out/springboard-brand.png
xcrun simctl launch booted com.jimuqu.gcode.nsh
```

请在浅色/深色外观下检查 Home，并观察实际的启动过渡；仅做静态资源检查不足以证明 SpringBoard 或 UIKit 渲染了预期外观。

可选的设备开发签名需要同时提供 `NSH_SIGN_IDENTITY` 和 `NSH_PROVISIONING_PROFILE`。请使用覆盖该 bundle identifier 与你的测试设备的开发 provisioning profile。构建会检查其标识符、有效期与开发 entitlements，然后嵌入并签名。这不会发布 archive、App Store 版本或 TestFlight 构建。

## 原生边界

浏览 `localhost` 链接时，自定义 scheme 文档中的相对 WebSocket 地址及 Vite 按当前页面生成的握手地址还原到原始 localhost 源，由同一 SOCKS 租约处理。此转换仅在主文档安装代理成功后启用。

文件 HTML 预览将子资源读取错误交给 WebKit。主文档读取或导航失败时，原生预览才显示整页错误。iOS 模拟器已验证远程 HTML 在一张图片返回 404 后仍可渲染，并执行相对路径上的脚本。

单日期选择器由 `DatePicker.swift` 的系统 inline `UIDatePicker` 所有。NSH wrapper 传应用 locale、0–6 的周起始和 before/after 日期界限；Swift 转换为 Calendar.firstWeekday、minimumDate/maximumDate，严格验证 ISO 日期。range、自定义离散禁选或时间编辑继续交 NSH 原有 DatePicker，避免静默忽略 UIKit 无对应的合同。系统日历实际禁选、语言与周起始布局仍需 UIKit 验收。

- `ConnectionStore` 在单条仅设备可访问的 Keychain 记录中原子地持久化连接与凭据。公开的连接元数据不包含凭据。
- `RuntimeBridge` 通过 `POST /auth/session` 且携带 `issueClientToken: true` 与 `trustDevice: true` 来签发密码凭据。配对使用现有的 v2 redemption 端点。Authorization 头只在 Swift 中构造。
- 请求被限制在所选 Host origin 内。认证管理路由、路径穿越和重定向会被拒绝。响应要求 JSON，唯一例外是精确的 `/api/fs/read` 路径，它同时接受 UTF-8 `text/plain`。HTML 会被拒绝。响应读取在 32 MiB 处停止，而不是无限缓冲。
- 连接变化会使挂起的请求、连接尝试和上传失效。替换/停止 SSE 订阅只会取消该订阅。SSE 使用显式的 CR/LF 解析以保留空行事件边界、2 MB 事件上限以及有界重连退避。根流在 Host 401/403 或终止性 Relay 认证失败时停止。瞬时中断按 1 到 30 秒退避；一次短暂的 HTTP 200 后随即断开不会重置该退避。
- Relay 连接还会在 Keychain 中存储其规范 Relay URL、server ID 以及固定的 P-256 公钥。直连与每个 server/Relay 端点都有各自独立的身份。公开元数据新增 `transport: direct | relay`。配对会先按顺序探测直连候选，再探测 Relay，校验对外声明的 Host 身份，并在所选传输上恰好兑换一次。兑换前的 `/health` 403 只有通过固定的 Relay 握手才被允许；直连探测要求 200。兑换响应丢失后绝不自动重试。NSH 会存储所选传输；它尚不保留完整候选集，也不像移动 Web 那样在 LAN 与 Relay 之间自动切换。`connection.trustedHTTPSOrigin` 是验证替代方案前的只读前提：它需要当前原生 lease，通过所选固定 Relay 读取 Host 的候选响应，并且只接受绑定到该 `serverId` 的规范 HTTPS DNS origin。字段缺失则不产生候选；授权被吊销或绑定无效会显式失败。发现过程不会拨号 HTTPS 候选、发布新 lease 或更改 Keychain 状态。`connection.probeTrustedHTTPS` 在同一 lease 下重复发现，然后只向发现到的 origin 发送匿名 `GET /health`。它要求系统 TLS 校验、拒绝重定向并检查返回的 `serverId`。仅当匹配到一个健康的 Host 时返回 `reachable`，网络失败时返回 `unreachable`，未通告任何 origin 时返回 `null`。任一段返回 HTTP 401/403 都会报告 `auth_required`；TLS 信任失败、无效响应或 Host 不匹配不算网络失败。退役该 lease 会取消探测并拒绝过期结果。探测不会选择传输。自动启动/重连选择需要单独的 HTTPS 凭据，或一个绑定到确切 origin 与已配对设备的 Relay 签发凭据。切换时必须轮换 request/stream lease，同时为现有附件回执保留原始授权。Relay HTTP、SSE 和上传使用 `RelayTunnel`；切换连接会关闭之前的 tunnel。SSE 会保留不完整的 UTF-8 字节直到完整的行边界。
- 深链接会缓冲到控制器可见且 TSX 根已订阅（`deepLink.ready`）为止。导航会发出 `navigation.link` 并等待 TSX 根的当前 Host 就绪。配对需要原生确认并发出 `connection.link`。Welcome 流程在确认后进行兑换。已连接的 app 会打开连接表单以供显式提交。
- QR 扫描器会串行化相机的启动/停止，并且在取消之后绝不再启动。

## 附件

`runtime.pickAttachment({kind: 'images' | 'files'})` 使用 PHPicker 或文档选择器。取消时返回 `null`。常规会话最多可按顺序选择十张照片。选择结果返回不透明的 `local-attachment:` 草稿引用，其后端是受保护的应用私有文件。`runtime.previewStagedAttachment` 会解码一个有界的本地缩略图。多选时返回数组，若本地导入部分完成则返回 `{attachments, incomplete: true}`。
原始字节始终留在原生侧。Swift 以 no-follow 语义读取常规文件，拒绝目录/符号链接/空文件，并将读取限制在 25 MiB。提交时，`runtime.uploadStagedAttachment` 会以 SHA-256 计算数据哈希，并向 `/api/fs/prompt-attachments/:attachmentID?storage=temporary` 发送带四个 `X-GCode-*` 元数据头的原始 PUT。文件名头使用等价于 `encodeURIComponent` 的编码。返回的摘要和长度必须匹配，Host 路径才会变成编码后的 `file://` URI。远程会话使用与 prompt 相同的已验证 Hub 目标。切换连接会使捕获的上传 scope 失效。`runtime.discardStagedAttachment` 会在草稿提交移除后删除本地文件。

传入 `assistantID`、`requestId`、`expectedHost` 以及捕获的联系人/草稿上下文，会选择 Host assistants 文档中冻结的联系人回执协议。在呈现之前，`contactAttachmentOperation` 会捕获原始的已认证连接与 lease，读取 `/contact/messages?limit=1` 的 generation，并要求精确的回执探测（包括经过校验的 404 not_found 信封）。GET 的 generation 必须等于 JS adopter 已作为权威捕获的 generation。读取失败绝不等同于零；旧 Host 的通用 404 绝不允许遗留 PUT。PUT 会在完整性头之外携带原始 generation 查询参数与回执感知的 Accept 标记。201 同样要求在返回可供采纳的描述符之前重新执行一次精确的回执 GET；commit 与 ACK 之间的 reset 无法通过该结果被采纳。

原生 AttachmentBridge 最多保留 64 个精确操作所有者，独立于选择器/页面生命周期。选择器的 `defer` 释放的是呈现，而不是一个有歧义的上传回执。`runtime.reconcileAttachment` 只执行 GET；已提交数据只能通过原始活动 lease 与 JS adopter 返回。实际的 state adopter 会捕获 target、规范联系人 generation、持久编辑 revision 以及确切的应用 page-operation 对象；在单次 append 之前所有这些仍必须匹配。未知/仅缓存的 generation 无法打开选择器。现有的附件按钮在状态未知时会重试这次原始对账；它不会打开另一个选择器，也不会重复 PUT。reconcile 结果为 null 表示仍未解决（not_found/inflight），而不是取消成功。

`runtime.cancelAttachment` 等待 `retirePick` 与精确的持久 DELETE ACK。仅原生的退役闭包持有原始连接与授权身份，只能由它的确切策略调用，且不能发出任意路径、GET 或上传。只要原始授权仍处于注册状态，它就可以在 lease/已选 Host 变化后执行退役。授权被吊销/不可用会保持为可重试失败。原始的不透明连接、传输、授权与连接记录版本仍必须匹配；变化/吊销/缺失的记录不会发送任何恢复流量，并报告 original-authorization-unavailable，同时保留回执以供重试。它永远不会获取新凭据。`runtime.acknowledgeAttachment` 仅在描述符相等且原始授权校验通过后释放所有者；JS 会在原始 adopter 接受描述符且其现有持久草稿所有者完成附件写入后调用它。pending/reconcile/acknowledge handler 安装在 main.swift 中，并包含在 NSH capability 允许列表中。一个已被接受的原始草稿可以在其 lease 退役后完成这次精确的本地 ACK；该本地释放不授予任何新的发送/PUT 权威，也不使用网络。这同样适用于冷恢复：在一次已提交 GET 之后，AttachmentBridge 只保留精确的本地 ACK 闭包，直到持久采纳与元数据移除完成。它绝不会通过一次全新准入来重建该 ACK。存储失败会保留该闭包以便重试；原始授权/记录变化仍会拒绝它。

退役会阻止新的准入；它从不报告物理删除。原始 provider 文件/会话临时文件以及共享对象保持不变；相同哈希但不同 uploadID 仍相互独立。

`AttachmentReceiptJournal` 使用现有的 `NshAppView.storageDirectory` 设备存储接口（或 NSH 文档化的按 app 默认目录）。原子、仅元数据的 write-ahead 记录保留确切的 assistant/upload/request/generation、descriptor、不透明的原始连接/传输/授权/记录版本引用、经哈希的持久草稿身份、持久 checkpoint revision 以及不透明的 page-operation。它从不序列化闭包、凭据、源字节、用户路径或消息文本。每次写入都会重读有界 journal 并比对 request/upload 身份；迟到的清理无法移除另一个操作。存储损坏/不可读即失败，绝不会变成空 journal。达到 64 个待定操作时，新选择会失败且不做驱逐。

prepared 记录在呈现之前持久化。unknown 记录在 PUT dispatch 之前持久化。任一阶段失败都会报告零 dispatch；dispatch 之后的失败保持 unknown。ACK 描述符在采纳之前持久化。退役会在 DELETE 之前持久化其不可逆的本地栅栏，然后仅在经校验的 Host 退役 ACK 之后清除元数据。失败的 DELETE/存储清理仍可重试。

进程重启后，现有的附件按钮会显式读取与其确切草稿/assistant/Host 对应的 `runtime.pendingAttachments`，并对旧回执进行对账。原生恢复的操作只能对其原始上传执行 GET/DELETE；其上传闭包始终拒绝。采纳还要求相同的持久 checkpoint 以及一次全新的当前 page/Host/generation CAS。如果先前的草稿写入已包含确切描述符，恢复只会确认它，而不会重复 append。较新的草稿会拒绝采纳并精确退役该上传。仍存活的旧原生页面所有者会以仅退役的方式暴露，并带有其原始 cleanup scope，绝不转移给新页面。没有任何启动路径会自动 append 恢复的附件。

针对性合成证据：`attachment-upload-swift.test.ts` 在带有延迟的 UIKit 替身下执行策略和生产选择器委托，并针对 iOS SDK 对选择器以及抽取出的生产 Runtime 附件方法做类型检查。它使用临时原始文件和注入的 transport，不涉及 Host/网络/设备/模型。它还执行原生 journal/runtime 重建、精确的生产授权查找、ACK 丢失/reset、存储失败、同哈希隔离、no-replay 与容量契约。`state.test.ts` 运行实际的 state adopter 与现有选择器重试入口。这些合成检查不能确立实际的 UIKit/Photos/Relay 行为。

`check-native-bridge.mjs` 针对 macOS 编译生产桥接层，并使用一个小的 NSH test double 和本地 HTTP/SSE fixture 进行演练。它覆盖密码签发、bearer 头、生产公开元数据值、JSON/text/HTML 边界、声明的响应限制、重定向/路径穿越、过期的 request/connect/upload 结果、附件上传头/摘要/URI 编码以及活动事件流的替换。其 Bun WebSocket fixture 使用生产 JavaScript Relay crypto 与 mux codec 来验证候选回退、单次兑换、加密 HTTP/上传、分块 UTF-8 SSE 以及重连。它需要 Bun，但不安装任何依赖。此测试装置中的持久化被替换，因此它不会写 Keychain，也不能证明选择器权限、相机行为、设备签名或真实 Host 操作。
