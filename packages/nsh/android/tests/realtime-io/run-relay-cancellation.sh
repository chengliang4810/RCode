#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/../../../../.."
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT

javac --release 17 -sourcepath packages/nsh/android/src -d "$OUT" \
  packages/nsh/android/tests/realtime-io/RelayTlsTest.java \
  packages/nsh/android/tests/realtime-io/RelayStreamCancellationTest.java \
  packages/nsh/android/tests/realtime-io/RelayTunnelResumeTest.java

printf '127.0.0.1 relay.test wrong.test\n' > "$OUT/hosts"
export RELAY_TLS_TEST_PASS=$(node -e 'process.stdout.write(require("node:crypto").randomBytes(24).toString("hex"))')
keytool -genkeypair -alias relay -keyalg EC -groupname secp256r1 -dname CN=relay.test \
  -ext SAN=dns:relay.test -validity 1 -storetype PKCS12 -keystore "$OUT/relay.p12" -storepass:env RELAY_TLS_TEST_PASS
java -Djdk.net.hosts.file="$OUT/hosts" -cp "$OUT" com.jimuqu.gcode.nsh.RelayTlsTest "$OUT/relay.p12"
unset RELAY_TLS_TEST_PASS

mkfifo "$OUT/relay-output"
bun packages/nsh/tests/relay/fixture.mjs > "$OUT/relay-output" &
fixture_pid=$!
trap 'kill "$fixture_pid" 2>/dev/null || true; wait "$fixture_pid" 2>/dev/null || true; rm -rf "$OUT"' EXIT
read -r -t 5 startup < "$OUT/relay-output"
config_url=$(node -e 'process.stdout.write(JSON.parse(process.argv[1]).configURL)' "$startup")
java -cp "$OUT" com.jimuqu.gcode.nsh.RelayStreamCancellationTest "$config_url"
java -cp "$OUT" com.jimuqu.gcode.nsh.RelayTunnelResumeTest "$config_url"
