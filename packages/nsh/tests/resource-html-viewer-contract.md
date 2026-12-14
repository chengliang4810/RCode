# HTML viewer — 生产装配契约

## 联系人附件 generation 准入

`ResourceBridge.ContactAttachmentResource` 仅接受现有联系人信封与描述符键，外加可选 `generation`。存在的 generation 必须是非负安全整数（0 到 9007199254740991）；bool、数组、null、字符串、负数、小数与不安全值会在传输捕获之前被拒绝。只有字段缺失时才使用现有旧版线上格式。不允许任何默认 generation 或运行时租约替换。类型化值保留 assistantID、attachmentID、SHA-256、size、MIME、可选 filename 与可选 generation，并在不刷新任何身份字段的情况下重建规范描述符。`resources-request.ts` 已转发该规范描述符，无需生产修改。

冻结的 Host 契约仍为 `GET /api/gcode/assistants/:id/contact/attachments/:attachmentID`，使用原始运行时认证，不新增 query/header/endpoint。Host 的 `assertContactAttachmentReadable` 强制校验 assistant、活动 generation 与未退役行；已归属 turn 的物化路径不能授权新的预览。对于带 generation 的描述符，同一捕获传输会在原始 GET 前后读取现有 `contact/messages?limit=1` 顶层 generation，上限为 1,000,000 字节，并在异步图片/媒体准备后、发布租约之前再读取一次。HTTP/JSON/整数错误均失败关闭。原始字节必须匹配精确 status、size、MIME 与 SHA-256。这些检查观察到的 reset 会拒绝准入；这些有界快照不会创建原子 Host 事务，也不承诺对已显示内容持续撤销。

每个新的联系人预览/保存/分享呈现（包括旧版）都会复用租约的原始描述符与捕获的已认证传输，重新读取并验证原始字节（limit = 描述符 size）。感知 generation 的描述符会重复其 generation 检查。旧版只发出原始 raw GET，不请求 generation 元数据、不带 query 或默认值，并依赖 Host 当前 generation 准入。这有意防止缓存的旧版原始内容在 reset 后授予新的呈现权限。复检不会替换租约或重写其缓存文件。await 之后，精确租约 URL 必须仍存在于原始 map 中且传输必须保持当前；复检期间释放租约禁止迟到的窗口，且不会退役 peer 或源文件。失败会保留旧的已显示资源，并可通过其现有归属者重试。

`resource-contact-generation.test.ts` 针对受控平台边界执行生产 Swift 解析器/读取策略与提取的实际 present/close/release 方法。它覆盖完整 TS 到 Swift 的新/旧版线上身份、严格无效 generation/未知键、描述符篡改、GET 期间 reset、Host/行陈旧，以及待重新授权期间的精确 release。`resources-request.test.ts` 还检查无效值在原生调用之前被拒绝。完整的真实 SDK 检查另行进行；系统窗口行为、Photos/provider 原图、长图保真与 PDF 读取需要 main 的 UIKit 接受。仅构建的合成载体与精确操作见 `contact-resource-uikit/README.md`。

`resources.tsx` 通过 `resource-html-native.tsx` 消费显示/控制器端口。`ResourceWebPreviewView.swift` 提供实际的共享 HTML UIView 载体；`ResourceHTMLComponents.swift` 注册该组件与精确 Dialog 呈现 anchor。此装配具有纯 JS 测试与真实 SDK 编译证据。运行时/UIKit/真实 WK 接受由 main 单独负责，不能从这些检查推断。

## 归属与精确接线

`ResourcePreviewOwner` 仍是读取/stat/内容租约/操作/GUI/targetLine 的唯一归属者。它必须按文件归属者只构造一次 viewer，而不是在 `busy`、error、内容类型、stat 或内容租约条件分支内部构造。通过 watcher 内容采用与刷新错误保留已挂载的 HTML。

| 端口 | 生产接线 |
| --- | --- |
| `input.identity: string` | 捕获的 Host + 授权回执 + 目录 + 规范路径。排除 stat 版本、内容租约、busy 与 error。路径/Host 身份变化仅在旧退役后重置为预览与内联。 |
| `input.active: boolean` | 外部路由/Host/前台有效性。不要因为此 viewer 自己的 Dialog 覆盖其父页面就推导为 false。外部覆盖/后台必须退役当前 WK。 |
| `input.htmlFile: boolean` | 实际文件系统 HTML/HTM 能力，绝不是不透明联系人附件或从内容文本猜测的扩展名。 |
| `input.targetLine?: number` | 原始归属者权威。行目标在 GUI 解析后选择源码编辑器而非内联 HTML。 |
| `input.gui` | 显式 `preparing`、`matched`、`failed`、`unmatched`、`bypassed`。初始/未知匹配保持 `preparing`；failed 绝不能被映射为 unmatched。只有确认的 unmatched/显式 bypass 才允许 HTML 默认预览。 |
| `identifyMount(): string` | 现有归属者标识符工厂。每个被准入的 HTML 挂载获得一个新的精确原生 owner ticket。 |
| `renderPreview(mountIdentity)` | 使用捕获的 `{ owner, identity, presentation }`、原始内容租约、路径与 Host 回执对 `ResourceHTMLView` 做纯渲染。配置在挂载时冻结，不随源码 watcher 变化重新绑定。不执行 viewer GET、store 或租约。 |
| `closePreview(owner): Promise<void>` | 来自原生的精确旧 ticket 退役 ACK。必须停止准备、scheme 任务与旧 WK，并在 **resolve 之前** 释放共享原生 busy 门。拒绝必须保留旧原生作用域/ticket 且可安全重试。不得宽泛关闭、吞掉拒绝、乐观 ACK 或以卸载作为退役。 |
| `renderSource()` | 通过 TextView/Scroll 为富 Markdown 渲染归属者的现有内容，或为源码使用只读语法编辑器。有效目标行在编辑器获得视口后被装饰并显示。 |
| `renderStatus()` | 原始读取/操作加载与错误反馈，位于活动的内联或全屏表面内；它不控制 WK 挂载身份。 |
| `renderActions(presentationOwner?)` | 内联保留原始 copy-path/copy-content/save/share/refresh/GUI 行。FullScreen 在模式图标旁使用紧凑的保存/分享图标，并使用精确 Dialog `{ generation, identity, open, opened }`。原生呈现必须使用该 dialog 注册的控制器，而非外层 Files 呈现器。 |
| `presentationAnchor(owner)` | `ResourceHTMLPresentationAnchor` 通过其自身 responder 祖先链注册精确的包含 fullScreen Dialog 控制器。按 generation 限定作用域的 ready 门控制保存/分享。提供的 presentationOwner 绝不回退到根/最顶层控制器。 |
| `onBack()` | 原始文件详情 Back。viewer `controller.back()` 在全屏/待全屏期间消费 Back；只有普通内联 Back 委托到这里。 |
| `controllerReady(controller)` | 父级保留该控制器。外部 Back/处置使用此精确控制器。在**移除外层归属者/根之前**等待 `dispose()`，以便 Dialog 能交付其实际完成；不要依赖 JS 清理来等待原生 dismiss。 |
| `inlineVisible` | 仅 HTML 的内联主体可见性；即使路径变为非 HTML 文件，viewer 生命周期根仍保持挂载，因此旧 fullScreen 完成/退役仍被归属。 |

`ResourceHtmlMount` 不可变，并复用于无操作更新。其 owner 是带 key 的 JSX 身份；租约/stat 采用不能改变它。原生 `ResourceWebPreviewOwnership` 由内联 HTML 与旧版模态/loopback HTML 共享。GUI 保留其现有操作权威。Files 在 HTML `waitRetired()` 成功之前不启动 GUI，且只有在精确 GUI 退役之后由显式 GUI `unmatched` 回调才准入 HTML。原生传输/租约校验仍是权威；JS 资格不是授权机制。

## 生命周期

内联预览 → 全屏：等待精确内联关闭 → 保留 Dialog generation → 实际 `Dialog.onOpen` → 预留 fullScreen 挂载。源码模式进入全屏时不创建 WK。两个方向都保留模式；返回内联可能重新挂载 WK，正如 Web portal 那样。不承诺保留 JS 堆、滚动或页面内状态。

FullScreen Back → 精确 WK 关闭 → `Dialog.open=false` → **该 generation 的实际 `Dialog.onClose`** → 移除 dialog 根 → 若仍符合条件/活动则预留内联挂载。重复打开/关闭共享一个 flight。迟到的 `onOpen`、`onClose` 与按 generation 限定作用域的 Back 不能影响新 dialog。本地 `NavStack`/`NavPage` 拥有真实系统头部；headerLeft Back 与 headerRight 仅包含实际操作，不是自定义仿制头部。

关闭失败保留旧挂载/身份/作用域，在适用时保持 Dialog 打开，显示现有本地化预览不可用消息与显式重试。在重试成功之前，任何更新、模式切换或新身份都不能创建新挂载。`dispose()` 在关闭失败时 reject，成功的全屏处置会同时等待 WK 退役与实际 Dialog 关闭；父级必须保留其根以支持重试/完成。清理回调仅发出尽力而为的处置请求，不能替代父级负责的等待式 teardown。

系统保存/分享在原生调用之前设置控制器的 presentation-pending 门。Back、模式切换与全屏 dismiss 在原生操作的真实 dismiss 完成之前保持锁定。外部失效会关闭原始租约；源码模式 Dialog teardown 同样等待呈现结算。原生完成回调携带其精确 presentation ID，因此延迟的旧 dismiss 完成不能结束较新的系统窗口。原生 WK 失败可观察且需要显式重试；旧失败事件不能改变替换挂载。

## 对照当前源码检查的原生边界

`ResourceWebPreviewBridge.prepare` 由模态与嵌入式 HTML 共享。它在 WK 构造之前验证捕获传输、文件/loopback 作用域、原始响应与网络规则。模态/loopback 调用者保留其原始 stat/entry 准备。嵌入式 HTML 通过 `ResourceBridge.htmlInitial` 采用已读取的原生租约字节：精确路径/Host/租约、有界读取与 MIME 校验；不重复文件 stat/entry GET。watcher 替换可以在不可变种子被捕获后释放该原始文件租约；它不会撤销文档或改变捕获的 RuntimeBridge 传输。

`ResourceHTMLContentView` 拥有 WK 配置、自定义 scheme 子资源准入、字节/请求边界、导航与停止。旧版模态控制器将该实际 UIView 安装为其根，而组件直接嵌入同一 UIView；两者都不窃取控制器的 view。原始 HTML 脚本/CSP/scheme 认证与 RuntimeBridge 直接/Relay 闭包保持完好。SVG 保留其独立的禁用脚本图片工厂/配置。`bindResourceWebPreview.close/closeOwner` 现在传播退役失败并保留精确 owner 以支持重试。

## 验证与剩余证据

`resource-html-viewer.test.ts` 执行真实控制器与转译后的生产 JSX，采用惰性属性/回调求值。原生组件与 signal 是 JS 边界；这些测试不运行 NSH 引擎，也不推断 UIKit 完成。回调测试显式交付 onOpen/onClose 与原生关闭 promise，包括 rejection。护栏覆盖 GUI 优先级、targetLine、50 次未变更更新下的稳定挂载、精确退役序列化、全屏中的源码/预览、Back 排序、身份/可见性变化、失败/重试、处置与陈旧 generation。所有渲染键复用随附的十个字典。

`resource-html-production.test.ts` 将真实 ResourcePreviewOwner、viewer 与控制器一起求值，原生边界替换为受控 promise。它验证 GUI 先于 HTML 关闭、watcher 采用/错误下的挂载稳定性、源码编辑器中的目标行装饰与显示、精确 fullScreen 呈现器与待处理系统 Back 保护。这不执行 NSH、WK 进程、模拟器或 Host。真实 GUI 六场景/WK/设备验证仍是 main 的专属工作。

`scripts/check-resource-html-sdk.mjs --compile` 对常规全 iOS 源码构建使用的每个生产 Swift 输入加移动端导出渲染器做快照，对照真实 NativeShell 二进制/公开接口做类型检查，并生成目标平台对象。它既不创建 NativeShell 声明 stub，也不运行引擎、应用、Host 或设备。源码哈希与 SDK 二进制哈希存储在其临时证据 JSON 中；检查期间源码漂移会使命令失败。显式 GUI/资源 UIKit 构建列表包含 `ResourceWebPreviewView.swift`。生产构建已发现所有 `ios/*.swift`，包括组件/anchor 注册。

真实全屏后续之前的生产装配检查：**101/101** 个聚焦 JS/控制器/生产父级/资源/watcher/模型测试与 **4/4** 个合成引擎检查通过，包括两个未改动的原始资源 UI 测试；完整 NSH `tsc --noEmit` 通过。三个选定的 Foundation/fixture 契约检查也通过。直接真实 SDK 命令独立地对 **48 个生产 Swift 输入** 做类型检查并编译，针对 iOS SDK **26.5** / iOS 15 模拟器部署，无源码漂移。GUI 构建器的精确 **9 输入六场景 fixture** 与旧版 HTML **4 输入 fixture** 也对照真实 NativeShell SDK 完成类型检查并编译为对象；那些 WK fixture 未被执行。此归属者未执行任何设备/真实 Host/Git/依赖操作。真实 UIKit 后续与当前修复/验证边界记录如下；较早的纯/静态通过不能关闭真实全屏失败。

## 真实全屏/渲染后续（5880496d）

Main 捕获的 UIKit 证据显示内联 HTML 确实渲染相对 CSS/JS/PNG，并在 stat 刷新后保留 DOM 标记，但进入全屏显示空黑屏，仅剩旧父级 AX 树。这是真实的红色验收结果。无头复现另行证明，驱动内置 `Dialog.open=false` 可能移除其显示而不交付其文档化的 `onClose`，使退役状态等待完成。它本身不能复现 UIKit 进入空白。

全屏 generation 现在只构造一次其 anchor、body、原生 NavPage、NavStack 与一个 flex 内容根。关闭时保持 `Dialog open`。现有精确 anchor 额外观察其捕获控制器的呈现过渡并发出同 owner 的 `opened`；HTML 精确关闭后，其 `closing` prop 请求仅 dismiss 该控制器、检查精确呈现关系，并仅从 UIKit 的 dismiss 完成发出 `closed`。不添加最顶层/window 搜索或独立预览模态框。同 generation 控制器门仍拒绝陈旧事件并在完成前保留原始路由/回执。内置 Dialog 生命周期事件仍是额外的 generation 校验通知。这遵循现有 NSH NativeSheet 完成归属者先例；不改变 Sheet、GUI 浏览器、SVG 或 SDK 代码。

`resource-html-dialog-test-app.tsx` 演练实际生产 viewer 与 NSH Dialog/NavStack/NavPage 事件循环、真实头部/源码控件，以及一个刻意合成的原生 dismiss 完成端口。这仅证明 JS/引擎接线；真实 UIKit 打开/关闭路径需要 fixtureowner 的新构建与 main 的专属设备验证。旧的失败包不是此变更的绿色证据。

后续冻结验证：**110/110** 个聚焦纯/实际 props 测试、两个授权合成引擎文件中的 **5/5** 个测试（原始资源测试未改动），以及完整 NSH TypeScript 检查通过。真实 NativeShell SDK 完整类型检查与对象编译对 **48 个 Swift 输入** 通过，包括更新的精确 anchor，`changedAfterSnapshot: []`（`resource-html-sdk-tpmLRv/evidence.json`）。Dead-code 完成，无生产 HTML/导航/退役发现；它将两个 NSH CLI fixture `resource-navigation-test-app.tsx` 与 `resource-html-dialog-test-app.tsx` 报告为未使用文件，未使用忽略或占位导入。这些是源码/引擎/构建检查，不是 UIKit 全屏的绿色裁决。

### Pre-attach 权威丢失：生命周期独立于操作注册

anchor 首先证明其到包含的已呈现控制器的 responder 祖先链，并只捕获一次该控制器。操作注册仍执行未改动的 `ResourceBridge.registerPresenter` 捕获回执准入。其拒绝会发出操作失败，且绝不发出 ready 或重试注册，即使后续 Host 权威变得有效。无论该结果如何，捕获控制器的 opening 观察者与精确 dismiss 能力仍可用。attach 之前收到的关闭请求保留其意图；anchor 绝不升级为通过变化祖先链发现的较晚控制器。

可观察的原生 opening/close 失败（取消/拒绝/不可用过渡、已释放/已分离控制器，或不匹配/被覆盖的呈现关系）会发出 `closeFailed`，附带 owner 与关闭尝试，而不是合成 closed。同 generation JS 控制器只接受其当前尝试，拒绝已等待的退役 promise，保留原始 Dialog/根/回执，并为显式重试递增 `closeAttempt`。即使 `closing` 仍为 true，重试也会到达同一原生控制器；它不能恢复操作权威或准入另一个 WK。原生 `closed` 事件仍专属于该捕获控制器的实际 UIKit dismiss 完成。

`tests/resource-presentation-native.ts` 原样编译生产 Swift anchor 与生产 `ResourceBridge` 注册方法及真实 `RuntimeHostAuthority`。仅 UIKit/NativeShell 平台类型与过渡交付是确定性的 macOS 测试替代。命令流向运行中的原生进程；其发出的生产事件驱动生产资源页面/全局连接 effect，而不是由测试手动调用 opened/closed 回调。三个回归覆盖 attach 前回执撤销（预览与无 WK 源码全屏）、延迟 opening/dismissal ACK、恢复后旧权威仍未授予、较晚路由/变化祖先链与重复完成，以及真实关闭拒绝后在同一控制器上重试。它们断言路由与租约在完成前保留、无外来 dismiss、无新读取/挂载，且恰好一次最终租约释放。这执行真实 Swift 准入失败分支，但不是物理 UIKit 接受。

权威拆分冻结验证：**113/113** 个聚焦纯/生产/原生进程测试、**5/5** 个授权引擎检查、完整 NSH tsc，以及真实 NativeShell SDK 对 **48 个输入** 的完整类型检查/对象编译通过。SDK 快照 `resource-html-sdk-GGPqim/evidence.json` 报告 `changedAfterSnapshot: []`。旧的 5880496d UIKit 全屏空白仍是历史红色结果；后续 ec8c465f 实际覆盖记录如下，且不建立 pre-attach 权威丢失修复的实际设备接受。此变更不修改 state、GUI 浏览器、SVG、preferences、Observer 或输入探测。

### 实际 Share 加载反馈（ec8c465f）

Main 的 ec8c465f 实际 UIKit 运行确认：内联 HTML 没有重复的不支持回退，44 点源码/全屏图标与换行动作位于视口内，实际全屏原生导航与 WK CSS/JS/PNG 正常，且从精确全屏控制器打开了真实系统 ActivitySheet（HTML 文本，567 字节）。此运行中 Escape 与下滑未关闭该系统面板；外部点击取消将其关闭，之后 `resource-html-back` 再次可用。全屏 Back 返回同一索引文件的内联预览。

Main 还验证了模式 → 实际原始 HTML 源码 → 源码全屏 → 实际 Save UIDocumentPicker → Browse → 原生 Cancel 返回 → 全屏 Back。返回后保留源码模式、其源码主体与 View preview 操作。未保存任何文件，也未发送任何分享；这验证了打开与取消，而非完成的导出或投递。

实际证据位于 本地证据记录 下，带有以下后缀：

| 证据后缀 | 实际 UIKit 观察 |
| --- | --- |
| `inline`、`fullscreen` | 内联渲染器、修正的控件/换行、全屏原生头部与已加载的 WK 子资源 |
| `fullscreen-share` | ActivitySheet、失败的 Escape/拖拽尝试、外部点击取消与恢复的全屏 Back；包含 AX 记录与 `settled.png` |
| `back-from-fullscreen` | 同一索引文件恢复为内联预览 |
| `source-mode`、`source-fullscreen` | 原始源码与源码模式全屏 |
| `source-save`、`save-browse`、`save-cancel` | 原生文档选择器打开、Browse 与 Cancel 返回；包含 AX 记录与 Save 截图 |
| `source-back` | Back 保留源码主体/模式与 View preview |

这些 ec8c465f 路径关闭了已测试进入/返回场景的旧空白症状。原始 5880496d 空白证据仍是失败的历次运行，未被重新标记为绿色。ec8c465f 包仍包含 Share-busy Loading 字幕：后续 `readID` 字幕修复仅有纯/回调/引擎验证，尚无实际 UIKit 接受。全局连接撤销与 pre-attach 权威丢失排序同样仍是静态/受控原生测试，不是实际设备通过。父页面 Back 与最终审计仍待 main 报告。

Share 截图中的 `Loading...` 是资源归属者的通用 `busy()` 字幕，不是 WK/anchor ready 信号。`ResourceBridge.present` 有意等待 ActivitySheet 的实际完成；`busy` 与 presentation-pending 必须在该整个区间保持设置，以保护 Back 与重复操作。该字幕现在要求实际当前 `readID` 以及 busy。打开系统保存/分享窗口不会将已显示内容标记为加载中。读取完成/失败仍负责结算读取字幕；原生 WK 加载继续使用其现有挂载 spinner 与 `onLoaded` 回调，不添加新的合成 ready 事件或错误抑制。

五个新增生产回调回归覆盖：GUI 准备后完成的延迟读取；保存与分享 pending/取消完成期间原生操作/Back 锁保持活动；当前读取期间上一 generation 的 anchor 回调；以及失败读取结束其字幕而不准入 ready WK。此后续仅改变资源状态条件与测试读取屏障；不改变冻结 anchor、路由、布局、渲染器选择或 API。

Loading 反馈冻结检查：**118/118** 个聚焦测试与两个授权合成引擎文件中的 **5/5** 个测试通过；完整 NSH tsc 通过。此后续未改变任何 Swift 或生产导入/导出/入口点，因此未重复 SDK 编译与 dead-code。这些合成回调结果仍与上面 main 的 ec8c465f 实际 UIKit 取消/Back/源码模式证据分离；后续字幕修复仍需其自身重建的 UIKit 运行。

Main 随后用该字幕修复重建并运行了 `c4ca7e88`。已加载全屏 WK 内容没有 Loading 字幕；真实 ActivitySheet 以 567 字节 HTML 原件打开，实际截图与 AX 均显示 Share 待处理期间无 Loading。外部点击取消恢复了全屏 Back，并成功返回。证据：本地证据记录，包括 `share/settled.png`。这取代了上面较早的字幕等待 UIKit 状态，但不将接受扩展到全局连接/pre-attach 撤销时序。

ec8c 的父级 Back 也返回了其启动器。其最终原生有界审计保留在 本地证据记录：journal 长度 48，原始索引文件读取一次，GUI 清单读取一次，长 UI 会话中三个 HTML 条目与 237 次 stat 读取。这些捕获/请求计数不建立精确原始租约释放；那仍需其自身生命周期证据。

通用 `preview: unsupported` 描述的是系统文件呈现器，而非专用文本/源码/HTML/SVG 渲染器。回退现在根据当前内容身份与所属渲染器选择：当前文本/源码或 SVG 且 GUI 匹配时不添加重复的通用失败。不支持的二进制/媒体保留它。读取错误、HTML/WK 错误、GUI 错误、过期联系人状态与原生保存/分享权限失败保留各自可见路径。实际 props 测试在 HTML、非 HTML 文本与联系人文本上使用不支持的元数据，在真正的二进制/图片/PDF/视频/音频上使用不支持，并注入读取/WK/保存失败。

内联 HTML 源码/全屏使用与 Web 移动端相同的图标操作与现有已翻译无障碍标签，每个都具有 44 点原生 Button 最小值。内联操作容器具有明确的完整可用宽度；源码/全屏与原始原生操作占据独立行，通用操作行会换行。相同的有界换行适用于非 HTML/联系人操作。全屏头部操作保持紧凑。不删除或引入任何操作或 locale 键。实际 props 测试验证布局输入与控件语义；main 的 ec8c465f 运行还额外确认上述 HTML 场景的 402 点几何与实际全屏保存/分享可达性，但不将该裁决扩展到未测试文件类型或完成的保存/分享投递。

## 连接清除与父级生命周期

连接 ID 清除使用两个生产资源页面注册的 `retireForConnection` 端口。全局 effect 仅在 `untracked` 下调用 `resourceConnectionClear.clear()`；它不 await 或延迟原生 Host 权威撤销。每个捕获 owner 在准入时同步撤销其 reader。clear 捕获路由对象身份与单调递增的退出 generation。精确退役（包括同一 fullscreen Dialog generation 的实际 `onClose`）必须在用 `setRoutes` 移除捕获路由之前完成。较晚的连接切换会取代较早的完成，包括较新事务拒绝时。捕获之后打开的路由幸存；被较新切换捕获的路由属于该较新事务。没有注册资源门时，原始同步 `popToRoot` 行为保留。没有其他导航路径获取异步门。

被拒绝的退役保留原始资源页面/错误/重试与精确 owner/作用域；其重试按钮重试当前连接清除事务，而不是弹出单个页面。成功的同级门保持退役，绝不恢复读取权威。重试不会选择旧连接，也不会构造替换 reader/挂载。注册清理检查精确 owner 身份。生产父级测试针对响应式 `app.connection` ID 执行从 `application.tsx` 提取的连接 effect，同时使用两个真实资源页面辅助程序与真实 viewer/退役控制器。它覆盖待关闭、拒绝/重试且仅一次读取、全屏陈旧/实际 onClose、双切换与较晚路由，以及较早成功被较新拒绝门取代。合成 JS signal/原生端口不证明 UIKit 或真实 Host 行为。

`application.tsx` 将 `ResourceFilesPage` 与 `ResourcePreviewPage` 作为两个现有路由的实际根返回。它们共享的私有页面拥有 `popOnBack=false`、`popOnSwipe=false`、捕获的资源退役端口，以及 pending/error/retry 状态。原生 Back 与原始 Browser Close 都经由该父级；只有在退役成功且同一路由仍为当前之后才到达 `nav.pop()`。直接预览保留其现有主体控件并使用其原生头部作为 Back。全屏退役同样等待该 Dialog generation 的真实 `onClose`。一次关闭失败会保留旧页面、ticket、回执与重试；它绝不创建新作用域/挂载。

Browser 的作用域边界直接拥有其子文件归属者，避免为同一 Files 条目出现两个独立退役边界。作用域不匹配会立即使归属者的读取权威检查失败。边界在等待捕获退役时保留旧显示根；退役失败会阻止作用域采用，直到显式重试。初始即过期的继承联系人回执仍不构造 reader/effect，并保留现有 descriptor-expired Close 条目。无 WK 的源码/文本不添加 HTML 关闭操作或人为延迟；其原始租约清理/待处理系统呈现仍被归属。

页面主体与 Each-item 主体应在其归属构造函数中构造一次，然后再放入原生 `NavPage`/View children getter。在这些响应式 getter 内重建主体可能在退出反馈变化时重新创建 reader。原生 signal setter 保留其接收者：`changed: value => state.set(value)`，绝不用分离的 `state.set`。viewer 清理在异步精确退役继续之前仅断开显示订阅者。处置后，迟到的输入更新不能准入另一个挂载。租约清理使用捕获的所属租约回执，而非读取已销毁的内容 signal；GUI/状态发布者与排队 effect 检查其显示/权威生命周期。正常路由/作用域移除等待公开退役结果；清理是回退手段，不是移除未完成根的许可。

`resource-html-production.test.ts` 现在让两个真实页面辅助程序经历 rejection、延迟关闭、重复 Back、重试、作用域撤销、陈旧 generation 关闭与父级根处置。其 signal 边界拒绝未绑定 setter 以及根销毁后的写入/读取。它还验证应用直接消费这些辅助程序。`resource-navigation-ui.test.ts` 在真实 NSH 合成无头引擎中执行这些生产辅助程序，并断言一次读取、无提前释放、失败保留与租约关闭 ACK 后 pop。它建模文本/系统租约退役，而非 WK/物理 UIKit。现有两个 `resources-ui.test.ts` 测试保持不变，覆盖源码/Markdown 返回、联系人刷新失败、描述符过期与 Close。只有这两个聚焦合成引擎文件被授权用于此修复；真实 WK/设备/Host 验证仍归 main。

## 独立的实际 UIKit 全局清除载体（仅构建）

`tests/resource-global-clear-uikit/README.md` 定义了一个独立的默认关闭合成载体与精确的仅 main 操作/读回。`scripts/build-resource-global-clear-uikit.mjs` 创建唯一工件，不修改 `resource-page-uikit`、ec8c465f、其当前构建器或生产 owner 代码。它提取实际 `application.tsx` 连接 ID effect，调用未改动的 `createResourceConnectionClear`，并挂载实际 `ResourcePreviewPage`/NavStack/NativeAnchor/ResourceBridge。不声称完整 AppRoutes。

仅限 fixture 的 UIView 载体在包含 UIKit 控制器实际挂载之前扣留原始 anchor 的 UIView。它在插入前撤销内存回执、改变连接 ID、通过实际注册退役端口观察准入，然后更新作用域/添加较晚路由。关闭意图加 applied ACK 释放原始 UIView；实际 UIKit 驱动 attach/opening/dismissal。不伪造任何生产 anchor 状态或生命周期完成。预览与源码模式全屏均可由操作者访问；双开关变体通过同一生产 clear 验证较晚 C 路由保留。

元数据 journal 容量为 64，仅固定枚举与数字弱控制器/generation/attempt/路由 token。实际组件事件被透明观察/转发；实际租约移除在 ResourceBridge.release 处观察。只读 UI/原生处理器与 `Documents/global-clear-audit.json` 即使模态框卡住也能提供读回。任何缺失阶段、门错过、失败、进入后台或缺少真实完成均为未决/失败，绝不是构造的 PASS。构建 manifest 与 `check-build.mjs` 验证精确 effect、未改动的 Swift 生产前缀、两个显式测试适配器、能力允许列表与冻结 SDK/bundle/可执行文件哈希。构建/类型检查/链接/签名与工件验证不构成实际 UIKit 验证；main 必须运行此独立载体。不涉及 Host、凭证、网络、Git、依赖安装或 agent 设备操作。

仅构建交接：`.nsh/resource-global-clear-uikit/2026-11-07T23-45-31-091Z-05f2b824/ResourceGlobalClearUIKitFixture.app`，bundle ID `example.nsh.resource-global-clear.run-05f2b824`。冻结 TS 类型检查、完整实际 SDK Swift 类型检查/链接、ad-hoc 签名/验证、整个 NSH tsc 与 `check-build.mjs` 均通过。验证器报告 `actualUIKitValidated: false`、`installed: false`、`launched: false`；未发生引擎运行。Manifest 为同级 `fixture-build.json`，`changedAfterSnapshot: []`。已检查现有 dead-code 基线；未报告新的载体/生产 seam 发现。Main 应运行全新预览与源码场景，在显式 arm 后使用实际全屏进入，然后保留有界审计与 AX。这些构建结果均未将全局撤销时序提升为实际设备 PASS。

### Fixture 命中区域后续（05f2b824 → 0882ce12）

Main 实际安装了 05f2b824 并观察到应用 AX 名称 `Synthetic Global Clear QA`。Enable 位于 x=8/y=8、高 17pt，处于系统状态/面包屑 UI 之下；点击其中心返回了 HistoryProductionQA。控件保持禁用，审计仅包含进入后台，进程保持存活。Main 未打开资源或进入全屏。本地证据记录 与原始工件仍为 **fixture 命中区域红色**，不是生产全局/pre-attach 失败或崩溃。

独立 fixture 现在使用公开响应式 `nsh.safeArea` 边缘为其根添加 padding。其工具栏有两行、每行两个固定 44pt Button（含间隙/padding 共 112pt）、完整无障碍标签与未改动 testID/回调。NavStack 仅以 min-height 零占用剩余空间。生产页面/Dialog 样式、门、anchor 与回调均未改动。fixture 的 Open 按钮同样具有 44pt 最小值。四个回归测试对实际 fixture TSX 求值：402×874、320×568 与 844×390 下的静态布局约束，以及 enable/audit/arm 调度与初始禁用门。这些是静态模型/回调检查，不是实际 UIKit 帧测量。

新的仅构建交接：`.nsh/resource-global-clear-uikit/2026-11-07T23-59-22-730Z-0882ce12/ResourceGlobalClearUIKitFixture.app`，bundle ID `example.nsh.resource-global-clear.run-0882ce12`，同级 `fixture-build.json`。四个回归、整个 NSH tsc、冻结 fixture 类型检查、实际 SDK Swift 类型检查/链接、签名/验证与 `check-build.mjs` 均通过，无源码漂移。八个冻结生产输入（resources、route factory、retirement gate、viewer/state/native adapter、ResourceHTMLComponents 与 ResourceBridge）的 SHA256 与 05f2b824 相同。已检查 dead-code，无新 fixture/seam 发现。此归属者未执行安装、启动、引擎/Host/设备/Git/依赖或付费操作。Main 必须先检查新的安全区/44pt AX 帧，而不是复用旧点击坐标；实际全局/pre-attach 接受仍未验证。
