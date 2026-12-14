#!/bin/sh
# Runs on a connected Android 29+ device or emulator using an isolated test package.
set -eu
cd "$(dirname "$0")/../.."
SDK=${ANDROID_HOME:-${ANDROID_SDK_ROOT:-/opt/homebrew/share/android-commandlinetools}}
TOOLS="$SDK/build-tools/${ANDROID_BUILD_TOOLS:-35.0.0}"
ADB="$SDK/platform-tools/adb"
ANDROID_JAR=${ANDROID_JAR:-$SDK/platforms/android-35/android.jar}
AAR=${NSH_DIST:?Set NSH_DIST to the NSH distribution root}/embed/android/nsh.aar
SERIAL=${1:?Pass an Android device serial}
OUT=$(mktemp -d)
PACKAGE=com.jimuqu.gcode.nsh.bitmaptest.p$$
trap 'rm -rf "$OUT"' EXIT

unzip -p "$AAR" classes.jar > "$OUT/nsh.jar"
ZXING=libs/zxing-core-3.5.3.jar
WEBKIT=libs/androidx-webkit-1.12.1-classes.jar
mkdir "$OUT/generated"
"$TOOLS/aapt2" compile --dir res -o "$OUT/res.zip"
"$TOOLS/aapt2" link -I "$ANDROID_JAR" --manifest AndroidManifest.xml --java "$OUT/generated" \
  --min-sdk-version 29 --target-sdk-version 35 -o "$OUT/base.apk" "$OUT/res.zip"
javac --release 17 -encoding UTF-8 -d "$OUT/classes" -cp "$ANDROID_JAR:$OUT/nsh.jar:$ZXING:$WEBKIT" \
  src/com/jimuqu/gcode/nsh/*.java src/com/longbridge/nsh/*.java "$OUT/generated/com/jimuqu/gcode/nsh/R.java" \
  tests/resources-preview/BitmapOwnershipInstrumentation.java
jar --create --file "$OUT/host.jar" -C "$OUT/classes" .
mkdir "$OUT/dex"
"$TOOLS/d8" --min-api 29 --lib "$ANDROID_JAR" --output "$OUT/dex" "$OUT/host.jar" "$OUT/nsh.jar" "$ZXING" "$WEBKIT"
unzip -q "$AAR" 'jni/*/libnsh.so' -d "$OUT/dex"
mv "$OUT/dex/jni" "$OUT/dex/lib"

cat > "$OUT/AndroidManifest.xml" <<EOF
<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="$PACKAGE">
  <application android:debuggable="true" android:hardwareAccelerated="true" />
  <instrumentation android:name="com.jimuqu.gcode.nsh.BitmapOwnershipInstrumentation" android:targetPackage="$PACKAGE" />
</manifest>
EOF
"$TOOLS/aapt2" link -I "$ANDROID_JAR" --manifest "$OUT/AndroidManifest.xml" \
  --min-sdk-version 29 --target-sdk-version 35 -o "$OUT/unaligned.apk"
cd "$OUT/dex"
zip -q "$OUT/unaligned.apk" classes*.dex lib/*/libnsh.so
"$TOOLS/zipalign" -f 4 "$OUT/unaligned.apk" "$OUT/aligned.apk"
"$TOOLS/apksigner" sign --ks "$HOME/.android/debug.keystore" --ks-pass pass:android \
  --ks-key-alias androiddebugkey --out "$OUT/bitmap-test.apk" "$OUT/aligned.apk"

"$ADB" -s "$SERIAL" install "$OUT/bitmap-test.apk"
trap 'cd /; "$ADB" -s "$SERIAL" uninstall "$PACKAGE" >/dev/null || true; rm -rf "$OUT"' EXIT
"$ADB" -s "$SERIAL" shell am instrument -w "$PACKAGE/com.jimuqu.gcode.nsh.BitmapOwnershipInstrumentation" > "$OUT/result"
cat "$OUT/result"
grep -q '^BitmapOwnershipInstrumentation: 5 passed' "$OUT/result"
