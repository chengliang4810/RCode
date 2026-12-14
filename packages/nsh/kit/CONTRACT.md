# `packages/nsh/kit` 重构共享契约

## 目标
用 `packages/nsh/kit/` 中 Solid 风格的基元替换 `packages/nsh` 各处原始且重复的 NSH Signal/fetch/cache/event/timer/form 样板代码，目标是在**零功能回归**且**信号响应粒度更细**的前提下减少约 50% 的代码行数。

## 基元（`import { ... } from './kit'`）
1. **`createScopeLane(options?)`**（`kit/scope.ts`）
   - 统一的 Host/Lease/Lifecycle 权威通道，自带自动 `AbortSignal`。
   - 替代 `createPageOperations`、`settingsPageLifetime`、手写的 `replaceLane` 粘合代码以及 `let alive = true` 守卫。
   - 在纯逻辑/无头模块中，`createLaneOwner(initial?)` 替代 `createSettingsLaneOwner`。
   - `createActive(active?, requireLifecycle?)` 替代重复出现的 `alive && active() && lifecycle() === 'active'`。
2. **`createStore(initial)` / `createKeySet()`**（`kit/store.ts`）
   - Solid 风格的 `[state, setState] = createStore(...)`：逐字段 Signal、批量 `setState(partial)`、`Object.is` 去重、`setState.reset()`、`setState.peek()`。
   - 替代 `*-core.ts` / `*-model.ts` 中 `changed(snapshot())` 这种粗粒度单信号反模式。
3. **`queryClient` / `createQuery` / `createInfiniteQuery` / `createMutation`**（`kit/query.ts`）
   - 带 key 的 LRU 缓存 + 在途请求去重 + `staleTime` + `keepPreviousData` + 运行时事件触发的 `invalidateOn` + `refetchInterval`。
   - 替代手写的 `sequence++ / attempt / loading / error` 循环、`createReadSWR`、`workspaceStatuses` 以及散落各处的 `*Revision` 跨页面信号。
4. **`kit/primitives.ts`**
   - `createTimeout`、`createInterval`、`createDebouncedCallback`、`createThrottledCallback`、`createDebouncedSignal`、`createRuntimeEvent`、`createStorageSignal`、`createPullToRefresh`、`createToastSignal`、`createConfirmAction`。
   - 全部自动注册 `cleanup()`。
5. **`createForm(initial, options?)`**（`kit/form.ts`）
   - 细粒度的表单草稿、`dirty()`、`changed()`、`validate()`、`confirmDiscard()`、`hydrate()`、`acceptBaseline()`。

## 强制重构规则
1. **保留 100% 的可观察行为、testID、accessibilityLabel、i18n key 以及 lease/authority 不变量。**
2. **不要删除或修改无关的现有注释。**
3. **注意 NSH 测试装置**：许多 `packages/nsh/*.test.ts` 测试使用 `ts.transpileModule` 转译源文件，并 stub `require(...)` 导入（例如 `'./page-operations'`、`'./settings-controls'`、`'./read-swr'`）。
   - 编辑任何文件之前，务必 grep 引用该文件的测试！
   - 要么保持公共导出向后兼容，要么同步干净地更新对应的测试 stub，并且用以下命令运行所有受影响的测试文件：
     `bunx vitest run --config packages/nsh/vitest.config.ts <test-files>`
4. **消除真正的冗余，绝不压缩或牺牲可读性**：删除重复样板、死包装、手写的 seq/alive/timer/event/cache/snapshot 管线以及多余的桥接层——保持代码干净、符合 TypeScript 惯用法！
5. **检查 TypeScript**：运行 `bun run --cwd packages/nsh nsh:check`（忽略 `../ui/src/*` 和 `history-grouped-layout-fixture.tsx` 中已存在的错误；在你改动的任何文件中引入的新错误必须为零）。
