# History production UIKit fixtures

本目录是 History 生产链路的独立 UIKit 诊断载体集合：用真实 SDK 与合成 Host 复现生产读窗、身份、滚动与导出行为，验证对应 `*.test.ts` 的判定逻辑。

- 各 `*-CONTRACT.md` / `*-FREEZE.md` 描述当前测量与导出合同；`v4/` 为分段导出管线。
- 载体只用于诊断，不修改生产实现，也不代表真实 Host 验收。
- 运行：`bunx vitest run --config vitest.config.ts`。
