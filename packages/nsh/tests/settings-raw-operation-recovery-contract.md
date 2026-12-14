# Raw Settings 操作恢复

范围：`SettingsGitHub`、`SettingsGitCredentials`、`SettingsAbout` 及其三个所属核心控制器。此变更消费现有 `settingsPageLifetime` / `settingsOperationLifetime` 与生产 `captureHostOperation()` 装配。它不改变应用导航、根权威、Native 或 Swift。

## 消费者与保留协议

- `createSettingsGitHub`：`settings-github.tsx`、`settings-github.test.ts`、`settings-github-host.test.ts` 与新恢复测试。
- `createSettingsGitCredentials`：`settings-git-credentials.tsx`、`settings-git-credentials.test.ts`、`settings-github-host.test.ts` 与新恢复测试。
- `createSettingsAbout`：`settings-about.tsx`、`settings-about-core.test.ts`、`settings-about-update.test.ts`、`settings-about-fixture-host.test.ts` 与新恢复测试。
- `gitSettingsNativeRequest`：GitHub 与已发现凭证页面；其可选显式作用域保留先前仅构造函数的调用签名。

控制器添加 `replaceLane(dependencies)`。公开方法其余部分保持其协议。每次调用进入一个固定内层 lane。替换首先复制保留状态与私有选择元数据，然后处置该内层 lane 并构造新操作控制器。现有异步 continuation 保留已处置实例与原始依赖；没有请求代理指向替换 sender。GitHub 替换显式禁用 dispose 时 Host 取消，即使测试调用者尚未使其旧 `current` 谓词失效。

## 权威与保留状态

页面保留其 Scroll、signal、表单控件与导航身份。同 Host 前台等待确认的根快照；它替换操作归属并刷新 GET。null 挂起作用域保留已显示快照与草稿。实际 Host 身份/origin/authorization 变化会永久退役已挂载 owner，包括 A-B-A。

每个 raw sender 绑定一次 `bindRawRequest(op.scope)`，并在挂起前后检查精确 assigned token 与 `op.current()`。它将 raw 响应传递给原始专用解析器。具体而言，GitHub 精确移除 400/404/409 代码与 About update GET 502 部分快照保留其现有语义。普通操作请求（在 HTTP 错误时抛错）不会被替换到此 raw 解析器边界。

覆盖路由还会用非活动 lane 替换控制器。返回路由会创建新 assigned token，即使根操作对象未变。旧读取、写入、finally 回调、alert 确认、browser-open 结果与 diagnostics flush continuation 不能使用该 token 采用或 dispatch。本地编辑 signal 与事务状态保持保留。

- GitHub 保留账户快照、精确删除选择与 dispatch 前变更 journal、ACK 读回要求与 unknown-result 状态。活动设备代码属于其原始 lane：替换会清除密钥与计时器并记录 unknown 连接状态。它不恢复交换或重放取消。迟到的 start 结果不能通过新 sender 取消。当公开账户状态无法证明结果时，仍需显式 unknown 确认。
- 凭证导入保留所选已发现源、精确 profile 草稿与私有表单字段、待处理导入身份与已保存回执。待处理草稿在 POST 之前记录。GET 对账整个精确 profile；它绝不将仅匹配 host 视为已导入 profile 的证明。ACK 回执在读取回失败后不能变成新导入。
- About 保留独立版本快照、已确认任务身份/进度与更新不确定性。不确定性在 update dispatch 之前记录。替换仅丢弃瞬态 confirmation/busy/read 归属；它不再次 POST 计划。下一个更新操作仍要求新读取的计划与显式确认。

Native diagnostics 调用在实际 dispatch 之前（包括根 recorder flush 之后）与响应之后立即检查 assigned 操作权威。现有 Swift API 在客户端元数据/状态或设备级 enabled 偏好上不接受 `expectedHost`；其严格 payload 不变。Export 传递捕获的 `hostID`，现有 Swift 捕获/检查其自身 share 作用域并在 Host 退役时使 share 失效。浏览器打开一旦 dispatch 便无法物理撤销；其 dispatch 与 JS 结果采用被栅栏。恢复期间不添加自动新浏览器打开。

## 证据与边界

`settings-raw-operation-recovery.test.ts` 演练实际所属控制器：unknown 精确删除、取消归属、陈旧读取/finally、保留凭证表单/源、在途导入对账、不确定更新与已确认任务保留。`settings-raw-production-recovery.test.ts` 使用惰性 JSX 与严格合成 Native 端口运行实际三个 TSX 页面、实际生命周期与 raw binder，以及原始 `state.ts` 操作工厂声明。它覆盖快照间隙、重复租约续期、仅 GET 恢复、永久 A-B-A 退役、raw 错误 body 代码/状态保留、已退役 raw sender、迟到页面 GET/finally 与已覆盖路由恢复。

这些是纯 JS 测试。它们不证明 UIKit 焦点/选择保留、真实设备 OAuth/取消、Keychain、真实凭证删除/导入、Host 安装/更新、实际 Native 竞态行为或 browser/deep-link 投递。Application 的稳定路由/显示门与串行公开导航引擎重跑仍由 main 归属者负责。此任务不使用引擎、设备、网络、Git 或构建操作。

Main 提供了来自会话 `ses_e49f973d8ffekN1U2F2O9U3DZw` 的独立只读 oracle 结果：它未在三个页面/核心中发现已确认实现缺陷，并静态检查固定作用域、assigned token、旧 finally、保留 journal、仅 GET 恢复与实际 Host 退役。Oracle 未运行测试。其两个请求的证据缺口现在由实际页面回调覆盖：替换后延迟 AlertDialog confirm/cancel 不能消费新 lane 的待处理确认；等待真实 diagnostics 根延迟 append/flush 的 export 不能 dispatch Native export 或改变已恢复 lane。这些是独立纯回归，不是 oracle 运行的测试。

最终本地验证（包括 fixture 准入后续）：十个聚焦 Vitest 文件通过，共 106 个测试（四个 raw 恢复/准入/config 文件加 GitHub、credential、About core/update 及其两个严格合成 Host 套件）。`tsc --noEmit -p packages/nsh/tsconfig.json` 通过。未运行 dead-code 验证：本地 `knip` 可执行文件缺失，且此任务禁止网络访问或安装依赖。

## 隔离引擎 fixture 准入后续

Main 的首次串行引擎运行失败：About 在首次版本查找时保持 unknown，GitHub 完成其 OAuth/账户操作但未显示已发现导入行。静态检查发现两个不同原因。About 的旧注入 fixture 从未采用根就绪，因此生产初始加载门无法运行。已发现列表在 `Each` 内读取控制器的非 signal 状态，因此成功异步 GET 不会使列表失效。列表现在从其现有 `state()` signal 与未改动的共享纯候选过滤器派生候选；它不添加请求、缓存、计时器或全局扫描。

两个专用引擎 fixture 现在在首次页面挂载之前等待 `admitSettingsFixture()`，它调用实际 `loadConnections()` 并检查实际 `captureHostOperation()`。其页面使用生产操作归属与 raw 解析器。仅注入合成 browser-open 端口与确定性 profile ID；没有 `current: () => true`、可变请求代理、手动 `app.connection.set` 或手写根就绪。此首次准入门在初始挂载后仍为 true，因此不会为操作续期重新挂载页面。失败具有显式仅 fixture 准入标记。

合成 Host 暴露精确 `connection.list` 快照，包含 `connections`、`selected` 与 `runtimeScope: { hostID, lease }`，并要求每个 HTTP 请求具有精确 `expectedHost` 字段。缺失/额外/格式错误/陈旧/跨 Host 字段在合成变更处理之前失败。其续期与 A-B-A 控制发出不同合成租约字符串，绝不授权实际 Native/Swift 工作：这些 fixture 仅是转发 oracle。Config 能力允许这些窄测试端口，而非实际 browser/network/connection 变更访问。现有账户切换、精确移除、取消、导入、更新确认/重试与三个诊断导出断言保留。

`settings-raw-fixture-admission.test.ts` 在惰性 NSH signal 下导入实际 state/runtime/bootstrap 模块并延迟 `connection.list`。它证明初始页面请求不先于采用、实际页面 GET 转发已采用作用域、续期改变租约、原始 owner 跨实际采用 A-B-A 退役，且已发现 `Each` 订阅异步数据 signal。严格作用域测试还拒绝返回 A 后的旧转发。`settings-raw-fixture-config.test.ts` 检查生成的能力 manifest 并解析两个引擎输入脚本，而不运行任一引擎。

## Main 报告的引擎与 loader 证据

Main 报告其首次重跑两个隔离引擎时在加载新 `.mjs` 依赖时失败，早于任一页面挂载。Main 修复了两个 `prepare…` config 函数，将每个 `tests/settings-*-host.js` 用 `bun build --target=browser` 打包到隔离临时目录的 `host.js`，保留所有现有能力声明。此 loader/config 修复属于 main；此 worker 未修改或重跑那些 patch。

修复后，main 使用 `NSH_GITHUB_ENGINE=1` 与 `NSH_ABOUT_ENGINE=1` 串行运行 GitHub 与 About 选择加入引擎用例：两者通过，报告合并时长 8.77 秒。这是两个隔离合成 fixture 的实际 NSH 引擎证据，独立于先前通过的 106 个纯测试与独立静态 oracle。它不建立更广应用的公开导航或 Native 生命周期接受。

同一批次的两个仅 config 测试最初仅因仍断言原始源 Host 路径而失败。Main 将其断言更新为要求临时 `host.js`、其 AST 中无外部导入/重导出，以及 `createHost` 函数。Main 报告聚焦 config 重跑在 254 ms 内 2/2 通过。较早的 106 测试纯运行与两个 deferred-oracle 回归仍记录在上；此处不声称合并的 loader 后 106 测试重跑。

这些合成引擎结果不产生真实 OAuth、凭证持久化/删除/导入、Host 更新/安装、物理设备或 UIKit 接受。此仅文档证据更新未运行测试或引擎，也未改变 main 的代码/config patch。
