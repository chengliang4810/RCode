# Question card UIKit 检查

该 fixture 会在一个小的 UIKit host 中挂载生产环境的 `QuestionCard`，并注册与应用相同的原生玻璃控件。它会截图并检查分段步骤、胶囊触摸目标、next/submit 状态、提交进度，以及自定义答案输入框只在对应卡片内展开。

在已启动的 iOS 26 模拟器上运行：

```sh
NSH_DIST=/path/to/nsh/ios-distribution \
NSH_QUESTION_DEVICE=<simulator-udid> \
node packages/nsh/tests/question-card-uikit/run.mjs
```

设置 `NSH_QUESTION_SCHEME=dark` 可捕获深色外观。截图与控制项审计会写入 `packages/nsh/.nsh/question-card-uikit/` 下。该 fixture 使用普通选项完成提交流程；内联自定义答案输入框可供目视审查，但该载体不会自动化在其中键入。
