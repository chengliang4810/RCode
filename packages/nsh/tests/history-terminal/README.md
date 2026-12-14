# 独立 UIKit 终页诊断载体

本目录是 History footer 的独立诊断载体：用可控变量复现 footer 面积变化、同步释放与 adoption 身份，验证 `footer-*.test.ts` 与 `sync-verdict.ts` 的判定逻辑。

- 载体只用于诊断，不修改生产实现，也不代表真实 Host 验收。
- `MEASUREMENT-LIFECYCLE.md` 描述测量生命周期合同。
- 生产接线见 `../../HISTORY-FOOTER.md`。
- 运行：`bunx vitest run --config vitest.config.ts`。
