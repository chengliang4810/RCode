#!/bin/sh
# resources-preview JVM contract test; see README.md.
set -eu
cd "$(dirname "$0")/../.."
ANDROID_JAR=${ANDROID_JAR:-/opt/homebrew/share/android-commandlinetools/platforms/android-35/android.jar}
WEBKIT_JAR=libs/androidx-webkit-1.12.1-classes.jar
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT

javac --release 17 -d "$OUT/classes" -cp "$ANDROID_JAR:$WEBKIT_JAR" \
  tests/resources-preview/stubs/com/longbridge/nsh/*.java \
  src/com/longbridge/nsh/GCodeSvg.java \
  src/com/jimuqu/gcode/nsh/HostLease.java src/com/jimuqu/gcode/nsh/HostLeaseProvider.java \
  src/com/jimuqu/gcode/nsh/RuntimeHostScope.java src/com/jimuqu/gcode/nsh/RuntimeHostScopeFailure.java \
  src/com/jimuqu/gcode/nsh/RuntimeHostText.java src/com/jimuqu/gcode/nsh/RuntimeHostUri.java \
  src/com/jimuqu/gcode/nsh/NativeHandlersJson.java src/com/jimuqu/gcode/nsh/NotificationHostScope.java \
  src/com/jimuqu/gcode/nsh/NotificationPolicy.java src/com/jimuqu/gcode/nsh/NotificationFailure.java \
  src/com/jimuqu/gcode/nsh/NotificationJson.java \
  src/com/jimuqu/gcode/nsh/ForegroundHold.java \
  src/com/jimuqu/gcode/nsh/GuiNetwork*.java \
  src/com/jimuqu/gcode/nsh/Resource*.java \
  src/com/jimuqu/gcode/nsh/SheetWebView.java

javac --release 17 -d "$OUT/test" -cp "$OUT/classes:$ANDROID_JAR:$WEBKIT_JAR" \
  tests/resources-preview/ResourcesPreviewTest.java \
  tests/resources-preview/GuiNetworkGatewayTest.java

java -cp "$OUT/test:$OUT/classes:$ANDROID_JAR:$WEBKIT_JAR" com.jimuqu.gcode.nsh.ResourcesPreviewTest
java -cp "$OUT/test:$OUT/classes:$ANDROID_JAR:$WEBKIT_JAR" com.jimuqu.gcode.nsh.GuiNetworkGatewayTest
