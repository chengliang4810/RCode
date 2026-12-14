# 合成联系人描述符 / 原生原图预览

供 main 使用的独立、仅构建载体。使用真实的 `ContactAttachmentPreview`、类型化描述符解析器、捕获的 ResourceTransport、ResourceBridge 的 QuickLook/image/PDF/save/share 以及 `createResourceRouteExit` 进行父级退役。该 fixture 不修改任何生产所有者、附件选择器/上传策略、state、AppRoutes、HTML anchor、global-clear、SVG、通知或 project 代码。

```sh
NSH_BIN=/path/to/bin/nsh node packages/nsh/scripts/build-contact-resource-uikit.mjs
```

每次构建都会创建新的 `.nsh/contact-resource-uikit/<unique>/`、唯一 bundle ID、冻结的源码/类型图、真实 SDK、bundle/可执行文件哈希以及 `changedAfterSnapshot`。它会做类型检查/链接/签名，但从不安装、启动或运行引擎。不授予任何 Host/网络/凭据/Photos 访问权限。`actualPreviewValidated` 保持 false。运行时 UIKit 只会生成合成的 768×4096 PNG 和三页 PDF 内存字节；这些不是真实的 Photos/provider 原图。

为便于此功能 QA 载体，Swift 显式使用 `-Onone` 编译（manifest 中为 `swiftOptimization: Onone`），这不作为发布性能证据。此前的优化链接超时属于未完成构建，而不是通过状态的 fixture。全量生产源码编译可能会报告来自其他所有者冻结输入的不相关 actor-isolation 警告；本构建器不会修改它们。

仅由 main 执行的操作（每个分支使用全新 app）：

1. 确认 AX 应用名为 `Synthetic Contact Preview QA`，根安全区 padding 与 44pt 控件符合预期。`contact-resource-png` 或 `contact-resource-pdf` 会以完整的 generation-7 描述符打开真实联系人预览。来源保持不透明；不会发送任何 fs 路径或 URI。
2. 确认原生内容/缩略图，按下生产预览 action 打开真实 QuickLook。检查长图/PDF 行为，然后正常关闭。保存/分享只需取消；不需要真实用户文件或实际投递。
3. 使用原生的父级 Back 返回；它会等待生产退役端口。`contact-resource-audit` 会在根上显示计数器。`originalsRetained` 保持为 2；计数器是调用/读取观察值，不能证明系统呈现成功或物理文件被移除。
4. 独立运行：打开一个预览，并在新的预览/保存/分享之前按下 `contact-resource-reset`。这只会推进合成联系人的 generation，保持精确的运行时回执不变。新的原生呈现必须拒绝过期描述符；Refresh 也必须失败，并保留任何已显示的内容及其真实错误。不得为使测试通过而合成新的 generation、新描述符或新 lease。Back 仍会退役原始 lease。旧描述符/行仍为 generation 7，因此 reset 之后再次打开它们必须失败。
5. 进入后台会使合成运行时失效；应重启，而不是声称已恢复。保留 AX/截图/审计结果以及精确的 manifest/build ID。内容缺失或系统窗口实际未打开属于失败，而不是编译 PASS。

只存在精确的已认证内存路由：`…/contact/messages?limit=1` 与 `…/contact/attachments/att_png|att_pdf`。原始 GET 不带 generation 查询参数。当前行 generation 与 Host 回执分开校验；不暴露任何已拥有回合的路径。未知路由/超大正文会失败。原生原始字节保留在生产资源 lease 中；降采样缩略图不会替代原始 PDF/图片。

`resource-contact-generation.test.ts` 中的纯逻辑/原生回归执行生产 Swift 解析器/读取策略，以及在受控平台边界下抽取出的真实 present/close/release 主体。它们验证严格的安全整数/未知键、精确的新/旧 TS 往返、过期/reset/变更描述符的拒绝、原始捕获的 transport、待定权限复查期间的 lease 释放、同字节对等隔离以及原始内容保留。完整的真实 SDK 编译是单独的检查。实际 UIKit、Photos/provider 溯源、长图保真度与 PDF 行为仍由 main 负责，这些测试或该 fixture 的构建不能确立上述内容。
