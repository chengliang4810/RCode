# GCode 使用手册

本包拥有面向用户的文档内容。根目录 `docs/` 下的工程文档与各模块 `DOCUMENTATION.md` 由各自所有者维护。

## 内容与路由

- `content/docs/*.mdx` 与 `content/docs/troubleshooting/`：简体中文内容（默认版本）。
- `sidebar.config.json`：按任务组织的导航，自动化与工具默认折叠。
- 手册发布在 `/docs/`。
- 侧边栏逐一列出当前主题。删除主题时同步移除失效链接。

手册涵盖桌面端编码、手机配对和文件传输、助理、计划任务及故障排查。下载入口属于网站共享的下载选择器，文章中不复制发布专用的安装包 URL。

## 验证

需要 Node.js 24 与 Bun 1.3.14 或更新版本。在仓库根目录运行：

```sh
bun run docs:validate
```

该命令检查 frontmatter 与侧边栏导航在现有内容中的存在性。静态站点渲染和设备操作需另行验证。

写作规范见 [CONTRIBUTING.md](CONTRIBUTING.md)。
