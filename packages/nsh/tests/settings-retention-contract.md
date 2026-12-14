# 会话保留验收

桌面和移动端在设置的通用页显示会话保留和手动清理。搜索启用自动清理、保留时长、会话过期时、手动清理可定位对应控件。

## 运行时约定

- `GET /api/config/settings` 返回 `autoDeleteEnabled`、`autoDeleteAfterDays`、`sessionRetentionAction`。默认关闭自动清理，保留 30 天，选择归档。天数仅接受 1 至 365 的整数。客户端不从设备旧偏好恢复开关。
- 保存时对 `/api/config/settings` 发送 PUT，只包含变更字段和旧三字段组成的 `expectedRetention`。保存后重新读取核对。后台负责定时执行，客户端不扫描目录、不逐个归档或删除。
- 每个桌面窗口和移动端连接使用不同的 `ownerID`。当前会话变化时向 `POST /api/session/retention/protect` 提交 `protectedIDs`，每 20 秒续期，清空时提交空数组。运行、草稿及关联会话的保护由宿主在执行时复核。
- 打开页面读取 `GET /api/session/retention/status`。刷新候选向 `POST /api/session/retention/preview` 发送当前保护列表和 `expectedRetention`。立即清理会重新预览，按实际动作和数量确认。仅确认后向 `POST /api/session/retention/run` 发送 `planID` 和最新保护列表。
- 取消、切换连接或修改设置使确认失效。预览或配置冲突后重新加载。请求结果未知时读取宿主记录核验，不自动重试。单项失败重试需要带 `ids` 的新预览和独立确认。

## 验收

1. 在临时数据目录创建至少七个独立测试会话，保留最近五个，另外两个应早于保留期限。打开通用页，确认开关默认关闭，刷新前候选数量未知。
2. 分别验证保留天数的空值、小数、0、1、365 和 366。保存后重开，检查设置值。用两个窗口并发修改开关和清理方式，后一窗口应提示冲突并要求刷新。
3. 预览归档，取消确认，核对会话未变。再次预览后在另一个窗口打开候选会话，确认执行，核对该会话仍受保护。检查结果列表和归档时间。
4. 使用独立测试会话验证永久删除确认。检查运行中的会话、子会话及有子会话的父会话受到保护。清理过程中切换连接，检查另一连接未收到旧计划。
5. 模拟丢失响应并重开页面，检查能从宿主恢复结果。验证单项失败可单独重试，未知结果只能核验。
6. 在仓库根目录使用 `node node_modules/vitest/vitest.mjs run --project @jimuqu/nsh --maxWorkers=1 packages/nsh/settings-retention packages/nsh/settings-controller-lane-recovery.test.ts packages/nsh/settings-request-scope.test.ts packages/nsh/settings-search-core.test.ts`。设置 `NSH_RETENTION_ENGINE=1`、`NSH_BIN` 和 `GCODE_TMP_DIR` 可一并运行原生引擎夹具。另运行 `bun run --cwd packages/nsh nsh:check`。
