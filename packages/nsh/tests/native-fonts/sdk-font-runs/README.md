# Native fonts fixture carrier

本目录记录 NativeFontsFixture 载体的构建与验证方式：carrier 位于 `packages/nsh/.nsh/native-fonts/<stamp>/NativeFontsFixture.app`，同目录 `fixture-build.json` 冻结源码与 face 的 SHA，`sdk-handoff/` 保存 SDK manifest 与 `preservation.json`。

- 载体用于验证 CTRun 文本测量与字体装配，不修改生产实现。
- 验证顺序：typecheck → bundle → 链接 → 签名 → 安装运行；设备运行由 main 执行。
- 八组回环流程逐组保存原始 audit，六个 Text 全部匹配后才进入下一组。
