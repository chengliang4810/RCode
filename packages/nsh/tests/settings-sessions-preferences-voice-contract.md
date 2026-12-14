# 设备聊天偏好与语音

通用页通过 `chat.subagent-read-only-banner` 定位子会话输入开关。旧会话设置页已移除，原生认证桥独立保留。

## Review 集合与独立 oracle

| 生产 owner | Oracle / 回归 |
| --- | --- |
| `settings-preferences-device-core.ts` / `settings-preferences-device.ts` | `settings-preferences-device-core.test.ts`：缺键默认、false round-trip、串行合并、写失败保留 consumer、损坏数据不覆盖 prior |
| `settings-voice-catalog-core.ts` / `settings-voice-catalog.tsx` / `settings-basics-core.ts` | `settings-voice-catalog-core.test.ts`：真实 say route、原生 name→identifier 唯一映射、未知/重复名字拒绝；既有 Voice confirm production / operation recovery 继续验证真实原 scope、ACK/unknown journal 和音频取消 |

## main：设备偏好 root 接线

从 `settings-preferences-device.ts` 导入 `deviceChatPreferences` 与 `deviceChatPreferenceStore`。真实应用 root 启动时调用一次 `load()`；失败保留 prior 并展示可重试错误，不能仅等打开设置页才初始化 Chat 消费。Storage 键为 `chat-preferences-v1`，设备全局，不按 Host、租约或目录重置。

| 字段 | 首次成功读取缺键默认 | root / consumer 合同 |
| --- | --- | --- |
| `allowPromptingSubagentSessions` | false | main 把实时 getter 注入 Chat 的 send/command 核心 admission；仅普通 child session（权威 parentID）受限，设置 true 才可发。UI 输入/发送禁用须来自同一 authority；不能仅隐藏按钮，也不能限制 Bot 或正常 parent session。未知时拒绝 child 发起新 prompt；恢复读取不重放任何 prompt。 |
| `collapsibleUserMessages` | true | `application` 的 `NativeTranscriptBody.collapsibleUserMessages` 改为 `deviceChatPreferences()?.collapsibleUserMessages`，替换现有 Host appearance 来源；未知时不猜 true。每次设备保存成功立即影响同一已挂载 Chat，不 remount、不改源正文或手写滚动补偿。 |
| `persistChatDraft` | true | main 向 draft owner 注入 getter。false 时普通可编辑草稿保持会话内存，不从旧普通草稿自动恢复、不写新的普通草稿；切回 true 以当前编辑内容重新建立 durable baseline。已有 durable 普通草稿由 owning draft lane 用 revision/CAS 显式处理，失败保留并提供重试。绝不可清除 pendingSend、queueEdit、new-session receipts、未知发送 journal 或附件引用；它们是恢复操作记录，不是普通可选草稿。 |

`null` 是尚未得到设备 authority，不是 false。只有 Storage 缺键才采用上表默认；损坏 JSON、非布尔值或 I/O 失败抛错并保留 prior，绝不偷偷覆写为默认。保存串行读取最新存储、合并本次字段、持久化成功后发布；失败 UI 草稿保留。三个字段继续 `local:true`，`settingsPreferencePatch` 继续拒绝它们，禁止 PUT Host。Host 切换不清设备偏好；根销毁不清已保存值。
