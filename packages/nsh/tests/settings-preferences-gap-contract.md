# Preferences 移动端缺口与归属交接

## 当前源码证据

MobileSettingsTab 将 `MOBILE_SETTINGS_PAGE_SLUGS` 传递给共享 SettingsView。这是页面允许列表，不是单字段允许列表。`GCodePage` 提供独立的 appearance/chat `visibleSettings` 列表；`GCodeVisualSettings` 进一步应用移动端与运行时条件。

| 当前 Web 移动端字段 | 原生消费者 / 剩余缺口 |
| --- | --- |
| 主题模式、浅色/深色主题、语言、代码字体、时间格式 | 现有 appearance 与 i18n 根消费者 |
| 界面字号 | Web 移动端隐藏此行；原生 appearance 已消费它 |
| 代码字号 | 设备本地暂存数字字段 -> 冻结 device-appearance 单例 -> 唯一 appearance 根 -> Chat/Thought/raw-tool/Diff 样式 |
| 间距 | 规范 appearance -> nativeDensity 消费者；元数据声明 appearance；本批次布局未变 |
| 编辑器字号 | 设备本地 Skills instructions/supporting-file Inputs；元数据为 skills-editor |
| 文件编辑器键位映射 | 设备本地 Default/Vim radio 选择与重开持久化；移动端文件表面保持只读，桌面编辑器行为不是移动端缺口 |
| 终端字号 / 输入栏偏移 | 运行时特定 Host 偏好；此变更不引入原生终端或 composer 偏移 |
| 周起始日 | 规范 appearance 通过 editorWeekPreference 验证；TaskEditor 日历消费它并跳过冗余 settings GET |
| 侧边栏品牌 | Prefs 消费带传输作用域的本地适配器与 Native 持久 transportID；缺失 ID 仍显式不可用 |
| PWA 安装名称/方向 | 条件 Web 能力；仅原生 Host 行不实现原生 app 命名/方向 |
| 移动键盘调整大小 | 仅 Host 的浏览器视口设置；成功缺失 Host 字段默认为 native，独立于 Web 启动 resize-content |
| iOS 原生 UI 开关 | 通过真实单例适配器保存的设备兼容标志，独立于 Host ready/receipt ready；不关闭 NSH 原生 UI |
| 匿名使用报告 | Host 可保存 Boolean，成功缺失读取默认为 false；Native 客户端更新报告仍未接通，本地诊断不是其消费者 |
| Transcript 缓存清除 | 设备缓存消费者调用 state.clearHistoryCache -> 现有根 historyCache.clear；已确认操作、本地 flight、显式重试 |
| 渲染模式、reasoning、thinking collapse、TPS、会话 Goal | 现有 appearance/transcript/Chat 消费者；此变更未触碰 Goal |
| 会话标题刷新、问题委托 | Host 运行时设置 |
| Subagent prompting、用户折叠、持久草稿 | 现有设备偏好存储与生产 Chat/transcript 消费者 |
| Follow-up 队列/steer | 现有 appearance 根 -> application createChat 依赖 -> 捕获 prompt 投递；偏好元数据现在正确声明 appearance |
| Diff 布局 | 规范 appearance -> Composer/history/project 入口 -> nativeDiffLayout -> NativeDiffDocument；元数据现在声明 appearance |
| 会话消息传输 | 规范 auto/ws/sse 解析与 createChat getter 已接线；原生 WS 归属者仍在完成其契约，因此元数据仍未接通 |
| 输入拼写检查 | 402×874/DPR3 的实际外部 Web 显示此设置；原生消费者仍缺失，见下方证据与 seam |
| 终端快捷按键 | Worktree 源码在移动端隐藏此项；此行不声称任何外部捕获证据 |

## 已在 preferences 归属中实现

Follow-up 现在声明其现有 appearance 消费者。它仍默认为 queue 并保留两个 Host 枚举值。现有 Chat 回归测试覆盖 busy/idle、捕获投递、编译失败、不确定发送、重启与重试。未改变任何 Chat 或 Goal 源码。

在 dispatch preference PUT 之前，页面通过 `settings-preferences-receipt` 与现有 `openDraft` Storage/CAS lane 持久化回执。网络准入要求成功持久写入。分区键包含已保存连接 ID 与授权 ID，排除瞬态 Host 租约与 URL，并由 appearance/chat 设置页面共享。没有授权身份的旧版连接不能启动 journaled Host 写入。只有被接受的事务响应才将回执标记为 acknowledged。如果同 Host 租约替换导致旧操作/请求栅栏在进入 PUT 后拒绝迟到 ACK，它保持 unknown。GET 相等绝不是操作回执，不能认证或清除 unknown。settings 路由没有持久操作身份/去重或原子拒绝契约，因此进入 PUT 后的响应失败不被视为安全重放许可。对已 dispatch 待处理回执的 Save 与 Retry 仅发送 GET/application，绝不发送原始 Host PUT；成功的 acknowledged 恢复要求为后续编辑再次显式 Save。主题选择与模式 PUT 使用同一 dispatch 边界。

Chat Render Mode、Message Transport 与 Assistant TPS 直接从其控件回调使用此回执边界。编辑立即显示；每个 PUT 恰好携带一个字段，下一个请求等待 ACK、匹配 GET 与 appearance 应用。重复编辑仅在未发送期间合并。失败或已退役操作会停止队列；剩余编辑留在页面草稿中，读取回或重连时不自动重放。设备字段、数字/文本输入与其他 Chat 草稿保留其现有 Save 边界。

同一归属者另行使用与精确输入对象绑定的内存能力证明 prepare 尝试确实未发送。prepare 在其 Storage 写入之前创建该能力；页面在调用事务之前同步调用 enterPut，消费未发送证明。因此，prepare 写入失败或等待 prepare 时 lane 退役都有安全清理路径：cancelUnsent 通过同一 CAS lane 序列化持久清除，然后才清除页面待处理状态。所有已提交与较新编辑保持脏，任何新 PUT 之前都需要单独显式 Save。清理失败保留证明、回执与脏状态，提供显式 Retry 并阻止交接/离开。它不能仅为了解除导航阻塞而被转换为 unknown 交接。

不持久化任何 preparing/unsent 标记。重启或转移的归属者没有能力取消已恢复的 unknown 记录、进入/重放其 PUT 或从匹配 GET 认证它。一旦调用 enterPut，cancelUnsent 即拒绝；陈旧 owner 与陈旧同值输入对象也不能取消较新尝试。已知未发送清理是本地 Storage 操作，不清除无关缓存、草稿、凭证或 Host 状态。

仅 ACK 绝不清除已提交值或脏修订。acknowledged 回执必须针对新 GET 通过 settingsPreferenceReadbackMatches，然后执行现有 appearance 应用与持久 owner/CAS 清除。检查比较每个规范化已提交 Host 字段：有限数字遵循相同客户端/服务器舍入，Boolean/枚举保持精确类型/值，每个已提交主题身份字段必须匹配且活动调色板一致。缺失值不是显示默认值。只有三个显式 Host 语义允许缺失：空 pwaAppName 覆盖被清除，pwaOrientation=system 与 mobileKeyboardMode=native 是 Host 格式化器默认值。显示品牌名称绝不作为已清除覆盖持久化。Unknown 回执绝不进入此验证路径；相等 GET 仍不能确认它们。

被过滤、以不同方式应用或缺失的值保留 acknowledged 回执与原始已提交脏值，报告 settings.preferences.native.notApplied，并暴露仅 GET 的 Retry。不发布 Saved 通知，PUT 绝不重复。回执恢复以原始修订重新填充缺失的已提交草稿，同时保留/重盖较新的未发送修订，因此关闭/重开不会丢失原始期望值或擦除较新的 ABA 输入。匹配 GET 与成功 appearance 应用后，只有未变更的已提交编辑修订被清除；较新的同值 ABA 保持脏。本地代码/编辑器/键位映射发布保持独立确认，绝不包含在 Host 验证或回执 patch 中。

ACK 确认还向 refreshNativeAppearance 提供精确的 operation/receipt/journal-current 回调。存在已挂载根时，createNativeAppearanceSync.refreshAfterCurrent 捕获该根的 scope/generation，加入任何已在运行的 flight，再次检查捕获权威，然后为确认调用之后发起的读取使用原始 refresh 单 flight。它在 refresh 之后也再次检查权威。已读取 fontSize=100 并延迟应用的旧 flight 不能满足后续 ACK/GET=125 确认。正常 refresh、其 Promise 合并、pause/rebind 与 hold/resume 语义不变；不添加第二个 store 或并行 settings 读取器。缺失根保留其既有 no-op fixture 契约。新读取失败保留 ACK 回执与已提交脏值，并允许仅 GET 重试，不重复 PUT。

GET 或原生 appearance 失败保留 acknowledged 回执；已 resolve 的 refresh promise 若带有 appearance 错误 signal 仍算失败。待处理回执使 Back/swipe 经过护栏，护栏在允许导航之前执行持久交接。交接递增其自身持久 transfer 修订，同时保留精确原始 patch、已提交值、编辑修订、操作修订与 acknowledged/unknown 阶段。只有在成功交接之后，Back 才询问较新的未发送编辑。已受回执保护的已提交值不会被标记为可丢弃未发送编辑。Discard 仅影响那些较新编辑；它绝不清除回执。Storage 交接失败会使页面、回执与编辑保持完好，且不调用 onBack。

当其 ACK 被栅栏排除时，Unknown 仍没有终止解决协议，UI 声明它不会重发。这不再把用户困在页面上：关闭/重开、其他设置页面与进程重启会保留 unknown，且零 PUT 重放。acknowledged 回执可通过 GET/application 与持久清除恢复。新回执模块复用 openDraft 的真实按键序列化 Storage/CAS 与 owner 转移，与 features-receipt 一样；它不创建并行全局数据存储。其模块级 map 仅持有活动 owner token，并在关闭时仅当 token 仍拥有该身份才移除。持久数据具有允许列表 settings/theme patch 与经过验证的枚举/数字/编辑修订；不接纳凭证或无关草稿/缓存数据。features-receipt 的路由解码器仍限于 Bot/plan 路径，未被拓宽。

每个异步 dispatch/恢复/交接捕获其回执 owner。来自已处置或已被取代 owner 的迟到操作不能确认、清除或退役较新 owner。保留的已覆盖导航页面在激活时显式重新获取同一授权分区；restore 将其幸存未发送编辑重盖在存储的操作修订之上，防止 ABA 丢失。它绝不将旧请求重新绑定到新 owner 或 Host lane。

Preferences 为 dirty/busy/confirmation/pending-receipt/restoration 状态发布现有 `onCollectionNavigation` 契约。返回到初始值会移除普通未发送草稿条目；编辑仍待处理字段会保留其修订，使恢复不能擦除较新输入。本地缓存 flight 或 Host 写入期间 Back 被阻塞，并在交接/确认周围检查其捕获操作与 journal owner。现有 unknown 消息保持显式；ACK-not-applied 消息在全部十个 locale 中有翻译。Discard 仅标记未发送编辑，持久写入失败使用现有 save-failed/changes-retained 反馈。

缓存清除在确认前捕获 `props.clearHistoryCache ?? state.clearHistoryCache`。生产默认是原始根单例，绝不是另一个缓存或 Host PUT。确认与清除具有包含在导航保护中的本地 busy 标志。成功/失败反馈属于已挂载页面；Host 租约变化既不取消也不重试本地 flight。失败保留缓存归属者的持久清理 journal，并暴露会再次确认的显式重试。不存在自动清除循环。页面处置抑制迟到 UI 反馈，但不取消单例正在进行的清理。它不清除草稿、待处理队列、附件、设置、凭证或活动 Chat 权威。

### 设备本地代码与 Skills 编辑器字号

Preferences 数字行直接读取 `deviceAppearance()?.codeFontSize`。Unknown 保持空白并禁用，包括 Reset；元数据的初始 100 不是读取回退。只有冻结单例的成功空 Storage 读取才提供 100。冷页面读取与显式读取重试委托给其现有 loadDeviceAppearance；Preferences 不直接读/写 Storage，也不构造另一个设备 store/root。唯一 NativeAppearanceSync 根仍将发布值投影到 current.codeFontSize 与实际 Chat/Thought/raw-tool/Diff 消费者。

代码字号输入暂存脏值。Save 仅接受 50 到 200 的非空整数，在写入前验证适用的混合 Host patch，并调用原始 saveDeviceCodeFontSize 单例。代码字号被显式排除在 settingsPreferencePatch、每个 Host PUT 与 Host 回执之外。已知先前值与较新暂存值在读取或写入失败后幸存。冷读取失败有本地化 unavailable/reload 反馈与显式读取重试；写入失败保留草稿并重试 Save。成功本地发布仅清除该字段未变更的编辑修订，包括跨 Host 租约续期；较新的同值 ABA 编辑保持脏。成功本地保存还会清除先前本地读取/写入反馈。

保存顺序为设备代码字号、设备编辑器字号、现有设备 Chat 字段，然后新 Host 变更或待处理 Host 恢复。设备失败在开始新 Host 写入之前停止并保留剩余混合草稿。当本地保存成功但 Host 保存/GET/apply 失败时，每个本地行报告其自身已确认保存，同时 Host 错误/回执保持可见。当 Host 回执为 unknown 或 acknowledged-but-not-applied 时，Save 可以提交新的本地字体编辑；这不会清除 unknown 或重发 Host PUT。续期租约不能使旧混合保存 dispatch 其捕获的 Host patch。本地写入 busy 在 lane 替换后仍保留以保护重复保存/返回；每个字段有其自身编辑修订 CAS，因此较新的同值 ABA 编辑保持脏。隐藏/已处置页面回调不能编辑/保存任一字体字段。现有视口可见性、渲染器与回执 prepare/unknown 逻辑不变。

编辑器字号直接读取 deviceAppearance.editorFontSize；unknown 为空白并禁用 Input 与 Reset。成功缺失记录或仅含代码的旧版记录读取提供 13，绝不是失败/损坏读取。非空有限草稿使用 Web 的舍入后 clamp 到 9–32pt，整数步长 1；Reset 暂存 13，只有显式 Save 才持久化。两个字段位于同一 device-appearance-v1 记录与单例串行 lane：编辑器写入保留代码，代码写入保留编辑器，读/写失败保留先前快照。冷读取/重试使用现有 loadDeviceAppearance 端口；不添加第二个 root、store、每编辑器 Storage 或 GET。Host sanitizer 仍排除 editorFontSize；仅本地保存产生零 Host PUT，本地值绝不进入 Host 变更回执。

元数据仅为 editorFontSize 声明 skills-editor 消费。两个现有可编辑 Skills 输入（instructions 与 supporting-file 内容）通过 SettingsInput.inputStyle 使用 nativeEditorTextStyle，在同一 Input 上改变 fontSize 与 lineHeight=1.5×pt。Mono 字体族遵循规范 appearance；codeFontSize 百分比、UI 大小与 density 不重新缩放编辑器点值。只读 Skills TextView 仍是代码消费者。DedicatedMobile 的实际 MobileFilesSurface 是只读预览，没有 CodeMirror、Vim 或文件写入入口：桌面 FilesEditor/Vim 实现不是移动端对等要求。生产 prop 回调测试保留输入 value/onChange 且仅构造一个 Input；UIKit 焦点/选择/IME 行为仍需 main 归属者的引擎/设备验证。

### 设备本地文件编辑器键位映射

共享 Appearance 设置在移动端暴露 Default/Vim radio 选择并在本地持久化，而其编辑器行为仅由桌面 FilesView 消费。原生元数据是 device-preference，不是原生 Vim 支持。两个真实 Radio 保留带标签的 AX 透明父 View，使用现有十语言选项键与 nativeDensity 间距，且绝不创建编辑器、编辑菜单或预览 effect。Unknown/无效值保持未选中；Input/Reset 在成功记录读取之前禁用。Reset 暂存默认值，显式 Save 是持久化边界。

fileEditorKeymap 与 codeFontSize/editorFontSize 共享现有 device-appearance-v1 单例与串行 lane。成功且无键位映射的旧版读取提供默认值；无效枚举、损坏读取与失败保留先前值。每次写入都会重读/合并所有三个键，每个暂存字段具有独立修订 CAS 与部分成功反馈。保存顺序为代码、编辑器、键位映射、现有设备 Chat 字段，然后 Host 写入/恢复；键位映射保存失败会使已保存字体保持确认并保留剩余草稿。本地枚举被排除在每个 Host patch 与变更回执之外。显式读取/保存重试、隐藏/处置与租约替换保留相同准入规则。在 unknown Host 恢复期间保存它既不清除回执也不重复 PUT，即使 GET 值恰好等于 Host patch。

## 持久传输身份与品牌集成

原始连接记录 ID 在直接/Relay 替换之间保持可编辑，绝不是品牌分区。Swift ConnectionEditorRecords 现在在同一原子 Keychain 记录中拥有精确传输元组到不透明小写 UUID 的有界持久映射。直接规范化复用 origin；Relay 配对与映射共享 RelayConfiguration.canonicalAddress，保留其精确路由路径与 serverID。凭证/公钥/授权/租约轮换不改变传输身份。删除记录会保留路由映射，因此在新记录 ID 下返回该路由会恢复同一 bucket；容量 4096 拒绝新条目，不逐出/复用。

仅旧版解码不签发身份。缺失映射且无传输 ID 是兼容的；ConnectionStore 在发布任何快照之前原子填充它。Null/损坏/重复/非规范/不匹配映射会失败，失败迁移或后续提交绝不暴露临时 UUID 或改变选中/凭证记录。现有授权退役提交逻辑保持在同一路径。只有 transportID 被添加到 publicValue；元组与凭证保持私有。TS Connection 与 connectionSnapshotFrom 验证可选字段，将缺失保留为 unknown，并由元数据保存与 Connect 替换采用使用。仅向输出快照添加固定合成 fixture transport ID；runtime.request 与 expectedHost schema/准入不变。

Prefs 现在实际使用 openSidebarBrand 及其初始捕获 transportID、捕获 operation.scope/current、app.runtimeScope 与 currentTransportID。成功缺失记录确认 GCode；不导入任何旧全局或 Host 品牌。空/纯空格字符串幸存，仅在保存时做 UTF-16 slice(0,64)。读/写错误保留先前值/脏值并提供显式重试。每个成功本地字段仅清除其未变更的已提交修订。作用域变化退役句柄而不将其草稿重新绑定到另一 bucket；迟到的已 dispatch 磁盘写入只能到达其原始 bucket，且不能发布 Saved、清除脏或 dispatch 旧混合 Host patch。同传输租约续期读取持久原始 bucket。不添加原生侧边栏品牌消费者或并行表单/store。

## 设备可用性独立于 Host 就绪

独立 oracle 识别了旧生产门：所有字段位于 state.ready 下，且 disabled 还要求 receiptReady，因此冷 Host GET 失败会隐藏/阻塞已加载的设备排版。新生产回调回归先在缺失控件与 Save 被阻塞处失败。所属 Prefs 现在从实际 Host 就绪加上仅三个 device appearance 键与 device iOS 标志计算可见字段 ID；它绝不在 unknown Storage 结果上提供其元数据默认值。

这四个字段使用页面/操作有效性、其实际确认本地快照与本地 flight/确认准入进行编辑/Reset/读取重试。当 Host lane 不可用时，仅本地保存通过现有 save work 函数与过滤后的设备快照运行相同原始验证、单例 setter 与修订 CAS。它不使用 state.perform 的 busy 门、不调用 restoreReceipt、不读取/准备/确认/清除 Host journal、不发出 GET/PUT、不改变 Host ready/busy，也不覆盖 Host 读取错误。本地错误有独立反馈与显式本地重试。本地提交 flight 在租约续期期间阻止重复 Save/Back，而新的有效 lane 可以暂存较新编辑；此 flight 在 Host 恢复之前释放，因此旧的待处理 PUT 不能阻塞新 lane 的原始仅 GET 恢复/Back 契约。其每提交身份防止旧 finally 清除较新本地 flight。Host 与品牌可用性保持在其原始门下；不为它们制造任何权威。

生产测试覆盖冷 Host GET 失败且代码/编辑器/键位映射为非默认值并独立 iOS Save；Storage 读取失败无默认写入，随后显式本地重试/Reset；设备写入失败保留先前值/草稿与 Host 错误；待处理 journal ready promise 在本地保存期间零 journal 方法调用；appearance 错误且无脏输入保持 Save 禁用。现有本地部分成功、租约/ABA、unknown/no-replay、回执持久性与 Back/交接测试保留在累积套件中。

## Appearance 根读取器替换

独立 fixture 归属者的 a881 重放建立了源码路径，而不是每个旧设备拒绝审计条目的精确原因。根曾在后台作用域撤销时捕获 null 作用域请求，然后在同 Host 恢复时调用 core.rebind 而不替换其 settings/themes 闭包。真实 NativeAppearanceSync + 响应式 effect + 实际 bindRequest + 严格合成 expectedHost 回归复现了缺失/不匹配作用域与丢失恢复 appearance。

根现在显式观察 app.runtimeScope，并将稳定 Host/URL/授权/传输身份与运行时 generation/租约区分。非活动/缺失权威暂停现有根，不捕获 null 作用域读取器。有效同 Host 权威调用 core.rebind(false,{scope,readSettings,readThemes})；两个读取闭包绑定捕获的新回执，核心以新原生修订恢复其规范先前值，每次 refresh 捕获其读取器对与 generation。Host 身份变化仍清除作用域。原始 rebind/hold/resume 调用保持其读取器，除非提供显式同 Host 替换；跨 Host 替换拒绝。Rebind 退役旧 ACK 新鲜度屏障与迟到读取/应用，writeRevision 仍栅栏先前用户操作，而不是用新回执签名它们。

唯一原始 30 秒计时器保留；timer/reconnected 回调在 refresh 之前检查其捕获读取器身份、回执、epoch 与 Host。集成测试确认同 Host 恢复时无 null 规范发布、保留设备比例与 Prefs 草稿、仅使用新租约的立即与计时器 settings/themes 读取、已取消旧计时器零请求，以及 50 个当前计时器回调合并为一次 settings/themes 读取。单独的延迟 apply/ACK 屏障测试证明旧 owner 退役而恢复根发布新值。严格 fixture 准入未放宽。实际 UIKit/后台与新的审计 rejected=0/mutations=0 仍由 main 验证。

## 仍需的精确共享 owner seam

1. main 归属者已在 `settings.tsx` 中安装 appearance/chat 导航转发适配器：

   ```tsx
   <SettingsPreferences {...props} onCollectionNavigation={next => {
     collectionNavigation.set(next);
     props.onCollectionNavigation?.(next);
   }} />
   ```

   现有 NavPage 在 popOnBack/popOnSwipe 中消费 `collectionNavigation().blocked` 并委托被阻塞 Back。此变更仅读取该适配器，不覆盖 settings.tsx。纯测试覆盖护栏发布与真实生命周期替换，不覆盖 UIKit 手势执行。

2. Diff 已接线：appearance 携带已验证 `diffLayoutPreference`，Composer/history/project 入口将其传递给 NativeDiffDocument。nativeDiffLayout 将 inline -> unified、side-by-side -> split，并使用 Web 视口阈值 1100pt 与实际新增文件元数据做 dynamic 翻译。偏好元数据现在声明 appearance；聚焦测试将三个 Host 值往返到该真实消费者。

3. Cache 已通过 main 归属者的 `state.clearHistoryCache` 导出与缓存归属者现有 `clear()` 实现接线。Preferences 仅拥有确认、本地 flight 与反馈。其注入测试端口绝不调用真实设备存储。此变更未清除任何真实缓存。

4. Transport：main 已添加规范 auto/ws/sse 解析（缺失 -> auto；无效 -> null）与 createChat getter。原生 WS 归属者正在完成真实会话传输契约。在该归属者确认其实际生命周期/失败契约稳定之前，保持元数据未接通；Relay 的内部 WS 载体不是会话 WS 对等的证据。此 patch 不改变任何传输渲染器、bridge 或 stream 源。

5. 代码字号已接线到冻结 device-appearance 归属者及其真实根消费者；元数据声明本地 appearance，Host 写入仍被禁止。Spacing 声明实际 nativeDensity appearance 消费者。终端字号为仅 Host，具有准确 terminal-surface 描述；不添加 Terminal 菜单或原生消费者。

6. 周起始日已接线：规范 appearance 使用现有 editorWeekPreference 验证器，缺失值选择 auto，非法快照拒绝，因此 appearance 保留其先前快照/错误。TaskEditor 消费根值并在存在时跳过冗余 GET。元数据现在声明 appearance，三个值在聚焦测试中往返到 editorCalendarPreferences。

7. Designer 拥有 `settings-preferences-fields.tsx` 的 render-mode 卡片、transport 分段与 diff radio；main 拥有其 JSX/fixture 集成。此 patch 不修改该展示模块，也不替换其渲染器接线、可用性、disabled、active 或 current 契约。回执/保存/返回/加载仍归页面所有。

## 外部移动端拼写检查证据与原生消费者 seam

较早的无条件“在 Web 移动端隐藏”声明被撤回。main 归属者在 本地证据记录 的只读外部捕获记录宽度 402、高度 874、DPR 3、深色/zh-CN。其 `chat.txt` 无障碍树明确包含按钮/radiogroup “在文本输入框启用拼写检查”（button ref 270，radio 选项 271–274）。`chat.png` 验证窄屏页面顶部构图；提供的图片是视口截图，本身不显示下方拼写检查行。该外部目标在对等范围内。捕获未改变任何 Host 设置。

当前 worktree `GCodeVisualSettings` 仍以 `!isMobile && shouldShow('inputSpellcheck')` 门控该行。ChatSectionContent 在其 visibleSettings 列表中提供 `inputSpellcheck`，但不接受 appearance 分区的显式移动 prop。该差异的运行时/设备检测或已安装构建原因尚未确定。不得仅凭窄视口排除外部观察到的行。

main 原生输入消费者 seam，故意未在此 preferences patch 中实现：

- 规范 Host 键为 `inputSpellcheckEnabled`；Host sanitizer 接受 Boolean 值。共享 Web ChatInput 还有独立移动规则：`autoCorrect: isMobile ? 'on' : 'off'` 与 `spellCheck: isMobile || inputSpellcheckEnabled`。仅可见设置存在并不证明移动 composer 消费其值。
- 根 settings/appearance 归属者必须将已验证 Boolean 携带到实际 Chat `application.tsx` 的 Input（testID `composer`）与新会话 `new-session-page.tsx` 的 Input（testID `new-session-composer`），以及任何真实展开编辑器消费者。不要发出每输入/每按键 settings 读取，也不要在偏好变化时重置草稿/选择/IME。
- 已安装 NSH Input 类型暴露 `autoCorrect?: boolean`，描述为系统纠正；它不暴露单独 `spellCheck` trait。不要将 autocorrection 等同于 UIKit `UITextInputTraits.spellCheckingType`。在声明拼写检查完成之前，需要实际支持的原生 Input trait/bridge。明确其与移动 autocorrection 的关系，并通过该真实消费者测试编辑、切换、前台恢复与草稿保留。
- 此 patch 不添加拼写检查 schema 字段、伪造映射或授权 cache/P2 范围之外的新 UI。外部观察到的设置仍是 main 归属者的必需缺口。

## 验证边界

Transport/可用性/根后续最终验证：12 个聚焦非引擎文件 — 292 通过，4 个仅引擎用例跳过；生产严格 connection-editor Host 子集 — 10 通过，6 个其他用例跳过；授权退役 Foundation/原子测试与真实完整 iOS SDK 类型检查 — 14 通过。NSH tsc 通过。十字典对等 — 7 通过；生产翻译/渲染/Save 现在在聚焦套件中作为 10 个独立 locale 用例运行。Settings UI 审计对 Prefs 与 connection editor 通过，两个变更的合成 Host 文件均通过 node --check。离线 no-install knip 完成，报告 130 个未使用文件、797 个导出、613 个类型与现有 workspace 提示；无 local-compatibility/settings-preferences/appearance-core/connection-editor 发现。未运行引擎、设备、真实 Host、Git、依赖安装或模型。变更为原始 local-availability oracle 与 main 的完整 settings-ui/search/outer 引擎重跑及新 UIKit/后台审计冻结；纯/类型检查证据不能关闭那些运行时门。

剩余设置批次：Prefs 直接消费 localCompatibilityPreferences.openIosNativeUi。句柄属于活动页面操作；隐藏/处置/租约替换会退役它，新句柄重读同一设备键。Storage 默认值仅在成功加载后采用。失败/损坏读取显示 unknown 与显式读取 Retry；写入失败保留先前值与脏值，并提供显式 Save 重试。Font/keymap/Chat 保存保持其原始独立 lane。标志保存运行在 Host 写入/恢复之前，仅清除其捕获的未变更修订，单独报告本地成功，绝不进入 Host PUT 或回执。迟到的已退役写入可能物理到达其原始设备键，但不能发布、清除脏或 dispatch 旧混合 Host patch。保存此标志不安装任何 Tab/composer/键盘消费者。

Host 行保留原始验证、ACK 新鲜度与规范化 GET 验证。成功缺失默认值为终值 13、offset 0、PWA 覆盖为空、orientation system、浏览器键盘 native 与 reportUsage false。PWA 名称规范化与显式 Reset 仅清除覆盖；缺失 clear/system/native GET 值遵循现有三个命名 Host 语义。初始 Host 读取失败不渲染任何已确认默认控件；重试采用成功缺失值。Terminal/offset/PWA/键盘描述标识其适用表面；reportUsage 故意保持未接通用于 Native 客户端更新。三个本地 Chat 字段现在声明 device-chat。四个修正的搜索目标 ID 与 density 布局保留。

main 归属者的中间引擎运行报告 4 失败/29 通过，原因是缺失描述与 t().replace on undefined。纯生产翻译覆盖在实际 i18n.ts 实现中复现同一 TypeError：可选 description children 即使在 If 下也可能调用 t(undefined)。本地调用现在在翻译前检查键；五个新描述在全部十个字典中翻译。回归在每个 locale 中执行实际 t 与生产 Prefs 回调，要求非空描述与成功本地代码字号 Save 且零 Host PUT。未更改现有引擎测试或全局翻译器回退。

批次验证：八个聚焦非引擎文件（appearance-core、settings-preferences-production/core/receipt、settings-search-core、settings-preferences-fields，以及两个 local-compatibility 文件）— 202 个测试通过；UI messages.test.ts — 7 通过且十字典键对等；NSH tsc 与 settings UI 审计通过。离线 knip 5.80.0 以 --no-install 与仓库脚本 include 列表运行：130 个未使用文件、797 个导出与其他现有仓库发现；无 local-compatibility/settings-preferences 发现。其五个配置提示包括 NSH fixture 入口覆盖，因此不声称仓库干净。未执行引擎/设备/真实 Host/Git/依赖安装。Main 必须在冻结后重跑 settings-ui/search/outer 引擎文件与 UIKit。

新鲜度 P2：真实 NativeAppearanceSync + createNativeAppearanceSync + 生产 Prefs VM 回归先在旧延迟原生 apply 后复现 applied fontSize=100 而非 125。它现在观察发布 [100,125]，加入旧 flight 后恰好一次额外根读取，一次 Host PUT 与三个本地键的独立确认。第二个真实根用例覆盖新读取失败与后续仅 GET 恢复。核心测试覆盖旧 flight 之后 50 个确认请求合并、未变默认 refresh Promise 身份，以及 scope/pause/hold/owner 退役不允许新读取。最终聚焦验证：appearance-core、settings-preferences-production、settings-preferences-core、settings-preferences-receipt、settings-search-core 与 settings-preferences-fields — 181 通过；原生 tsc 通过。未运行引擎/设备/真实 Host 或依赖操作。

四个目标 ID 现在匹配实际 Web 注册表：padding -> appearance.spacing-density，pwaAppName -> appearance.pwa-install-name，pwaOrientation -> appearance.pwa-orientation，allowPromptingSubagentSessions -> chat.subagent-read-only-banner。四个新用例先在陈旧 ID 处失败；修正后，15 个 search-core 测试通过，包括实际生产 SettingsTarget JSX prop/回调求值进入真实实测导航辅助程序。仅 ID 改变；Host 字段、契约、消费者分类与导航归属保留。此回调证据不能替代 main 归属者的引擎搜索/显示运行。

移动键位映射步骤先复现 9 个失败，随后在 device-appearance-core、settings-preferences-production、settings-preferences-fields 与 settings-preferences-core 中通过 125 个测试，外加原生 tsc。它使用真实渲染器回调与仅合成 Storage；此归属者未运行引擎/设备/真实 Host。AX 语义位于父 View，因为 RadioGroupProps 没有 accessible 属性。不添加任何移动 Vim/编辑器行为。

后续仅 ACK 读回步骤先复现 6 个失败，涉及静默过滤/不同规范化的 ACK 与缺失比较，而 equal-GET unknown 仍被锁定。最终聚焦验证在 7 个 NSH 文件（上述四个、settings-preferences-receipt、native-editor-style 与 appearance-code-consumers）通过 158 个测试，原生 tsc 与 7 个 UI 字典测试通过。覆盖包括每个非本地字段对照真实 Host sanitizer/formatter、完整主题身份、Boolean/枚举类型严格性、舍入数字、缺失 PWA clear/default 语义、仅 GET 重试、Back/重开后已提交草稿恢复、迟到旧 ACK 应用对比新 owner、三个本地部分成功与未变 unknown/no-replay/prepare-unsent/owner-CAS 测试。较早 apply-failure fixture 现在重新打开同一持久 Host 快照，并断言已提交脏值保持到成功 GET/application；写入计数/no-replay 断言保留。这是回调/Storage 模拟，不是引擎、UIKit、真实 Host 或真实设备 Storage 证据。

P2 红/绿证据：生产回调 fixture 在合成 Storage 上执行真实 settingsPageLifetime/settingsOperationLifetime、提取的原始 state.captureHostOperation 声明、runtime.bindRequest、新回执模块与真实 openDraft 实现。它使用响应式 foreground/ready/generation/lease 源。原始两个 P2 回归保留其 no-replay、late-ACK 与编辑修订 ABA 覆盖。另外三个用例在持久交接前为红色：关闭/重开/其他页面 unknown 恢复、Storage 交接失败与迟到旧完成对比新页面 owner。现在全部通过。新增覆盖验证新模块重启、acknowledged 重开/application 恢复、保留已覆盖页面重新激活与 prepare 写入失败允许零 PUT，同时保留独立本地缓存清除。

Cache UI 红/绿证据：三个新生产回调用例在实现前因缺失清除操作而失败。接线单例默认与注入 fixture 端口后通过：取消/确认 -> 默认回调、跨真实 Host lane 替换的一次延迟本地 flight 且 Back 被阻塞、失败不自动重试、显式重试、保留脏编辑与抑制处置后反馈。每个用例断言零 Host PUT。所有测试缓存回调均为合成；未清除任何真实本地缓存。

另外两个缓存用例覆盖处置后迟到确认（清理绝不开始）与成功设备清理同时另一 Host PUT 为 unknown（unknown 回执保留；受保护 Back 可以持久交接它）。原始四个聚焦目标保留：settings-preferences-production、settings-preferences-core、history-cache 与 chat-goal-state。新 settings-preferences-receipt 测试还使用 Storage 失败、进程模块重启、连接/授权隔离、旧 owner 退役、仅 acknowledged 清除、验证/凭证排除与损坏记录保护来演练真实 openDraft。不使用真实设备缓存。

Prepare/unsent 红/绿证据：三个生产用例先在永久 unknown/save 锁处失败，随后通过：prepare 失败 -> Storage 恢复 -> 持久清理 -> 单独显式 Save 且恰好一次 PUT；成功 prepare 在旧 lane 退役后完成 -> 零旧 PUT -> 清理/新 lane Save；清理失败保留回执/较新 ABA 编辑并阻止交接，随后显式成功清理与一次 PUT。四个新真实 openDraft journal 用例覆盖精确输入能力、清理失败、重启/转移后无能力与旧 owner 清理拒绝。main/design 归属者完成新渲染器的 fixture 映射，未替换真实 onChange 路径。生产回调现在通过 22 个用例，包括此修正与保留的 transfer/cache 用例。

代码字号 UI 红/绿证据：实现前，12 个新生产用例在缺失数字行处失败，而原始 23 个生产用例通过。接线后，全部 38 个生产用例通过，包括三个额外用例：刷新失败保留先前/较新草稿、混合写入前验证与隐藏页面回调拒绝。fixture 在合成 Storage 上执行冻结 device-appearance 模块/核心并监视原始单例函数。它验证仅本地变更零 Host PUT、待处理/失败冷读取期间无伪造 100、读/写重试保留先前值/草稿、整数边界、跨 Host 租约续期的较新 ABA CAS、独立部分成功反馈、不清除 unknown Host 回执与不重放 acknowledged Host PUT。这些测试中没有真实 Storage 或 UIKit 执行。

代码字号 UI 接线后的最终组合验证：settings-preferences-production、settings-preferences-receipt、settings-preferences-core、device-appearance-core、history-cache、chat-goal-state、appearance-core、features-calendar 与 chat-changes-layout：**9 个文件 / 215 通过**。完整原生 tsc 通过。为代码字号变更未编辑冻结 device/root 模块、原始回执/prepare 逻辑与 viewport/renderer 实现。先前 Goal event-envelope fixture、previewExpired/common.close 与 renderer 映射失败已修复，不是当前阻塞项。本地 Knip 可执行文件不可用；未安装依赖来运行 dead-code。

聚焦 Vitest 还覆盖 Host sanitizer/formatter -> appearance 后续与现有 Chat 投递消费者。TypeScript 检查原生生产图。未使用引擎、模拟器、设备、真实 Host、Git、依赖安装或真实破坏性清理作为证据。这不建立 UIKit 手势行为或完整 diff/transport/spellcheck 对等。原始 oracle 必须审查持久交接修正；此 agent 没有工具可处理该现有 oracle 会话，也不声称已运行重新审查。
