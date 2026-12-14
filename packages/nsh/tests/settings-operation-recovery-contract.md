# Settings 操作恢复证据

`SettingsBasics` 保持其编辑器/Scroll、数据、脏变更、prompt、选择与 Voice 确认控制器挂载。`settingsOperationLifetime` 仅替换显式 `SettingsOperation`；异步回调接收该精确对象，包括其 sender/事务与 assigned-object 栅栏。退役仅清除其旧 flight 归属。迟到的 finally 不能释放替换 lane 的 busy 状态。

`settingsPageLifetime()` 将相同的显式操作模型应用于 Archive、Collections、Defaults、Git、Integration、Magic Prompts、MCP、saved permissions、plugin runtime、Preferences、Projects、Providers、skill files、Usage 与 Retention，包括 MCP 导入草稿。它观察已确认的根权威，永久退役不同 Host/origin/authorization 身份，并在普通路由覆盖期间保留其操作。替换会通知保留的控制器；每个异步函数/perform 回调接收其捕获操作。旧 `settingsLifetime()` API 仍可供独立消费者使用，但此归属组中没有任何页面再别名其构造函数 sender。不存在 latest-sender 代理。

`createSettingsLaneOwner` 是纯保留控制器 seam。`capture()` 返回固定 sender 与 assigned-object 栅栏；`replaceLane` 使旧捕获失效而不丢弃控制器数据。Archive 保留待处理验证键；Provider 移除保留其原始同意与每目标 attempts/ACK 进度；Project 设置保留基线、脏区段、待处理文件提交、编辑修订与命令 ID；Usage 保留选中 provider 与偏好意图；Retention 保留偏好及其 journal。新 lane 仅清除旧 flight 归属并通过读取恢复。现有计时器捕获其原始修订/lane。Project 自动保存由后续编辑重新武装，绝不通过前台替换重新武装。

不确定的自定义 Provider 创建在 dispatch 之前保留 `creationAttempted`。没有权威回执将生成的 providerId/凭证链接到该请求时，Save 重试仅读取目录并保留 key/草稿；它不能创建另一个实例或推断凭证写入成功。Magic reset/all GET 对账按捕获编辑修订完成草稿清理，即使文本相同也保留后续编辑。

Voice 确认的 `replaceLane` 保留待处理 patch、编辑修订、acknowledged/unknown 状态与本地草稿。前台刷新即使 journal 待处理也执行 GET，合并保留编辑，且不清除或认证该 journal。只有显式确认才对账它。当公开 configured 标志无法证明替换时，不确定凭证保持 unknown；它绝不再次自动写入。Lane 替换使读取序列失效，并给新工作自己的 busy token。

识别创建等待旧适配器处置与现有 tester Native flights/stop/release。清理失败阻止新能力，并使用现有显式重试操作仅重试失败的旧音频身份。替换适配器捕获新操作的精确作用域。每个瞬态 tester 获得固定的 operation/current/confirm/adapter/call 闭包；只有 `voiceTestVersion` 变化，而不是编辑器的 key。缺失租约保持只读，不能准入 Voice 测试。

## Main 集成

- 同 Host 前台期间保持已挂载 `SettingsBasics`/Settings 路由及其 `active` 显示门稳定。不要将编辑器/路由绑定到 epoch，也不要继续将构造函数 epoch 门作为其活动状态传入。
- 可选窄 prop：`operationToken?: ReturnType<typeof captureHostOperation> | null`。挂起时发布 null；仅在根确认前台快照之后发布新捕获对象。转发它，不要将旧值复制到静态构造函数字段。若省略，Basics 自身通过 `captureHostOperation()` 观察已采用运行时作用域/就绪状态；它绝不为 Voice 恢复调用 `loadConnections()`。
- 已挂载 Host id/origin/authorization 身份是永久的。确认的不同身份会退役编辑器，即使在 A-B-A 之后。null 挂起作用域不表示 Host 变更。
- `SettingsVoiceModels` 现在拥有保留模型管理器及其自身捕获操作。Basics 传递稳定显示门与编辑器回调，而不是冻结初始 sender。管理器替换保留模型/进度/错误数据与每模型 attempted/acknowledged 回执，且仅 GET 状态。歧义下载/删除不重放；显式 `{ok:false}` 拒绝为该回执释放，供后续用户重试。延迟删除确认在变更前检查其原始管理器 lane。不使用模型管理器/编辑器重新挂载。
- 原始 GitHub/Git 凭证/About 表面与 quota 凭证属于其独立归属者。此变更不编辑其生产文件，也不改变 raw 响应解析。其父路由同样必须保持稳定并发布已确认操作权威；共享页面采用不得被解释为其自身保留控制器 seam 的替代。

## 验证边界

`settings-voice-operation-recovery.test.ts` 使用惰性 JSX 与严格合成 Native 端口执行实际生产页面回调、生命周期、确认控制器、识别适配器、请求 binder 与提取的原始状态操作工厂。它覆盖根快照间隙、显式 token 与观察者路径、同租约 generation 续期、保留编辑/模型选择、ACK/unknown journal、迟到读取/finally/能力、清理排序/失败重试、只读旧版模式与永久 A-B-A 退役。共享 fixture 还跨前台执行 Collection、Integration、Archive、Project 与 download-manager 表面，检查未变 Scroll/命令行身份、精确长草稿、密钥清理、请求作用域与只读恢复。Provider 创建有延迟 POST/前台/Save 重试回归，证明一次 POST 并保留 key。

`settings-controller-lane-recovery.test.ts` 通过替换 lane 演练保留的 Magic、Project、Usage、Retention、Archive 与 download 控制器。它包括 reset/all 终结、同值后续编辑、带较新命令的已确认 setup、未知下载拒绝与显式拒绝下载重试。独立同模型只读审查发现 Provider 创建、拒绝下载回执与 Magic reset 终结缺陷；三者都有对应修复与聚焦回归，审查者重新阅读了这些修复。

实际 `SettingsPage` 转发回归以显式 null 操作开始：在根确认之前不允许任何 Voice GET/能力，随后同一已挂载 Basics 接收权威，后续前台续期保留密钥草稿。`SettingsPage` 声明并直接转发 `operationToken`/`active`。此纯 fixture 建模动态 JSX 属性；它不是应用单独拥有的路由包装器的证据。该包装器必须提供实时权威，而不是在普通对象字面量中求值一次。

`native-select-contract.test.ts` 使用惰性 JSX 演练 iOS 选择器的生产回调：受控 value/open getter、规范化禁用条目、标题搜索、自定义 item/group 渲染器、选中状态、clear、生命周期回调与 popup/backdrop 样式转发。输入来自 `nsh/base`；可空搜索标签/占位符规范化为 undefined，且不声称任何不支持的 Button 无障碍状态。已安装声明定义这些契约。NSH 源码 `nsh-js/src/dom.rs` 在 `merge` 中保留描述符，并在渲染 effect 中跟随叶子展开；`components.rs` 跟踪已注册组件与 host 属性，并单独持有 JSX 槽位。因此，普通组件 prop 展开本身不能证明响应性丢失或 Select 标题叶子无效。Sheet 几何与非 iOS Select 的实际原生渲染仍需 main 的运行时验证。

这是纯 JS 证据。它不执行 NSH、UIKit、麦克风、Keychain、真实 Host 或引擎 fixture。Main 拥有串行 Voice 引擎重跑与稳定导航/显示门集成。此任务不声称任何成功的引擎或设备结果。
