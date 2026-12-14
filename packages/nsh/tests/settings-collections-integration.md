# Collections 归属者集成（2026-11-08）

## Main / settings 归属者契约

`settings-collections.tsx` 导出 `SettingsCollectionRoute`、`SettingsCollectionDraft`、`SettingsCollectionCallbacks` 与 `SettingsCollectionNavigation`。

- 保留路由对象上的可选 `collectionDraft: { editor: Row; config: Row; jsonc?: CollectionJSONCSource }`，并将其原样传递给 `SettingsCollection`。它是短暂的本地副本草稿，绝不持久化为导航/设置。`editor.name` 是提议的未使用副本名称；`config` 是完整捕获的源定义。`jsonc.raw` 仅包含所选定义及其注释，不包含配置文档中无关的凭证。打开/取消此路由不得执行 POST/PATCH/DELETE/PUT。
- 通过 `SettingsPage` 传递 `onCollectionDirectory(directory, route)`。使用所提供的确切 `directory`（包括为 Global 显式传入 `undefined`）替换当前 collection 路由。同时转发其 `entity/create/target/collectionDraft`。collection 归属者在调用前确认脏编辑器变更。不要在此回调上应用普通的继承目录回退。不要选择第一个/最近的项目。行、编辑器、目录请求与项目写入继承此捕获目录；显式全局配置路由在同一捕获 Host 操作上保持全局。
- 传递 `onCollectionNavigation({ blocked, back })`。使用与 `SettingsProjectsPage` 相同的 NavPage `popOnBack={!blocked}`、`popOnSwipe={!blocked}`、`onBackPress` 契约。`back()` 拥有丢弃确认，并仅在接受后调用现有 `onBack`。替换所属路由会释放此注册。
- 搜索发出现有 `{page, target}` 契约。`SettingsCollection` 自身在加载前调用 `prepareCollectionSearchTarget(page, target)`，打开未保存草稿，并准备 MCP 本地/远程可见性。路由时保留 `target`；不要将其解析为仅页面操作。原生字段定位在布局后使用实测 View/Scroll 坐标。

## 面向 Voice 归属者的纯 VM loader 契约

保留生产 `settings-collections-core` 与 `settings-protocol` 导入。求值 `settings-collections.tsx` 时添加以下模块映射：

```ts
import * as collectionOperations from './settings-collection-operations';
import * as collectionScope from './settings-collection-scope';
import * as collectionJSONC from './settings-collection-jsonc';
import * as settingsSearch from './settings-search-core';

// Real operation/search functions; do not replace with empty callbacks.
'./settings-collection-operations': collectionOperations,
'./settings-collection-scope': collectionScope,
'./settings-collection-jsonc': collectionJSONC,
'./settings-search-core': settingsSearch,
// Inert JSX component ports, consistent with the existing callback-only harness.
'./settings-collection-kv': { SettingsCollectionKV: 'SettingsCollectionKV' },
'./settings-collection-picker': { SettingsCollectionPicker: 'SettingsCollectionPicker' },
'./settings-collection-plugins': { SettingsCollectionPlugins: 'SettingsCollectionPlugins' },
'./settings-collection-directory': { SettingsCollectionDirectory: 'SettingsCollectionDirectory' },
'./native-sheet': { NativeSheet: 'Sheet' },
```

collection 页面没有初始项目列表请求。打开其项目选择器会通过其捕获操作读取 `/api/config/settings`。Models/Agents 是子选择器归属者；惰性 JSX 不得将其作为替换渲染器执行。现有页面保存与作用域断言保持不变。

## 验证边界

此归属者仅运行源码类型检查与聚焦纯 Vitest 测试。不授权 NSH 引擎、设备、真实 Host、Git/GitHub、依赖安装/变更或付费服务。Main 拥有串行完整套件与引擎重跑。纯回调测试不建立 UIKit 字段定位、Sheet 呈现、键盘焦点、脏滑动返回或实际 Host 行为。

## 已实现的操作与恢复

### 现有 Agent 作用域移动

`settings-collection-scope.ts` 拥有 `draft → write-unknown → copied → cleanup/delete-unknown → done`。它捕获当前 Markdown 与 JSONC 源、检查精确目标路径并拒绝已存在的目标。普通 Markdown 到项目移动保留每个字节；合并源/编辑草稿保留未知、嵌套、null 与 false 字段值。JSON `system` 文本成为原生 Markdown 主体。现有内置 Agent 没有旧定义可移除，并保留普通带作用域覆盖 PATCH 行为。

- 项目目标：使用当前元数据的 `projectMd.path`，通过现有 `POST /api/fs/write?directory=captured` 写入完整 Markdown，验证精确字节，然后仅通过 `DELETE /api/config/agents/:name {scope:from}` 移除捕获的旧作用域。
- 全局目标：使用 `GET/PUT /api/config/global/opencode` 并插入完整原生 Agent 条目，同时保留所有无关 JSONC 文本。Markdown 主体成为原生 JSON `system` 值。已存在的冲突 frontmatter `system` 加上不同主体，必须在移动前在编辑器中显式解决；操作绝不静默丢弃其中一个。
- `unknown` 目标写入恢复是只读的。ACK 之后，失败的 GET 绝不重复写入或回滚目标。未知 DELETE 首先检查原始精确源；只有后续显式清理操作才能移除权威上仍存在的源。已确认的 DELETE 在读取失败后绝不重放。
- 源编辑、目标编辑、新暴露的未捕获下层定义与身份冲突会保留两个定义并呈现可恢复失败，而不是删除未审查数据。待处理 journal 冻结捕获的编辑器与目录，参与脏 Back 处理，并仅在显式同 Host 操作替换后恢复。
- 在删除捕获的 JSON 源之前，新的元数据响应必须显式报告整个旧作用域中没有 Markdown（`projectMd`/`userMd`）。这会检查解析器的复数、旧版与分组文件优先级，而不仅是先前捕获的文件路径。如果删除第一个 Markdown 暴露出未捕获的旧版 Markdown，清理会在第二次 DELETE 之前停止，并保留该文件、JSON 与已确认目标。

当前上游证据：`agents.js` 的 `writeNativeAgent`/`updateAgent` 仅写入所选目标，`deleteAgent` 每次移除一个精确请求作用域的源。`config-entity-routes.js` 注册元数据/配置 GET、带作用域 PATCH/DELETE 与全局 raw GET/PUT；它没有原子跨作用域移动或持久操作回执。`fs/routes.js` 认证不受限读取，但将 fs.write 限制在 workspace/GCode 根，因此全局写入不得改变捕获目录以绕过该边界。两个写入路由都不暴露针对其他客户端同时写入的 compare-and-swap。此实现检查捕获身份与显式阶段；它不声称这些路由不支持的跨客户端原子性。

### 命令 JSONC 副本

`settings-collection-jsonc.ts` 在没有新依赖的情况下读取 JSONC 偏移。它接受 BOM、行/块注释、尾随逗号、转义字符串与嵌套未知值。复制的值与附加的前导注释从捕获原件中切片；编辑字段仅替换其值跨度。保存时，它读取最新目标并追加新条目，同时保留原始条目与每个无关字节。源元数据在写入前拒绝介入的 Markdown/JSON 名称冲突。

UI 为用户作用域选择规范的全局 raw 路由。对于项目作用域，当捕获源文件属于该 workspace 时使用它，否则在显式选择的目录中使用 Host 文档化的新项目 JSONC 位置（`config-files.js` `paths.projectPath`：`.opencode/opencode.jsonc`）。dispatch 后，`unknown/confirmed` 重试仅 GET 已保存条目。任何复制/取消操作在 Save 之前都不写入。

### 插件批量回执对账

`settings-collection-plugins-core.ts` 为每个条目保留一个回执，并隔离部分失败。Refresh 仅以 GET 调用 `reconcile`；此路径中没有更新重放。

- 固定重写会验证新 spec、原始 sourcePath/scope/options 以及旧条目不存在。它有意接受新 ID：`plugins.js:listPluginEntries` 从 `scope:spec` 派生 ID，因此成功的 spec 重写会改变 ID。
- 运行时更新要求捕获的非空条目 ID、sourcePath 与 user/project 作用域。它会验证该精确条目的 ID/spec/path/scope/options，然后读取运行时包目标及其捕获的期望版本，或相对于捕获基线的实际版本变化且没有 outdated/updating 标志。选项变更或缺失源身份会使回执保持 unknown，即使运行时版本前进。其他包/版本/源不能确认它。
- 未确认回执同时预留原始与重写身份，因此列表刷新不能在新 ID 下偷偷加入第二次更新。缺少版本/身份权威会使回执保持 unknown 并保持 Refresh 可用；其他条目仍可完成。已 ACK 条目在后续清单读取失败后仍保持完成。

这些是源码/纯操作保证。上面的 UIKit 与真实 Host 验证仍归 main 与独立 oracle。

## 稳定点验证

2026-11-08，oracle 后续之前的初始稳定点：

- `bunx tsc --noEmit -p packages/nsh/tsconfig.json`：通过；未排除任何生产文件，未使用 `any` 转换绕过收窄。
- 九个聚焦 collection/scope/JSONC/plugin/request-scope/locale/type-boundary Vitest 文件：68 个测试通过。
- `settings-navigation-production.test.ts` 过滤到 `hardware shortcut driver contracts|settings navigation strict production Host`：40 个通过，6 个引擎用例未运行。
- 此归属者未运行引擎、设备、真实 Host、Git/GitHub、付费服务、依赖安装/变更、完整 workspace 套件、iOS 构建或 dead-code。Main 保留串行构建/完整套件/dead-code 与独立运行时/oracle 检查。

Oracle 后续：两个复数/旧版 Markdown 加 JSON 回归与四个运行时选项/缺失身份回归最初在生产核心上失败。修复后，四个聚焦 scope/plugin/request-scope/JSONC 文件全部 50 个测试通过，完整生产图 TypeScript 检查再次通过。测试断言只删除第一个捕获的 Markdown、重试绝不发出第二次 DELETE、未知插件恢复仅使用 GET，且 update dispatch 计数保持为一。
