# 生产 Settings 导航 fixture

## 边界

`settings-navigation-production.test.ts` 拥有其测试与这些 fixture。后续 URL 输入调查被明确授权在 `settings-collections.tsx` 中做窄范围修改：仅两个远程 MCP 字段。它不改变应用导航、`settings.tsx` 或 state。引擎入口导入真实 `App.tsx`；根全局入口仅将初始 tab 设为索引 3 并挂载真实 `GCodeNativeApp`。不存在替换的 Settings/Chat 部件、测试导航回调、注入路由、审计按钮或自定义标题。

每次调用都将未修改的生产 NSH 源码及其本地 `assets/` 暂存到唯一 app/config/Storage/字节码目录，并在 `finally` 中清理。这保留 NSH 的 app 根资源边界。无头 `nsh/test` 驱动使用 `open(..., { host: { handlers } })`；其测试域 Host 审计可直接访问，无需添加 UI 或生产能力。不使用 `--target`、设备、主 bundle、真实 Host、模型、Git 命令或 OS 通知。

严格 Host 有两个项目、第二个项目下的实际 worktree，以及一个较新的无关最近会话/lastDirectory。只有 `/fixture/second/.worktrees/topic` 可以接收三个脚本化 PATCH。Agent 元数据 POST 是读取，不是变更。未知方法、端点、原生调用、body 字段与格式错误/重复 query 会抛错，并即使生产捕获该错误也保留在审计中。无位置目录具有不同的全局身份。通知根 GET/configure 与 attention 的原始 live-Location 清单 + location 限定作用域的 pending 读取遵循当前生产契约；通知 configure 仅返回内存租约，绝不返回 OS 权限或投递。

根的 `native.diagnostics.status` 仅以空输入对象显式加入允许列表。其准确的 Swift schema-2 响应为 `{schemaVersion:2,mode:'event-recorder',enabled:false,recordingLease:null,eventCount:0,maxEntries:500,maxBytes:262144}`。这是只读的，不提供录制租约，也不授予 enable/append/export 权威。一个纯回归将该响应送入真实 diagnostics 根，并验证没有 append、写入或被拒绝调用。带有额外 status 字段的请求以及所有三个 mutation/export 方法仍被拒绝。

## 公开控件与标题语义

- 在 `id:projects-card-second` 内按下 `id:project-session-ses_actual`。Projects Home 将 worktree 会话分组在其所属项目下；场景仍通过真实带作用域请求验证实际 worktree。
- Chat MCP 使用 `id:chat-header-root >> id:chat-header-options`，随后是 `id:chat-menu-mcp`。在无头驱动中使用 `platform: 'macos'` 时，它可以操作生产 base Switch；iOS 无头模型不按测试 ID 暴露移动端 Switch。场景验证带作用域运行时断开、状态读回与保留草稿；两个带作用域 Settings 场景仍验证编辑 MCP URL。不声称任何 UIKit 坐标/布局。
- 带作用域 Search 默认使用真实 `app.keyboard.press('mod+p')` 命令。每个带作用域场景打开它，再次按 `mod+p` 关闭，并验证保留的 Chat 草稿未变。第二个带作用域场景按 `mod+b`，等待真实复用的 ProjectsHome `id:projects-open-search`，检查 composer 已隐藏，然后使用公开 Back 验证保留草稿。它重新打开 Switcher 并在打开 Settings 前按下该 Search 控件；它绝不等待系统标题 Text。两条路径都保留所有三个实际目录写入断言、最终 Back/草稿检查与 `rejected: []`。
- Search 的 Open Settings 使用 `id:projects-search-command:open-settings`；其 settings 条目与 list/editor 回调是生产控件。在推入的 home 上，无头检查真实 `id:settings-search` 内容，并在进入时与从 collections 返回后都检查 `app.texts()` 中恰好 **零** 个 `Settings` 字符串。此 API 不将 NavPage 的系统导航标题暴露为内容。公开 App 声明没有导航标题/树读取器；不添加伪造 Text 或猜测 API。系统标题的存在、唯一性与几何仍是 UIKit 接受，不是静态标题或无头通过。根 Settings 保留自己的内容标题与原始断言。
- 不伪造数字坐标。公开 NSH 测试 API 提供语义按压选择器，而非任意屏幕点击。检查文本时，目录数据必须使用字面 `includes` 谓词；不得将其嵌入 `text:/.../` 正则选择器。
- 根全局在初始 Settings tab 上使用真实 Home。这检查其回调作用域与嵌套页面，而不是 UIKit 上系统 TabBar 是否可被点击。

## 硬件键盘边界

Main 将公开 NSH `keymap.bind` 入口接到 Web 默认值：`open_command_palette` 为 `mod+p`，`toggle_sidebar` 为 `mod+b`。驱动使用 `.nsh/types/nsh/test.d.ts` 中记录的 `Keyboard.press(keys: string): Promise<void>`；`.nsh/types/nsh/index.d.ts` 指定这些是 iOS/Android 上的硬件键盘绑定，包括外接键盘。

纯护栏仅从 `shortcuts.ts` 读取两个 Web 元数据字符串字段；它绝不导入/求值该浏览器模块，也不将其图包含进 QuickJS。纯驱动测试证明公开 API 调用、等待与丢失草稿断言可执行，而不是生产按键分发或导航已运行。

`NSH_SETTINGS_NAVIGATION_CHAT_SEARCH_SELECTOR` 仍仅作为实际存在视觉条目的可选覆盖。没有它时默认是硬件快捷键，而不是错误。对于真实 `id:chat-menu-*` 条目，驱动首先打开生产头部选项；如果该条目打开现有 Session Switcher，它随后按下该页面的生产 `projects-open-search` 控件。不制造任何路由。

这**不**创建或证明仅触摸的 Chat 搜索入口。与当前 Web 移动表面一样，全局 Projects 根搜索是独立可见入口，没有 Chat 作用域。不要添加头部图标或 fixture 部件来掩盖硬件要求，也不要声称这些无头键盘用例证明仅触摸或 UIKit 行为。

## 原始引擎失败与 MCP 证据边界

Main 的首次串行引擎运行报告 **18 个用例：15 通过 / 3 失败**。将结果独立于后续纯测试总数保留：

| 场景 | 原始报告失败 | 当前处理 |
| --- | --- | --- |
| `chat-mcp` | Save 被拒绝，报 `Unexpected MCP patch`；反馈中未提供实际 PATCH body。 | 保留精确 `url,scope` 键、编辑后的 URL 与 `scope: 'project'` 要求。在判断 fixture 或生产 bug 之前捕获下一个引擎输入。 |
| `scoped-search` | `app.texts().filter(value => value === 'Settings')` 期望计数 1，实际 0。 | 验证真实 Settings 内容与零重复内容标题；系统导航标题仍仅限 UIKit。 |
| `switcher-search` | 等待 `text:Show Session Switcher` 失败，尽管 Projects/worktree 内容存在。 | 等待真实 ProjectsHome 搜索 ID 并验证 Back/草稿行为，而非系统标题文本。 |

只读生产追踪发现，`server/lib/opencode/mcp.js` 中的 Web `listMcpConfigs()` 从源配置路径返回 scope；`updateMcpConfig()` 写入现有源路径。`settings-protocol.ts` 中的原生 `readSettingsCollection('mcp')` 保留返回行。`SettingsCollection` 使用 `item.scope || 'user'`；其保存 body 是最小 `nativeCollectionChanges()` 加保留草稿作用域。解析器与保存协议均未改变。

纯回调 harness 使用惰性 JSX 节点记录执行原始 `SettingsCollection` 加载/编辑/保存函数与原始 `settingsLifetime()` 事务逻辑。它调用 clear 与连续键入 URL 回调，然后 Save。捕获的请求为：

```text
PATCH /api/config/mcp/scope-mcp?directory=%2Ffixture%2Fsecond%2F.worktrees%2Ftopic
{"url":"https://mcp.example.invalid/edited","scope":"project"}
```

这确认纯回调保留 fixture 作用域；它**不**复现 NSH 输入分发、signal 调度或引擎序列化。它不足以复现引擎失败：惰性 harness 直接将每个连续值交付给回调，因此当原生编辑器失去身份或焦点时无法丢失字符流。不要基于此纯结果将其标记为生产作用域 bug 或已修复的 MCP 引擎用例。

Host 在变更验证之前记录实际请求 body，且拒绝诊断现在为 `Unexpected MCP patch` 包含 fields/scope/URL。生成的引擎场景在重新抛出原始错误前记录 `settings-navigation-failure:`，包含场景、拒绝审计与精确 MCP PATCH 记录。纯拒绝回归检查 user 作用域、未变 URL 与无关字段都会失败且不修改 fixture。没有任何内容接受任意作用域或额外字段。

## 后续：首字符 URL 与字段构造边界

Main 的下一次串行运行报告所有三个 MCP 写入导航用例仍为红色，但两个标题问题已通过。其严格审计提供了先前缺失的运行时输入：

```text
runtime.request
PATCH /api/config/mcp/scope-mcp?directory=%2Ffixture%2Fsecond%2F.worktrees%2Ftopic
{"url":"h","scope":"project"}
```

这排除了该次运行所提出的作用域不匹配。URL 在 Host 拒绝之前已变为 `h`；fixture 作用域解析器或放宽的期望 URL 都无法修复丢失的键入。原始完整 URL 期望保持不变。

来自实际生产 `SettingsCollection` 隔离构建的静态证据（仅 NSH 编译器；无引擎）区分了构造路径：

```text
before: cond(() => draft().type === "remote", () => [
          () => field("url", ...), () => field("timeout", ...), ...])
after:  cond(() => draft().type === "remote", () => [
          component(SettingsInput, {testID:"settings-url", get value(){return value("url")}, ...}),
          component(SettingsInput, {testID:"settings-timeout", get value(){return value("timeout")}, ...}), ...])
```

编译器将不透明工厂表达式降级为动态插入函数；直接组件子项在条件分支中使用响应式叶子 props 构造。本地 NSH 编译器/运行时源码描述 `component()` 为 untracked，`cond()` 在其真值变化之前保留分支。因此，仅 `draft.set` 并**不**证明远程 `If` 本身被重新挂载。精确引擎失效/ref/焦点机制仍未观察；不要将构造路径差异呈现为实测原生卸载轨迹。

窄候选修复仅移除这两个不透明工厂表达式。ID、本地化、编辑锁、实时值 getter、`set()` 回调、超时校验、作用域与最小 PATCH 字段均保留。未添加缓存、替换输入、强制焦点、延迟 Save 或更长等待。Agent/Skills 字段构造未动，其原始 clear/type/save 回调线上格式有纯回归覆盖。

新的静态挂载边界护栏在旧源码上失败（`Received: []`，无直接远程 URL 编辑器），修改后通过；实际 NSH 编译确认两个直接编辑器组件且零 URL/timeout 工厂调用。这是结构性红/绿测试，**不是**原生焦点丢失的复现。

Chat MCP 与带作用域场景仍使用 `app.clear` 后接普通全字符串 `app.type`。type 返回后立即要求精确完整 URL，然后才等待 Save。随后通过 `app.keyboard` 按 `x`（无选择器/重新聚焦）并要求完整 URL 加 `x`；Backspace 必须恢复完整 URL。这会立即暴露原始 `h`，并在不替换字符流的情况下探测保留输入焦点。纯驱动回归拒绝 `h` 与丢失焦点的 continuation。公开 App 没有 input-ref/focused-node 检查 API；main 必须确认实际引擎行为，UIKit 必须确认真实 UITextField 焦点。此 worker 两者均未运行。

此候选的验证：导航文件有 23 个纯通过、4 个选择加入引擎跳过。加上现有 collection-core、settings-protocol、collection type-boundary 与 diagnostics-root 文件，共 72 个测试通过，同样的 4 个引擎用例仍跳过。隔离 NSH 编译、聚焦严格生产/测试 tsc、场景 tsc、fixture JS/MJS 语法与 Settings 设计审计通过。仓库 Knip 命令以 `--no-install` 运行；它报告现有 workspace 发现/配置提示，且没有 `settings-navigation` 或 `settings-collections.tsx` 条目。未执行原生焦点测量、引擎测试、真实 Host、设备、主 bundle 构建、Git 命令或依赖安装。

## 最新 main 引擎证据：搜索需求与已取消 debounce

Main 后续串行运行报告 **8 个文件，109 通过 / 2 失败**。`chat-mcp` 通过；所有三个 MCP 写入用例通过完整 URL、保留 `scope: 'project'` 与仅键盘 continuation 断言。两个带作用域用例还通过所有 Agent/Skill/MCP 实际目录写入、最终 Back/草稿与 `rejected: []` 检查。它们唯一剩余失败是要求 `/api/fs/find` 调用的最终断言。据 main 报告，diagnostics/retention 合成门也通过。这些是无头引擎结果，不是 UIKit 验证；它们不建立先前未观察到的精确卸载机制。

对 `projects-search.tsx` 的只读检查解释了剩余失败，而无需生产搜索 bug：

- `groups()` 立即将本地命令与当前输入匹配。
- 输入 `onChange` 取消前一个控制器修订，并在 250ms 后调度 `controller.search(input())`。
- 选择本地命令会调用 `select()`，它在导航前清除该计时器并取消控制器。
- 控制器**仅**对带有显式 `focusDirectory` 的修剪非空 query 发出 `/api/fs/find`。空输入仅搜索会话；无 Focus 的 query 全局搜索会话/内容，但绝不猜测文件目录。

因此，输入 `Open Settings` 并立即选择其本地结果无需发送文件请求。该缺失是正确取消/预算行为。场景此前断言了用户从未实际完成的需求。

两个带作用域路径现在首先键入真实文件 query `worktree-scope-proof`。严格 fixture 仅对 `/fixture/second/.worktrees/topic` 处该 query 返回 `notes/worktree-scope-proof.txt`；它拒绝空白/纯空格文件 query 与所有非实际文件目录。场景等待真实生产结果 ID `projects-search-file:/fixture/second/.worktrees/topic:notes/worktree-scope-proof.txt`，然后等待生产英文 `Loading...` 内容消失，并拒绝真实重试/错误控件。引擎驱动不使用 sleep 或直接请求。在清除输入并进入 `Open Settings` 进行本地命令导航之前，检查完成的精确 proof-query 线上格式。

原始最终 `/api/fs/find` 实际目录断言保留，并强化为要求**每个**文件 query 都是带生产 `limit=40&type=file` 线上格式、作用域到同一实际 worktree 的 GET。所有三个写入路径、Back/草稿与 `rejected: []` 断言保留。未改变任何生产搜索、debounce、焦点解析或 query 预算；未添加文件读取、预览路由、空 Focus 作用域或无关文件系统请求。

纯回归针对严格独立 Host 执行实际生产控制器与页面输入/命令回调，使用惰性 JSX 记录而非替换渲染器。它们验证：空白输入绝不查询文件；无 Focus 的非空输入绝不查询文件；显式实际 worktree query 返回 proof 文件并结算 pending/error 状态；选择本地命令在有/无 Focus 时取消计时器；键入较新 query 取消较旧计时器，249ms 时零文件调用，250ms 时恰好最终 query。新 fixture 测试先在旧空文件响应与空白接受上失败，fixture 变更后通过。假计时器仅限纯测试，绝不用于推进生产引擎时间。

当前聚焦验证：导航加现有 `projects-search.test.ts` 有 **35 个纯通过 / 4 个引擎跳过**。聚焦严格测试/场景 tsc、独立场景 tsc、JS 语法与生产图/四个生成脚本编译通过。Knip 未安装运行，报告 workspace 发现，包括通过 VM 回调 harness 演练的控制器导出；均未删除或抑制。更新后的导航场景仍等待 main 的串行引擎重跑；此 worker 未运行引擎或 UIKit。

## 运行时作用域后续（仅合成转发契约）

此后续仅改变导航严格 Host、测试、场景审计类型与本文档。不编辑生产 collections/runtime/state/search 归属者或其他归属者的 fixture。文件结果 query、所有三个精确写入、完整 MCP 输入与键盘 continuation、Back 草稿与 debounce 预算断言保持完好。Body `scope: 'project'` 与运行时 `expectedHost` 是独立契约；后者绝不改变变更 body 或目录。

`connection.list` 精确返回 `{connections,selected,runtimeScope}`。默认选中 ID 仍为 `settings-navigation-production`；第二个合成连接仅用于演练交接。`runtimeScope` 包含选中 ID 与确定性、显式合成的 UUID 租约，或在未选择构造函数 fixture 中为 `null`。每个有效 `connection.select({id})` 返回新快照并轮换租约，包括 A→B→A 与选择同一 ID。`connection.rename({id,version,label})` 遵循现有版本化元数据形状，返回快照而不轮换其租约，并拒绝陈旧版本或额外字段。无效控件保留当前快照。这些交接/重命名调用仅由纯测试直接演练；引擎能力列表未变，也不授予任一方法。未知调用与伪造租约控制 API 仍被拒绝。不伪造次级 Host 域线上数据。

`runtime.request` 信封仅允许 `path,method,body,expectedHost`。提供的 `expectedHost` 必须是恰好具有两个自有键 `hostID,lease` 的对象，且都与当前选中作用域精确匹配；字符串、数组、null/undefined、缺失/继承/额外键、错误 Host 与陈旧/非字符串租约均被拒绝。非 GET 方法需要它，即使元数据 POST 读取。作用域验证发生在域请求审计/dispatch 与任何写入之前。GET 上提供的作用域同样严格：A→B→A 不能复活旧的绑定读取。仅在已加入允许列表的路由上，旧版只读 GET 才可省略作用域；省略绝不授予变更或任意端点。没有选中 Host 就没有请求权威。

新落地的 state 归属者还在其已知 `runtime.stream` 与带 key 的 `runtime.stop` 信封上转发 `expectedHost`。这些现有 fixture 方法仅通过同一精确作用域验证器接受该额外字段；格式错误/陈旧提供作用域仍被拒绝。其先前未绑定形式与固定 path/key 限制保持不变，不新增能力，也不声称真实 Native stream 授权已被测试。

作用域归属者的 API 落地后，纯 harness 切换到原始生产 `runtime.ts` 的 `bindRequest()` 与 `connectionSnapshotFrom()`，仅将 `nsh.host.call` 替换为严格内存 Host。提供给原始 collection 生命周期与搜索回调的 `captureHostRequest` 端口返回该真实捕获 binder。测试验证调用者提供作用域对象的后续变更不会改变捕获请求；缺失/null 快照权威在 JS 中拒绝 POST/PUT/PATCH/DELETE，先于任何原生调用，包括仍具有正确选中 ID 但 `runtimeScope: null` 的旧版快照。现有导出的旧版 `request()` 仅作为未绑定读取检查。

Agents、Skills 与 MCP 各有一个真实 JS-binder continuation 在 await 之间暂停。合成 Native 侧在请求暂停期间选择 A→B→A；公开当前 Host ID 恢复但租约未恢复。恢复旧请求会以 `requests: []`、`writes: []` 且所有域数据未变而拒绝。陈旧绑定 GET 也被拒绝。捕获新租约后则允许精确原始有效变更作为阳性对照。请求审计行保留转发的 `expectedHost`，而写入行保持其原始精确 path/directory/body 形状。

生成的引擎场景还断言每个非 GET 与每个已知新绑定 collection/file-search 读取都转发 fixture 的精确运行时作用域。旧版全局 GET 不会被重新分类为绑定写入。在旧未绑定生产 API 上运行引擎预期会失败，而不是回退到推断选中 ID、dispatch 时新租约或放宽 fixture。

这些测试建立 JS 捕获/转发与**合成**作用域护栏的拒绝。UUID 不是真实 Native 凭证或权威。不建立真实 Swift 传输授权、Keychain 身份、平台隔离、引擎运行或 UIKit 行为。Main 在其作用域 API 落地后拥有串行八文件引擎批次。

作用域后续验证：导航文件中 **36 个纯通过 / 4 个引擎跳过**，包括原始实际文件结果/query 预算与所有三个编辑器线上契约。新作用域测试先在旧快照/未绑定写入 fixture 上失败，随后在严格协议下通过。聚焦严格测试/场景 tsc、独立场景 tsc、Host JS 语法与生产图/四个生成脚本语法通过。首次严格 tsc 尝试观察到并发归属者侧 `state.ts` TS2454 错误；该归属者更新后，同一命令通过且未在此编辑 state。Knip 以 `--no-install` 运行；其 workspace/动态控制器发现已检查并保持原样。未运行引擎、设备、主 bundle 构建、真实 Host、Git 命令或依赖安装。

## Main 串行引擎验证

后续 main 运行以 **40 通过、零失败** 完成：36 个纯用例与全部四个选择加入生产公开导航场景（`chat-mcp`、`root-global`、`scoped-search`、`switcher-search`）。命令使用 `NSH_SETTINGS_NAVIGATION_PRODUCTION_ENGINE=1` 与指向现有本地分发的显式 `NSH_BIN`。前一次尝试在引擎启动前有 36 个通过与四个 `spawnSync nsh ENOENT` 失败；没有放宽任何断言来修复该启动环境。

这验证无头 NSH 引擎中的真实生产 App 图，包括上述严格作用域转发、完整 MCP 编辑器输入、实际 worktree 搜索与保留 Back 草稿断言。它不建立 UIKit 几何、系统导航标题渲染、触摸手势、实际 Swift 租约准入或真实 Host 行为。

## Settings 页面生命周期迁移：回调 VM 适配器

Main 随后报告所有四个实际导航引擎场景通过。其最新更广批次为 **103 个用例：99 通过 / 4 失败**：三个导航纯回调用例在旧 `collectionEditorCallbacks` VM 端口处因 `TypeError: captureHostOperation is not a function` 失败；单独的 quota 可见性 fixture 失败属于另一归属者。Main 还报告两个 Context 引擎用例通过。这些结果保留为 main 报告的引擎证据，不是此 worker 执行的运行或 UIKit 接受。

生产 collection 现在构造 `settingsPageLifetime()` 而非 `settingsLifetime()`。旧 VM 仅提供 `captureHostRequest` 并仅观察 `settingsLifetime`，因此无法执行新生产入口。聚焦三用例命令在 loader 变更前复现了全部三个精确 TypeError。

导航 VM 现在提取并执行实际 `state.ts` `captureHostOperation` 函数声明，遵循现有 voice-confirm 生产 fixture 模式。根输入是 connection、runtimeScope、generation、readiness 与 foreground 的显式 signal 端口；请求使用实际 `runtime.bindRequest` 对未改动的严格合成 Host。返回操作保持不可变，保留其构造时 sender/作用域/generation，并使用原始 current/stale 检查。loader 观察**原始** `settingsPageLifetime` 函数的结果；该生命周期与 `settingsOperationLifetime`、事务或 collection 回调均不被空/伪造控制器替换。

VM signal 注册 effect 依赖，在去重微任务中调度变更订阅者，在重跑前移除旧依赖，并在清理时分离订阅。`untracked` 抑制调用者依赖收集。这仅在 collection 回调 harness 内替换旧的一次性 effect stub。JSX value/disabled/condition 属性被惰性观察；不执行原生渲染器或替代导航 UI。组件接收真实 page/entity/directory 与活动 prop getter，不改变生产 active 语义。

原始 MCP/Agents/Skills clear→连续键入值→Save 用例仍断言其精确最小线上格式与实际目录，现在还检查完整实时字段值。三个额外回归验证草稿编辑不触发权威/加载请求；作用域/generation 变化退役旧 lane；捕获的旧操作不能发送；确认前台续期导致恰好域所需 collection 读取（MCP 1、Agents 2、Skills 1）；脏字段在续期后幸存；Save 仅使用新精确 expectedHost 发送被触碰字段。所有回调均被处置以退役实际生命周期/effect。现有引擎 Back/草稿、完整 MCP 键盘 continuation、实际文件结果、query 预算与严格未知断言保持不变。

此仅适配器变更后的验证：`settings-navigation-production.test.ts` 中 **39 个纯通过 / 4 个选择加入引擎跳过**；聚焦严格测试/场景 tsc、严格 Host JS 语法、生产图编译与全部四个生成引擎脚本语法检查通过。未编辑生产源码或其他归属者 fixture。此 worker 未运行引擎、设备、main 构建、真实 Host、网络、Git 命令或依赖安装。Main 拥有串行引擎/批次重验证。

## 后台历史监视器：仅 jobs 根契约

Main 报告后续组合批次 **144 个测试：127 通过 / 17 失败**；三个导航引擎用例（`chat-mcp`、`scoped-search`、`switcher-search`）到达严格拒绝审计，因为新的共享根历史监视器读取了先前未列出的历史路由。Main 随后澄清精确 Web 归属：`SidebarBackgroundTasks.tsx` 第 87 行仅观察 `importJobsQueryOptions()`，而 `onboarding/HistoryImportStep.tsx` 第 31 行调用 `useImportJobQuery()`。`historyImportQueries.ts` 将它们映射为独立的裸 GET `jobs` 与 `job` 路由。因此根 fixture 不得仅因初始 Native 共享监视器也读取 `job` 就接受它。

只读 Native 追踪发现 `NativeSetupTourOwners` 创建共享 `setupHistory(undefined, operation)` 监视器。Projects 根 `NativeHistoryImportTaskEntry` 使用 `observeImport(..., 'tasks')`，`active` 限于 Projects 根；`observeImport` 还要求前台生命周期与当前 owner。Tour 步骤则要求 `'tour'`。旧控制器 `refresh()` 为任务读取 job 与 jobs；那是发送给 Tour 归属者的过度读取，而不是放宽此 fixture 的借口。本次更新期间，Tour 归属者改变了控制器读取准入。一个纯测试现在针对严格导航 Host 执行其真实 `createHistoryImport`：初始任务需求精确读取 `jobs`，去重需求不重读，空 jobs 调度一次 15s 后台检查，隐藏会取消它，隐藏刷新不执行请求。它检查已结算 `jobsReady`、无错误、无 scan/写入与**零** `job` 读取。它不替换或修改生产监视器，也不证明 UIKit 挂载/生命周期行为。

最终 fixture 变更仅允许精确 `GET /api/gcode/history-import/jobs`，无 query 或任何 body 属性（即使显式 `undefined` 也被拒绝）。它要求存在已针对精确当前合成 Host/租约验证的 `expectedHost`；此新路由有意不允许旧版无作用域 GET 兼容。响应为裸数组 `[]`，通过真实 `parseNativeImportJobs` 验证，而非 `{jobs:[]}`。不添加能力。`GET /job` 仍被拒绝：其合法 Tour null 回执由 `readImportReceipt` 处理，但此导航根绝不进入该表面，也不合成它。

纯负向回归拒绝缺失作用域、query/id/directory/额外字段、body/null/undefined 属性、POST/PUT/PATCH/DELETE、未知路径与所有 `job/scan/start/cancel/resume/dismiss/imported/sources` 调用。A→B→A 后捕获的旧 jobs 读取仍被拒绝且不能写入。每个生成的普通导航引擎用例现在还额外断言零 `/api/gcode/history-import/job` 读取，同时保留未改动的 `rejected: []`、文件 query 预算、实际文件结果、所有三个精确写入、完整 MCP 输入与 Back/草稿检查。首批协议/监视器测试在旧 fixture 上失败；仅 jobs 的最终用例在更新归属者上通过。

并发迁移的 `settings-controls` 导入 `./native-select`。回调 VM 将该精确无关 UI 叶子注册为惰性 `NativeSelect`，正如它已处理其他选择器叶子；真实页面生命周期、操作捕获、事务与 clear/type/save 回调仍被执行。此端口不声称任何选择交互或新 host 方法。

当前验证：**42 个纯通过 / 4 个引擎跳过**，独立场景 tsc、严格 Host JS 语法、真实生产图编译与四个生成脚本语法检查通过。聚焦严格 tsc 首次观察到外部归属者侧 `native-select.tsx` 错误（无效 `nsh.Input` 导入与不支持/可空性 props）；并发归属者修复后，重复运行仅保留第 46 行两个 `string | null | undefined` → `string | undefined` 错误。此文件未在此修改，该检查不能声称绿色。Knip 以 `--no-install` 运行；其现有 workspace 发现中没有导航/history-core/parser 条目。此 worker 未运行引擎/设备/main 构建/真实 Host/网络/Git/依赖操作。Main 拥有单例全批次重跑与 Tour/Voice 外层归属者运行时调查。

## 命令（在仓库根目录执行）

仅纯 Host 契约、生产辅助调用与图/语法编译：

```sh
bunx --no-install vitest run --config packages/nsh/vitest.config.ts packages/nsh/settings-navigation-production.test.ts
bunx --no-install tsc --noEmit --skipLibCheck --target es2023 --module esnext --moduleResolution bundler packages/nsh/tests/settings-navigation-production-scenarios.ts
node --check packages/nsh/tests/settings-navigation-production-host.js
```

仅 main，在其串行无头引擎窗口内：

```sh
NSH_SETTINGS_NAVIGATION_PRODUCTION_ENGINE=1 bunx --no-install vitest run --config packages/nsh/vitest.config.ts packages/nsh/settings-navigation-production.test.ts -t 'production public navigation:'
```

仅运行两个硬件带作用域导航用例，且无任何选择器覆盖：

```sh
NSH_SETTINGS_NAVIGATION_PRODUCTION_ENGINE=1 bunx --no-install vitest run --config packages/nsh/vitest.config.ts packages/nsh/settings-navigation-production.test.ts -t 'production public navigation: (scoped-search|switcher-search)'
```

Node/VM、Bun 图编译与 TypeScript 成功不建立 NSH 引擎、UIKit、设备、生产 Host、标题几何或原生 TabBar 正确性。
