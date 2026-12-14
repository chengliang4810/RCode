# State 所有者交接：history / Host lease / notification catalog

## 已实现的边界

- `history-presentation.ts` + `state.createChat`：可选的同步 flush 前数据回调、投影后的最终 footer 事实、成功历史/呈现/失败/reset 权威，以及带作用域的已挂载所有者/历史 generation。未改动 application/footer/UI/offset 写入方。
- `runtime-scope.ts` + `runtime.ts`：严格的 Native scope 解析、冻结的捕获 sender、带作用域的 GET、所有非 GET 都必须携带 scope、原始状态/正文解析器边界、实际连接快照解析。没有 `runtime -> state` 导入，也没有 Native 范围内的隐式 scope 注入。
- `state.ts`：直接采纳 select 快照、真实的可选 authorization 字段、scope/元数据栅栏、按需前的前景快照、同 Host 仅重建 Chat 操作（保留 messages/window/row 引用/草稿所有者、固定旧 sender、不重放未知写入）。`captureHostOperation()` 是页面所有者组装接缝。
- 根通知目录：现有 refresh 写入方发布域成功/完整性回执。await 会加入/复用该写入方，拒绝部分/失败/过期权威，并接受真正的空成功；独立的页面写入方不能把替代数组借给先前的根回执。

集成契约见 [history-presentation-contract.md](history-presentation-contract.md)、[runtime-scope-contract.md](runtime-scope-contract.md) 和 [notification-catalog-contract.md](notification-catalog-contract.md)。它们包含精确的 main props、常驻 Tab/route 操作生命周期，以及具体的 Voice 能力重新获取阻塞点。

## 实际运行的纯逻辑检查

最终针对性命令，全部 **10 个文件 / 224 个测试通过**：

```sh
bunx --no-install --package vitest@4.1.11 vitest run \
  --config packages/nsh/vitest.config.ts \
  packages/nsh/notification-catalog-state.test.ts \
  packages/nsh/runtime-scope-state.test.ts \
  packages/nsh/runtime-scope.test.ts \
  packages/nsh/history-presentation.test.ts \
  packages/nsh/history-state.test.ts \
  packages/nsh/chat-authority-state.test.ts \
  packages/nsh/transcript-actions-state.test.ts \
  packages/nsh/state.test.ts \
  packages/nsh/chat-goal-state.test.ts \
  packages/nsh/context-usage-route.test.ts
```

证据分组保持彼此独立：

| 分组 | 针对性测试 | 证明内容 |
| --- | --- | --- |
| History 呈现 | 15 | 真实 createChat 写入方 + 依赖追踪的批量观察者能同时看到最终 facts/rows/footprint；error/reset/repair/gap/callback/操作计数守卫 |
| Runtime 工厂 | 6 | 严格解析、不可变 sender、拒绝非 GET、原始契约、无隐式 Native 注入/重放 |
| Runtime state | 14 | A→B→A、前景快照顺序、同 Host 的 window/row/draft 身份、旧 reads/prepare/ACK/compiler/materializer 栅栏、重复 fixture-lease 重建 |
| 通知目录 | 26 | 完整/空成功、共享根 flight、域失败/部分/重试、dirty tips、Host/auth/lease/page/refresh 栅栏与数组所有权 |
| 现有针对性界面 | 163 | History、authority、transcript actions、Context observer、Goal 以及现有 state 行为 |

`tsc -p packages/nsh/tests/runtime-scope-tsconfig.json --noEmit` 通过，包含新测试和真实源码依赖闭包。另一个 `bun build packages/nsh/state.ts --target=browser --external nsh --outfile <temporary-output>` 也成功（54 个模块）；这属于隔离的静态打包，不是 main/NSH 引擎构建。

包级 `tsc -p packages/nsh/tsconfig.json --noEmit` 也尝试过。结果未通过：GUI browser test 无法解析两个现有模块导入，并且缺少一个 value prop，同时该包配置省略了共享的 desktop Window 声明。针对性配置显式包含了现有 desktop 声明，且不包含无关的 browser test；它并未屏蔽归属的 state/runtime 源码中的诊断。

离线缓存的 `knip@5.80.0 --no-exit-code --include files,exports,nsExports,types,nsTypes,enumMembers,duplicates --reporter json` 已运行。报告在整个仓库范围内仍不干净（123 个未使用文件，437 条问题记录）。在归属模块中，它报告了面向根的 `captureHostOperation`、`awaitNotificationCatalogReady`、`resumeChatOperations` 导出以及 catalog state type 尚未被应用消费。这些是有意保留、等待 main 集成的点，并未为掩盖报告而删除。

## 已验证变红并恢复的守卫

使用精确的本地补丁（不使用 Git 命令），临时断开了可选的历史回调：最终耗尽时的批量呈现回归以零条终止通知失败。恢复回调。临时移除传出的 expectedHost：捕获 lease 的 GET/POST 测试对两个请求均失败。恢复 expectedHost。上述所有最终检查均在恢复之后运行。

## 未完成或未声称的内容

未执行任何引擎、UIKit、设备、真实 Host、网络验收、main 构建、Swift 编辑、依赖安装或 Git 操作。工具发现未暴露可用的 subagent/委派工具，因此本证据没有独立的委派审查。

Main 仍负责实际的应用通知 props/recover 触发、稳定的 route/Tab 显示生命周期，以及业务/Settings 操作所有者重建。特别是，所提供的 Voice 生命周期引擎红灯可由固定的 settingsLifetime epoch 与构造函数捕获的 request/scope 解释；新的 state 工厂与纯逻辑重复 lease 测试不能替代修改该所有者并重跑其引擎测试。

未启用任何生产 footer 实验，未添加 offset/inset 补偿，也未修改滚动阈值。Main 提供的 build6 fixture 数值仅为 fixture 证据。本交接不声称真实生产 Host 的 53pt 跳动、footer 部分收缩或 UIKit 发布问题已解决。
