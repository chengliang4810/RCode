# Projects UIKit inset 诊断

这是一个合成的、只读的几何采集载体。它不修复 Projects 布局。此前的 `7561343c` 完整应用仍是一次失败的 UIKit 几何观察；无头 84/4 检查仅在其被测运行时内有效。

使用显式选择的已安装 `NSH_BIN` 构建：

```sh
node packages/nsh/tests/projects-insets-uikit/build.mjs
```

构建器会写入新的 `.nsh/projects-insets-uikit/<buildID>` 目录、唯一 bundle ID、manifest 和 app。它不安装、不启动、不更改 SDK，也不访问 Host/网络。小型原生载体的编译有其独立的 600000ms 限制；NSH 运行时限制保持默认值。失败时会保留其所在阶段。

主会话负责设备操作。以 `--insets-mode minimal`（默认）或 `--insets-mode production` 启动新 bundle。截图前，对照 manifest 检查可见的 `insets-build-identity` 标签。在布局稳定后以及每次旋转后按下原生 `insets-capture` 按钮。模式在进程启动时选定；不要把过期的前台 UI 当作新构建。Capture 会原子地写入 `Documents/projects-insets-report.json`，并保留最近 12 份快照。请从该确切 app 的数据容器中复制该文件。

三个同时呈现的最小 Scroll 使用相同的可用宽度：

1. Original：一个百分比/最大宽度节点，带水平 padding。
2. Split：百分比/最大宽度外壳加上拉伸后的带 padding 内容，对应当前未能通过 UIKit 校验的 ProjectsHome 变更。
3. Content padding：padding 属于 Scroll 的 contentStyle，带一个 stretch 子节点且无百分比宽度。这是诊断变体，不是生产修复。

在 402pt 下，三张卡片的 x 均应为 18、宽度均应为 366。第三个变体不对 452pt 的大屏上限建模；它只隔离 Scroll 的内容尺寸计算。

Production 模式会挂载真实的 ProjectsHome，并使用现有的仅内存 Projects 排序 Host。其冻结的 `projects.tsx` 副本会获得零尺寸的原生组件 anchor 以及转发的 ref/onLayout observer。仓库中的生产源码不会被修改。原始 scroll/content refs、content 布局回调、style、refresh 和 drag handler 均保留在冻结副本中。manifest 分别记录上游源码与插桩后源码的哈希。

报告字段：

- 身份：实际的 Bundle.main 标识符/build ID、PID、所选模式、UIApplication 活动状态与 UIWindowScene 激活状态。
- `core.events`：原始公开 NSH onLayout 载荷；`core.measurements`：原始公开 ViewRef.measure 结果，二者分别记录。
- `surface`、`controller`、`window`：公开的 frame、bounds、转换后的 window 与 surface 矩形、safeAreaInsets 与 layoutMargins。
- `hierarchy`：最多 512 个 UIView 对象，仅包含公开几何/标识符，并带稳定的按进程对象 token 与父级 token。不做类名匹配、反射、label、文本、正文或无障碍树遍历。
- Scroll 额外包含 contentSize、contentOffset、contentInset、adjustedContentInset 以及公开的 layout-guide frame。
- 每个精确的原生注册都会记录其到 NshAppView 的完整祖先链。显式原生组件桥接层会对其注册的 UIView 包一层；registration -> component host -> TSX owner 的关系通过实际的对象成员关系记录。结构所有者必须与原始 ref 和 onLayout 测量结果相互关联。若公开标识符 getter 返回 nil，不得用文本 AX 猜测替代。若祖先链或一致性校验失败，应将绑定报告为不确定，而不是接受一个猜测的 frame。

在无需模拟器的情况下分析复制出的报告：

```sh
node packages/nsh/tests/projects-insets-uikit/read-report.mjs /path/to/report.json expected.bundle.id
```

该脚本会检查 build/前台/capacity/errors，并把每个 anchor 的公开 UIKit 矩形与原始 NSH events/measurements 并排打印，同时输出 Scroll 与 surface 宽度。它不会把缺失或不匹配的 anchor 变成通过。请使用第一个出现差异的层级来区分 surface/root 宽度、Scroll 内容宽度，以及原生挂载与 NSH core 布局之间的差异。在检查实际 UIKit 报告之前，不接受任何生产根因或修复。

## 完整 Home/Nav/Tab 与规范 appearance

`8ce285d6` 载体的实际 UIKit 最小变体与合成的 production ProjectsHome 都具有 402pt 的根/Scroll，卡片为 x18/w366，原生/core frame 差异为零。这不能解释较旧完整应用中 header 控件的问题。目前没有证据表明存在通用的 NSH Scroll 百分比/padding 挂载缺陷。

`build-full.mjs` 通过现有 history 常规构建器冻结完整生产 App，保留实际的 Home/Nav/Tab、NativeAppearanceSync 以及 history 合成 Host。它只向冻结源码和原生副本添加诊断 observer。仓库中的应用/appearance 代码不被修改。完整原生 fixture 会被重新编译，包括其现有的字体/其他桥接层；不会复用旧的可执行文件。

使用与失败的全量运行相同的主会话启动配置：

- `HISTORY_SYNTHETIC_RUN_MODE=ui-parity`
- `HISTORY_SYNTHETIC_APPEARANCE=reference-105`
- `HISTORY_SYNTHETIC_DENSITY=100`

报告自动生成于 `Documents/full-projects-insets/report.json`。没有新增可见控件、几何写入、layoutIfNeeded 调用、appearance 变更、运行时预算变更或周期性轮询。原生 anchor 挂载/布局通知最多调度 24 次合并 capture；同步原生快照还会记录 `appearance.apply.before/after` 与 `theme.override.before/after`。独立的 core 响应拥有自己的原生时间戳以及同响应的原生快照，因此异步 core 响应不会被误标为同步的主题前 core 测量。

原始 Home 安全区、已连接容器、Projects Tab、ProjectsHome root、Scroll、宽度外壳、带 padding 内容、卡片和 toolbar 均保留其样式。转发的原始 Scroll/content refs 与原始 content 布局回调均被保留。所有暴露的几何信息都属于实际 UIView 实例或原始公开 NSH refs/布局事件，绝不是推断出的 AX 祖先。

冻结的 ProjectsHome 函数在被调用时会报告一个唯一的消费方标记。打包 JS 中标记/选择器的存在性与运行时原生回执必须同时匹配该 artifact 的预期标记。报告还包含实际的 bundle/build/PID/process nonce。这可区分冻结源码存在与实际的打包/导出函数被消费。manifest 记录编译器可执行文件 SHA、打包 JS SHA、字节码 SHA、上游/插桩源码哈希以及原生可执行文件 SHA。

```sh
node packages/nsh/tests/projects-insets-uikit/read-full-report.mjs /path/to/report.json expected.bundle.id
```

先检查同步原生 before/after 快照，再检查相关联的 core 响应快照，以找出最早出现不同宽度的祖先或 theme 操作。缺失/已退役 anchor 或源码标记不匹配均属不确定；不要从一次成功构建推断出生产修复。

## 已确认的完整应用入口接缝

实际的 `8d93dfb3` 报告确认了确切的源码消费方标记。其 Home 安全区、已连接容器和 Projects Tab 为 402pt，而 ProjectsHome 的 root 在实际 UIView 和原始 NSH onLayout/ref 测量中均为 362pt。该 root 的实际同级是一个位于 x362/w40 的空 UIView，归属被保留的 history-import task 条目的 `px-5 pb-2` 外壳。Appearance apply 与 theme override 的 before/after 宽度一致。这是父级布局契约问题，不是 UIScrollView 内容宽度或 UIKit 挂载偏移缺陷。

Projects Tab 的父级现在显式使用 `flex-col`，同时保留两个所有者，并把后台 task 条目放在 ProjectsHome 下方。没有为了隐藏其 footprint 而过滤掉任何 task。原始 ProjectsHomeSurface Fragment 与关闭状态的 Sheet 条件均保持不变。回归测试从 application.tsx 中抽取真实的 Home Tab JSX 与真实的 ProjectsHomeSurface 函数，然后在 NSH 中使用真实 ProjectsHome 运行它们。修复前它以 Scroll362 失败；在只改一个 class 之后，它以 Scroll402/card366 通过。测试覆盖空、可见和缺失的 history task 条目结构。下一个完整插桩 UIKit artifact 必须独立确认 root402/card366；此前失败的 artifact/报告保持不变。
