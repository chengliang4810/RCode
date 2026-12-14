# Changes diff 布局消费方接缝

## 本地源码证据

- Web 的 `packages/ui/src/components/views/DiffView.tsx` 声明了 `SIDE_BY_SIDE_MIN_WIDTH = 1100`，且 getLayoutForFile 会优先遵循显式的 inline/side-by-side。动态模式下，新文件或视口宽度小于 1100 时返回 inline；否则返回 side-by-side。它使用 useDeviceInfo 的 screenWidth，而不是 Sheet 宽度或移动端专用覆盖值。对于已存在的文件，1100 本身会选择 side-by-side。
- Web workspace 的新文件元数据表现为 index/working_dir 等于 A 或 ?。历史规范元数据是 status=added；tool-patch 元数据在 diffPatchUtils 中通过精确的 `--- /dev/null` 标记识别。仅凭旧文本为空并不能证明是新文件状态。
- 本地的 `packages/nsh/.nsh/types/nsh/base.d.ts` 将 DiffLayout 定义为 split | unified，且 DiffViewProps.layout 接受该类型。未拉取任何远程文档；未调用 Context7。

## 已实现的消费方

`chat-changes-layout.ts` 导出：

```ts
type NativeDiffLayoutPreference = 'dynamic' | 'inline' | 'side-by-side';
nativeDiffLayoutPreference(value: unknown): NativeDiffLayoutPreference | null;
nativeDiffLayout(preference: unknown, viewportWidth: number, isNew: boolean): 'unified' | 'split';
```

NativeComposerChanges 与 NativeChangesSheet 都接受可选的 `diffLayoutPreference?: NativeDiffLayoutPreference | null`。该 prop 会经由 SheetPage/Content/NativeChangeDiff 转发到 NativeDiffDocument。原生 DiffView 在 inline 时收到 unified，在 side-by-side 时收到 split（包括窄屏/新文件），在 dynamic 时遵循 Web 的视口/新文件规则。

null、undefined 以及无效的运行时值都保持未知。仅用于显示的兜底是 unified；它不会伪造一个已确认的 inline 设置、修改偏好、清除错误或执行写入。无效的视口宽度同样会选择仅用于显示的 unified 兜底。该消费方中不存在设置请求、新 store、本地持久化、Host 兜底或额外同步所有者。

新文件元数据的计算与视口布局相互独立。布局选择是 O(1) 的；它不会解析 patch、克隆正文、扫描文件，也不会在视口/偏好变化时发起请求。归属的元数据来自现有已选 reader 快照。历史元数据从不查询当前 Git。HistoricalChange 现在可选携带经校验的 added/deleted/modified/renamed 状态；历史按需读取会保留该状态，且不改变正文校验或权威性。来源状态优先于冲突的 patch 标记；只有在状态缺失时才使用 patch 标记。

Reader 身份、owner.draft、generation 的编辑 revision、unknown journal、Each diff key、DiffView 源字符串、source-hunk 映射、selection/native ref 以及 preview 回调均保持不变。新增设置不属于任何 remount key。

## 规范 appearance/application 接缝

以下文件被刻意保持未改动：appearance.tsx、appearance-core.ts、application.tsx、state.ts 和 settings-preferences-core.ts。

Main 现已安装并验证 appearance-core 的字段/解析器以及全部三个 application prop。当前源码确认解析器位于 appearance-core.ts:176，props 位于 application.tsx:1406/1523/2142。Main 报告 73 个 appearance-core 测试通过。以下 schema/默认值规则描述该共享所有者的契约；它们不再是待组装的项。Settings capability 元数据仍由 preferences 所有者负责。

1. 在 appearance-core.ts 的 NativeAppearance 中添加以下字段（AppliedNativeAppearance 会继承它）：

   ```ts
   diffLayoutPreference: NativeDiffLayoutPreference | null;
   ```

2. 在现有的成功路径 appearanceFromSettings 中，使用纯消费方校验器解析同一 Host 快照：

   ```ts
   import { nativeDiffLayoutPreference, type NativeDiffLayoutPreference } from './chat-changes-layout';

   diffLayoutPreference: settings.diffLayoutPreference === undefined
     ? 'inline'
     : nativeDiffLayoutPreference(settings.diffLayoutPreference)
   ```

   在已确认成功的 settings 对象中缺失该字段时，使用 Web 的 inline 默认值（useUIStore 初始值）。显式无效的值会变为 null。失败的 settings GET 绝不能走这条缺失字段路径，也不能发布一个成功的默认值。保持现有规范刷新的先前快照/错误处理：同一 Host 读取失败时可保留先前已校验的偏好及其现有错误；没有先前快照则视为未知。Host 切换沿用现有的 sourceHost/scope 重置。新偏好仅存在于 JS 层；不要将其加入 appearance.apply 或 Swift override DTO。

3. 从现有的当前 Host 规范信号把该字段传给**全部三个**生产入口。application.tsx 中当前的位置是：第 1407 行的 NativeComposerChanges、第 1524 行 Chat 的历史/工具 NativeChangesSheet，以及第 2143 行 project 的 NativeChangesSheet：

   ```tsx
   diffLayoutPreference={nativeAppearance.current()?.diffLayoutPreference ?? null}
   ```

   这是对现有根快照的读取，不是请求，也不是第二个 store。若 appearance 所有者改为暴露规范 getter，则通过同一 prop 传入其可空且经校验的值。不要在页面构造时解构/冻结该信号。

4. settings-preferences-core.ts 中的 Settings capability 元数据归 preferences 所有者；本任务不修改它。带有规范状态的历史调用方必须在其现有 HistoricalChange 元数据中包含该状态；对于完整文本对中缺失的元数据，不得根据其空的原始侧进行猜测。

## 纯逻辑红/绿证据与限制

`chat-changes-layout.test.ts` 编译并执行真实的生产 Changes JSX，通过公开的 Sheet 与 Composer props 传入经校验的偏好，并观察原生 DiffView 边界。Composer 测试装置在已选中的真实 reader 周围打开其发出的 Sheet props；它不模拟原生手势。原生基元与无关的 Workspace UI 是观察边界。reader、正文校验、状态元数据和导航辅助函数都是真实的生产代码。

初始消费方回归：**6 失败 / 6 通过**。失败项是显式 split/dynamic-wide 被硬编码为 unified，以及公开 prop 转发；hunk 导航/过期完成此前已通过。随后一个单独的历史按需测试因 status=added 被丢弃而失败。在修复消费方与元数据之后，**13 个针对性测试通过**。

合并 Changes 校验：**7 个文件 / 81 个测试通过，1.98s**。其中包含现有的严格历史权威、unknown journal、回调以及同 Host lease 替换的 draft/generation 回归。新增测试覆盖 1099/1100 边界、窄屏/新文件上的显式 split、公开 prop 链、未知/无效校验、2000 行源引用的稳定性以及不新增 Git 请求、历史/当前隔离、归属的 added 状态，以及两种布局下原始 DiffView 的 hunk/target 导航。完整的 NSH TypeScript 和四文件 Bun 语法转换均通过。

Dead-code 已执行并检查：layout helper、Changes 消费方或 model 均无报告；现有 workspace/configuration 提示仍然存在。没有为压制这些提示而删除任何条目。

VM 检查会输出布局 props、引用/操作契约以及真实回调。它不运行原生 diff 渲染、不校验选择手势、不测量 resize 延迟、不证明响应式更新期间原生挂载的稳定性，也不建立 UIKit 一致性。在规范 appearance 组装完成后，由 main 负责独立的 oracle 审查以及引擎/UIKit 测试，覆盖切换偏好并 resize 已打开的 diff、历史/workspace 文件、原生选择、预览行、大型 diff 以及 lease 变化期间的 commit 草稿。在这些检查通过之前，这仍是一个未完成的 1:1 验收项。

本任务未执行任何引擎、设备、真实 Host、Git、依赖变更或付费请求。

## Oracle P2：工具元数据必须保留规范文件状态

第一次实现虽然在 Changes 历史中保留了状态，但 NativeToolFile 以及两个 nativeToolDetails 适配器在此前已将其丢弃。一个已完成的工具快照 status=added、before=''、after='historical text' 且没有 /dev/null patch，本身已是完整的正文权威，因此任何 hydration 都无法恢复丢失的状态。随后 dynamic-wide 会把该文件当作 modified，并选择 split。

生产修复仅限于 transcript-tools-model.ts：NativeToolFile 现在暴露可选的 added/deleted/modified/renamed 状态，且 metadata.files 与 metadata.filediff 都通过同一个私有校验器只保留这些经校验的精确枚举值。不会从旧文本、工具完成状态、patch 计数或当前 Git 推断状态。路径、正文和应用转发契约保持不变。规范 appearance 解析未被修改。

新增测试执行 nativeToolDetails → 真实 createChangesReader → nativeDiffIsNew → nativeDiffLayout。修复前，transcript-tools-model.test.ts 为 **8 失败 / 26 通过**（两个适配器各涉及四个枚举值）。修复后，全部 **34 个测试通过**。added 且具有完整文本对时，在宽屏 dynamic 模式下使用 unified 且零请求；非 added/缺失/无效的元数据不会根据 before='' 伪造出 added。单侧 added 快照仍只请求其精确的历史端点，若仍不完整则保持不可用，绝不会查询当前 Git。

oracle 修复后的合并校验：**8 个文件 / 115 个测试通过，1.82s**；完整的 NSH TypeScript 与两文件 Bun 语法检查通过。Dead-code 已检查；唯一相关报告是现有的 NativeToolField 导出，未作改动或删除。reader/draft/unknown journal 回归仍包含在内。该修复已准备好由原 oracle 重新审查；未声称任何引擎/UIKit 结果。
