# 生产 Settings → Voice fixture

## 边界

`settings-voice-production.test.ts` 创建一个隔离入口，其唯一语句导入真实 `packages/nsh/App.tsx`。每个准备好的引擎用例都经过实际 Projects 搜索按钮、普通键入 `Open Settings`、生产命令行、Settings Home，然后 Voice。没有预置 Tab、注入路由、替换 UI、组件回调调用、审计部件或生产配置变更。

根 Host 包含精确禁用的 `native.diagnostics.status` schema 2 响应与只读 retention 偏好启动。只有显式枚举的根/搜索 GET 可以委托给现有严格导航 Host。所有 retention/archive/delete/config 变更调用仍被拒绝。通知仅获得内存禁用配置租约；不存在 OS 授权或投递。

`withVoiceProductionFixture` 使用唯一应用身份与独立临时 App/config/Storage/字节码目录。它仅在 `finally` 中移除该目录。生产 `nsh.json`、App、state、Voice UI、原生 Swift 与其他 agent 的 fixture 均未被编辑。

## Native 签发作用域契约

- `connection.list` 与 `connection.select` 返回完整公开快照加 `runtimeScope: {hostID, lease}`。合成租约是 UUID，不是猜测的 JS generation。选择 Host（包括同一 Host）会签发新租约。无作用域生命周期 `runtime.stop({})` 退役当前租约；恢复必须消费下一个实际快照。
- `runtime.request` 仅接受 `path`、`method`、可选 `body` 与可选 `expectedHost`。每个非 GET 需要精确当前 `{hostID, lease}`。提供的 GET 作用域也会被检查。缺失/不匹配/额外作用域字段在任何写入或原生音频伪造工作之前失败。仅旧版未绑定 GET 保持只读。
- 根 `runtime.stream` 要求精确当前作用域。`runtime.stop` 仅允许已知签发的清理作用域，或实际无作用域生命周期停止；旧带作用域清理不会停止/重标记新 Host 的权威。
- `voiceRecognition.capabilities({})` 保持无作用域。`start` 恰好要求 `owner,revision,provider,expectedHost`，并在获取任何伪造捕获之前检查捕获 Host 与租约。`finish`/`cancel` 恰好保留 `owner,revision`；保留的旧租约在 Host 切换后仍可清理。
- `settings-voice-confirm-production.test.ts` 中的公开生产回调 harness 现在针对合成 `app.runtimeScope` signal 执行真实 `runtime.bindRequest` 与真实 `settingsLifetime`。它不 patch save 辅助程序，也不省略 `state.request`。仅原生同 Host 租约退役证明已捕获 sender 被拒绝，而不是静默重基到当前权威。

这些检查不声称未完成的 Swift/runtime-scope 集成已运行。缺失作用域必须由其生产归属者修复；fixture 不得接受缺失写入权威来让引擎用例通过。

## 严格 Voice 伪造

所有行为均在内存中。Host 仅导入纯 settings 数据与现有严格根/请求解析器。它不调用 HTTP、麦克风/录音 API、NSH 系统 `Speech`、音频合成/播放、socket、模型、shell、文件系统或 OS 服务。

Voice GET 与普通 PUT ACK 返回完整公开 speech-settings 形状，包括所有 configured 标志与未投影到通用页面编辑器的字段。刻意提供的公开 mask 必须使每个凭证输入保持空白。唯一接受的 PUT body 是六个精确、字面合成测试 patch。其他字段、凭证文本、query、别名、方法与路径失败关闭，并即使生产捕获异常也保留在 `rejected` 中。

场景只能武装固定一次性失败或保持的内存响应。它们不能注入设置、清除审计证据、添加能力或制造生产 UI 状态。Audit/scenario/release 调用仅存在于测试域，绝不在 app 能力中。

`speech.prepare/segment/stop/release` 验证 owner 身份、单调修订、精确预览文本与 `source:'settings-preview'`。Prepare 要求在最后一次写入之后完成权威 GET。浏览器预览在 `showMessageTTSButtons:false` 且听写禁用时允许。挂起 segment 在 Stop 时 resolve，且同一 owner 必须被释放。

`voiceRecognition` 验证 configured provider 与 owner/revision，提供字面合成 partial/final 文本，并保留清理身份。伪造支持延迟 GET/final 结果，因此实际生产控制器必须栅栏旧 Host/后台完成。本地模型状态是只读合成响应；所有 download/delete/synthesis/transcription 端点仍被禁止。

## 准备好的引擎用例

1. `browser-preview`：公开导航、完整普通文本输入、精确组合 PUT、权威 GET、尽管 Chat TTS 控件隐藏仍可 Preview、Stop/release、公开 Back。
2. `ack-read-retry`：PUT ACK 后 GET 502；Preview 仅重试 GET 并清除已确认密钥。
3. `new-edit-fence`：在旧 ACK/读取失败后编辑较新密钥；对账旧回执不能清除它或准备音频。只有下一次显式尝试才写入较新草稿。
4. `placeholder-receipt`：仅 configured-false 的公开占位符是不完整的，不是回执。下一次完整 GET 恢复且不再 PUT。
5. `unknown-ack`：unknown 凭证 ACK 即使后续 `configured:true` 仍保持未确认；无音频且不重复 PUT。
6. `local-model`：生产本地 STT radio 选择、精确保存与重开，无模型变更。
7. `literal-asr`：configured 本地 provider、真实生产 ASR 对话框、字面 partial/final TextView 内容、Stop-and-transcribe 与捕获清理。
8. `stop-close-invalidated`：公开模态 Back 取消；陈旧 partial/错误修订失效不能影响新捕获；匹配原生失效关闭带 key 的 tester。
9. `lifecycle`：后台停止/释放挂起预览；后台后的挂起 final 不能在恢复时重现；无自动播放或隐式新捕获。
10. `host-fence`：真实 connection-link 监听器打开 Connect，公开已保存 Host 选择采用替换快照；已退役 final/partial 不能跨入次级 Host；其 configured STT 保持 `openai-compatible`，绝不是系统 Speech。
11. `host-read-fence`：同一真实 Host 过渡在权威 GET 挂起时不能将其迟到旧回复变成新 Host 预览或设置。

每个驱动保留精确 body/操作计数检查、`rejected:[]`、无浏览器请求/已打开 URL/系统语音/picker/Host 帖子，且 Storage 中无合成凭证值。失败打印严格审计后重新抛出；未知调用不会变成成功。

公开测试 API 没有 input-ref/focus 追踪或系统标题读取器。驱动保留即时整字符串键入断言，但不声称 UITextField 焦点、UIKit 布局、系统标题几何、声学质量或真实 provider 行为。通过 `nsh/test` 的挂起响应调度已准备，但此 worker 未运行。

## 挂起处理器引擎发现与候选驱动修正

Main 的串行 browser-preview 诊断成功到达 Preview 按压、精确 PUT/GET 与 speech.prepare，然后记录 `speech.segment pending`、挂起 segment、`rejected:[]`，且无按压完成。屏幕显示 Saved/Stop。NSH 的 30 秒用例超时触发。这是失败的引擎用例，不是生产 Stop 失败或通过的并发音频测试。

本地 NSH 源码 `crates/nsh-testing/src/module.rs:1191–1197,1269–1307` 在 `serve` 调用内 await 每个 JS Host handler。因此，在发出 Stop 之前 await 公开 Preview 按压会死锁其自身挂起 handler。每个公开步骤有其自己的 `serve`（`2050–2060`），而 App mutex 仅覆盖阻塞线程上的 Driver 操作（`2104–2113`）；它不会在整个 Host-handler future 期间持有。无头 settle 是有界的（`headless/mod.rs:971–982`）。

候选驱动保持第一个公开按压 Promise 未决，附加即时 rejection 观察者，然后使用其他公开步骤等待挂起审计、发送 playing，并按压同一生产 Stop 按钮。只有产生的生产 `speech.stop`/release 才 resolve 挂起 segment；驱动随后 await 原始按压 Promise，使其失败不被吞掉。GET/final Host 与生命周期用例同样保留发起公开 Promise，直到真实边界操作与刻意延迟响应释放。没有挂起响应变成即时成功，没有移除任何输入/body/预算/作用域断言，也没有添加 sleep/计时器。

Main 随后使用现有真实 `NSH_BIN`、`NSH_VOICE_PRODUCTION_ENGINE=1` 与相同 `-t 'prepared actual production Voice navigation: browser-preview '` 选择器串行重跑修正后的 browser-preview 用例。实际结果：**1 通过 / 29 过滤跳过，2.19 秒**。这为此真实生产导航 → 精确保存/读回 → 挂起 Preview → 公开 Stop/release 用例建立了公开并发步骤 seam。原始 30 秒挂起处理器超时仍是红色结果；修正驱动是观察到的绿色结果。生产控制器、能力、权限与严格变更/作用域断言未变。

Main 随后的完整十一用例串行引擎批次完成：**10 通过 / 1 失败（`lifecycle`）/ 19 个纯用例过滤跳过，24.43 秒**。这不建立十一个通过的引擎用例。其他十个命名用例（包括挂起 GET/final Host 栅栏）在该批次通过。诊断打印每个公开步骤的 begin/end 与每个原生伪造调用的 pending/returned/failed。Browser-preview 受 30 秒 NSH 用例超时限制；其他用例保留 90 秒。

完整输出保留在 main 的 shell 工件 `sh_1b5db73df001HnEZrUe8E15cnG.out` 中。只读检查确认：

- lifecycle 步骤 11–14 获取挂起 segment，使用公开 `setLifecycle('background')`，收到生产 speech.stop 与 speech.release，结算原始 Preview 按压并验证播放 owner 已释放；
- 步骤 15 在后台时交付陈旧 playing 事件；步骤 16 使用公开 `setLifecycle('active')` 并完成；
- 步骤 17 随后在文档化 5000 ms 等待后使未改动的 `app.enabled('id:settings-voice-preview')` 条件失败。Voice 页面仍可见。驱动未请求导航离开/返回、路由重新挂载、回调注入或能力重试；
- 根 connection.list/config refresh/stream/appearance 恢复，但 voiceRecognition.capabilities 保持总计一次调用。前台返回后没有新 Voice GET，挂起 lane 为空，原始播放已释放，捕获为空，写入为零，rejected 保持为空；
- 同一 lifecycle 用例的后续 ASR-background/late-final 部分**未到达**，因此此批次不验证它。

等待仍可见的 Voice 页面重新获得其公开 Preview 操作是有意的恢复预期。不要通过移除 enabled 检查、延长等待、导航重建页面、削弱 current/active 或准入过期租约来让它通过。上述 10/11 结果保留为历史红色证据；后续生产仅操作修正与重跑记录如下。

还有一个单独的 Native 生命周期模拟限制：`nsh/test` setLifecycle 更新 app 的 NSH 生命周期 signal，但不调用此合成 Host 的 Swift 等价 `RuntimeBridge.setForeground`。实际原生实现在 suspend/resume 时通过 `RuntimeHostAuthority.setForeground` 关闭准入/轮换。在此失败运行中仅发生带作用域 stream-stop；审计在前台返回期间保留租约 `11111111-1111-4111-8111-000000000001`。fixture 的无作用域 stop 轮换分支未被调用。因此，此结果即使在稳定合成租约下也证明公开 JS 页面恢复失败；它**不**证明原生前台租约轮换。任何后续显式伪造原生生命周期过渡必须遵循真实 closed-background/new-foreground-snapshot 协议、保持陈旧租约被拒绝，并报告为额外强化测试，而不是用于抹除此生产页面失败。

## 仅操作恢复与最新实际引擎证据

Settings 归属者随后通过 `captureHostOperation`、`settingsOperationLifetime` 与 Voice 确认 `replaceLane` 修正生产恢复。只有异步操作 lane 与瞬态 tester 在权威前台采用后被替换；已挂载编辑器/Scroll、脏值、待处理 acknowledged/unknown journal、字段编辑修订与密钥仍由现有页面拥有。捕获的旧操作保留其原始 sender/作用域/generation 并在退役后失败；不引入 latest-request 代理。清理必须在新能力获取之前完成。该归属者的精确实现与单独冻结模型管理器恢复边界见 `settings-operation-recovery-contract.md`。

Main 在此修正后重跑实际 lifecycle 引擎用例：**1 通过 / 29 过滤跳过，2.72 秒**。Main 随后重跑完整十一个公开生产 Voice 场景：**11 通过 / 19 个纯用例过滤跳过，20.50 秒**。这些是 main 报告的串行 NSH 引擎结果；此 worker 未运行引擎。未改动的 lifecycle 场景现在同时经过 Preview 后台停止/释放/恢复与 ASR 后台取消/迟到结果栅栏。严格伪造协议、active/current/lease 检查、精确变更/读取预算、字面 transcript 与零外部工作断言均未放宽。Browser 的 30 秒与其他用例的 90 秒 NSH 限制保持不变。原始挂起处理器超时与较早 10/11 批次仍为独立历史结果，不被最新通过覆盖。

证据级别为**带严格合成 native/HTTP handler 的无头实际生产 App/导航/控制器**。它不是 UIKit/设备、真实 provider、麦克风/音频、Native 前台轮换或网络证据。尽管全部十一个无头用例通过，上述 Native 生命周期模拟限制仍然有效。

现有 `settings-voice-confirm-production.test.ts` 回调回归在操作接口变化后独立更新。它使用合成根自有 readiness/generation/connection/scope signal 与真实运行时请求 binder 提取并求值实际 `state.captureHostOperation` 声明。Signal 依赖调度运行操作观察、激活、就绪驱动能力获取与 tester effect；硬编码 effect 索引已移除。所有原始 15 个用例保留。三个新增用例验证跨操作续期的 acknowledged/unknown journal 保留与旧延迟读取/finally 对比较新密钥/flight，共 **18 个回调用例**。加上 24 个确认归属者用例，聚焦运行报告 **42 通过**；聚焦 Voice 生产测试 tsconfig 也通过。重试发现现在在按压真实重试操作之前恢复伪造能力响应，而不是在失败重试后按索引强制 effect。没有引擎通过替代这些纯回调检查。

## 后续 App 根监视器回归：当前证据边界

在进一步 App/根变更后，main 报告合并九文件运行 **144 个用例中 127 通过 / 17 失败**，包括全部十一个 Voice 引擎场景失败。其工件 `sh_1b614138e001CIdKe3SZD08Wkv.out` 独立于先前十一通过批次保留此后续回归。在检查的 browser-preview 失败中，公开步骤 9（按压 Voice）结束，但下一次等待未见 Voice GET/capabilities 且屏幕为空。严格 Voice 包装器还拒绝了新的根 `/api/gcode/history-import/job` 与 `/jobs` 调用。这些是独立发现；修复合法监视器路由并不建立页面再次挂载。App/Settings 归属者保留生产归属，main 拥有引擎重跑。

Web 源码建立预期拆分：`SidebarBackgroundTasks.tsx:87` 消费 `importJobsQueryOptions`（`GET /api/gcode/history-import/jobs`）；`HistoryImportStep.tsx:31` 仅为导入步骤消费单数 `/job`。因此 Voice 包装器**仅**处理精确带作用域 GET `/api/gcode/history-import/jobs` 返回 `[]`，在其自身审计中一次，不委托给导航基础，也不拓宽前缀允许列表。作用域 host/lease 必须为当前，不接受任何 query 或 body 字段，且所有 import POST/scan/resume/cancel/dismiss 路由仍被拒绝。普通 Voice 场景还断言零单数 `/job` 读取。根必须移除其意外 `/job` 读取；fixture 不通过返回 null 隐藏它。

纯严格 Host 测试覆盖主/次精确 jobs 读取且无重复审计条目、缺失/陈旧/额外作用域、任意 query/body、相关路径与写入。回调 harness 还仅为共享控件的新显式导入获得一个惰性 `NativeSelect` UI 叶子端口；变更/控制器/请求端口与所有原始断言保持真实且严格。最新仅 worker 聚焦验证为**三个文件 63 通过 / 11 引擎跳过**，外加聚焦测试 tsc 与静态实际 App/驱动图构建。不为最新 App 修订声称任何新引擎、UIKit 或原生 provider 通过。

## 最新 main 拥有的组合验证

Main 随后将生产 `SettingsOperationPage` token 转发从对象展开修正为显式 JSX prop。其实际 Voice 单用例重跑通过：**1 通过 / 31 过滤跳过，2.24 秒**。这与较早 2.19 秒挂起驱动修复和 2.72 秒 lifecycle 恢复通过不同。

Main 随后启用 Context、Quota、Navigation、Voice、NotificationRoot、GitHub 与 About 选择加入，执行同轮组合矩阵：**9 个文件 / 153 个测试，全部通过，71.95 秒**。保留的 shell 工件为 `sh_1b621938f001Pa0M1D5EXvNoRO.out`。全部十一个 Voice 生产引擎场景在该组合矩阵内运行，连同 Voice 确认回调回归与严格 raw Host/config fixture 检查。**153 是那九个文件中纯测试与选择加入测试的总数，不是仅引擎计数或仅 Voice 计数。** 先前组合 144 用例结果（127 通过 / 17 失败）仍为上面的历史回归证据；未被移除或重标记。

Main 还报告其单独 bounds/NavStack 修正后 TypeScript 退出 0，以及 26 个通过的 NativeSheet popupStyle 转发测试。这些是独立验证范围，不是额外 Voice 引擎用例。此 worker 仅做此契约更新，未修改源码或为此报告重跑测试。

最新组合通过建立该修订下报告的**带严格合成 handler 的无头实际生产 App**行为。它不建立 UIKit/设备渲染、真实 provider/麦克风/音频/网络行为或 Native 前台租约轮换。这些证据边界保持不变，main 继续 GUI/native-build 集成。

## 命令

仅纯 Host 与回调回归加静态 App/驱动图构建：

```sh
node_modules/.bin/vitest run --config packages/nsh/vitest.config.ts packages/nsh/settings-voice-production.test.ts packages/nsh/settings-voice-confirm-production.test.ts packages/nsh/settings-voice-confirm.test.ts
node_modules/.bin/tsc -p packages/nsh/settings-voice-production.tsconfig.json --noEmit
node --check packages/nsh/tests/settings-voice-production-host.js
node --check packages/nsh/tests/settings-voice-production-runner.mjs
```

仅 main，在其串行无头窗口内（无 `--target`、UIKit 或设备）：

```sh
NSH_VOICE_PRODUCTION_ENGINE=1 node_modules/.bin/vitest run --config packages/nsh/vitest.config.ts packages/nsh/settings-voice-production.test.ts -t 'prepared actual production Voice navigation:'
```

在追踪新根/作用域契约时，在完整矩阵之前单独运行第一个用例：

```sh
NSH_VOICE_PRODUCTION_ENGINE=1 node_modules/.bin/vitest run --config packages/nsh/vitest.config.ts packages/nsh/settings-voice-production.test.ts -t 'prepared actual production Voice navigation: browser-preview '
```

使用 `NSH_BIN` 选择现有 NSH 二进制。选择加入默认关闭；此 worker 仅运行 Node/VM、TypeScript、JavaScript 语法与 Bun 的静态图构建。这些通过不建立 NSH 引擎、UIKit、设备、真实 Host/provider、麦克风/音频、网络或原生作用域归属者的平台正确性。
