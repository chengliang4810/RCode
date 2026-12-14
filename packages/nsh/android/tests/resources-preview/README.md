# resources-preview：JVM 契约测试（Agent 3）

针对 `Resource*` 的纯逻辑测试。无需设备、模拟器、网络或 `nsh.aar`：运行时类型由 `stubs/` 中的仅编译 stub 编译而来（镜像自 `~/Code/github/nsh/crates/nsh-platform-android/java/com/longbridge/nsh`），`android.jar` 仅位于运行时 classpath 上以便桥接类通过校验。不会调用任何 Android 方法。

```sh
cd packages/nsh/android
ANDROID_JAR=/opt/homebrew/share/android-commandlinetools/platforms/android-35/android.jar
OUT=$(mktemp -d)

javac --release 17 -d "$OUT/classes" -cp "$ANDROID_JAR" \
  tests/resources-preview/stubs/com/longbridge/nsh/*.java \
  src/com/jimuqu/gcode/nsh/HostLease.java src/com/jimuqu/gcode/nsh/HostLeaseProvider.java \
  src/com/jimuqu/gcode/nsh/RuntimeHostScope.java src/com/jimuqu/gcode/nsh/RuntimeHostScopeFailure.java \
  src/com/jimuqu/gcode/nsh/RuntimeHostText.java \
  src/com/jimuqu/gcode/nsh/ForegroundHold.java \
  src/com/jimuqu/gcode/nsh/Resource*.java \
  src/com/jimuqu/gcode/nsh/SheetWebView.java

javac --release 17 -d "$OUT/test" -cp "$OUT/classes:$ANDROID_JAR" \
  tests/resources-preview/ResourcesPreviewTest.java

java -cp "$OUT/test:$OUT/classes:$ANDROID_JAR" com.jimuqu.gcode.nsh.ResourcesPreviewTest
```

当前结果：**204 个 JVM 断言通过**。

覆盖范围：media-kind 策略、规范化路径/scope 路由（`gcode-resource://`）、loopback 与 preview-proxy 准入、响应/MIME/大小校验、JSON 读写器、联系人附件描述符解析 + generation/digest 校验、资源 Web 预览与 SVG 请求解析。

此处未覆盖（需要设备、Host 或 `nsh.aar`）：WebView 拦截、`PdfRenderer` 预览、`MediaExtractor` 探测、缩略图、toast 渲染、JavaScript 消息通道 shim、SAF 保存/分享，以及任何真实 Host 请求。

## Android 上的 Bitmap 所有权

在仓库根目录下，使用已连接的 Android 29+ 设备或模拟器以及标准 Android debug keystore：

```sh
NSH_DIST=/path/to/nsh sh packages/nsh/android/tests/resources-preview/run-bitmap-ownership.sh <adb-serial>
```

隔离的测试 APK 会调用真实的 Android `Bitmap` 与 `ImageView` 方法，并将快照记录到硬件 `RenderNode` 显示列表中。它检查未发布结果的显式回收，以及发布后引用的安全释放。runner 会在运行结束后从设备移除测试 APK。

## 不属于本 agent 的 MainActivity 接线

```java
// Files / resources
ResourceBridge resources = new ResourceBridge(activity, runtime, view);
resources.install();
ResourceWebPreviewBridge web = new ResourceWebPreviewBridge(activity, runtime, view);
web.setInitialFile(resources::htmlInitial);   // bounded original read for the inline HTML mount
web.install();
ResourceHTMLComponents.installView(view, web);              // gcode.resource.html
ResourceHTMLComponents.installPresentationAnchor(view, resources); // gcode.resource.presentation
ResourceSVGImageComponent.install(view, resources.svgResolver());  // gcode.resource.svgImage

```

- 暂停时使用 `web.setForeground(false)`。scope 变化时，在主线程上 invalidate 资源所有者。在 Activity 销毁期间，invalidate 之后调用它们的 `shutdown()` 方法。
- 转发 activity result：`ResourceBridge.SaveRequest.deliver(requestCode, uri)`。
- `resources.present` 的 `share` action 需要 manifest provider（不使用 AndroidX）：`com.jimuqu.gcode.nsh.ResourceShareProvider`，authority 为 `com.jimuqu.gcode.nsh.files`，`exported="false"`，`grantUriPermissions="true"`。

## 远程 localhost 回环

`run.sh` 运行 `ResourcesPreviewTest` 和 `GuiNetworkGatewayTest`。直连和 E2EE Relay 的 Android WebView 页面需在设备上验证。
