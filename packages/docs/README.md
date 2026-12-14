# GCode 使用手册

本包拥有面向用户的文档内容。根目录 `docs/` 下的工程文档与各模块 `DOCUMENTATION.md` 由各自所有者维护。

## 内容与路由

- `content/docs/*.mdx` 与 `content/docs/troubleshooting/`：简体中文内容（默认版本）。
- `sidebar.config.json`：共享的按任务组织的导航，高级参考默认折叠。
- 手册发布在 `/docs/`。
- 六个合并主题保留 frontmatter 重定向。

手册每个语言版本有 37 篇文章：29 个主导航主题与 8 个高级参考。安装、连接、助理、移动端使用、语音与更新是主要路径。下载入口属于网站共享的下载选择器，文章中不复制发布专用的安装包 URL。

## 验证

需要 Node.js 24 与 Bun 1.3.14 或更新版本。在仓库根目录运行：

```sh
bun run docs:validate
```

该命令检查 frontmatter 与侧边栏导航在现有内容中的存在性。本仓库不包含静态站点渲染器。

`docs:validate` 检查源元数据与导航存在性。这些检查不验证外部服务，也不能证明某条产品说明在真实设备上可用。

写作规范见 [CONTRIBUTING.md](CONTRIBUTING.md)。

Magpie 后续指南覆盖网关支持的模型/插件、主机作用域的用量发现，以及显式选择的桌面配置传输。它区分 Magpie 插件与 GCode 插件设置管理的 OpenCode 扩展。
