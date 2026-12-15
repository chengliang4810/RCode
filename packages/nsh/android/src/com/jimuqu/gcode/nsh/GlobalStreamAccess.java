package com.jimuqu.gcode.nsh;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.Map;

final class GlobalStreamAccess {
    private static final int LIMIT = 512;
    private ByteArrayOutputStream error;

    boolean begin(int status, String mime) {
        if (status != 401 || mime == null || !"application/json".equalsIgnoreCase(mime.split(";", 2)[0].trim())) return false;
        error = new ByteArrayOutputStream();
        return true;
    }

    boolean consume(byte[] chunk, int count) throws IOException {
        if (error == null) return false;
        if (count > LIMIT - error.size()) throw new IOException("Invalid stream response");
        error.write(chunk, 0, count);
        return true;
    }

    void read(RuntimeBridgeHttp.Stream stream) throws IOException {
        stream.readTimeout(2000);
        byte[] buffer = new byte[LIMIT + 1];
        int count;
        while ((count = stream.body.read(buffer)) != -1) consume(buffer, count);
    }

    String reason(Throwable failure) {
        if (failure instanceof RelayTunnelFailure && ((RelayTunnelFailure) failure).isAuthentication()) return "relay_auth";
        if (failure != null || error == null) return null;
        try {
            Map<String, Object> body = RuntimeBridgeJson.object(RuntimeBridgeJson.parse(
                new String(error.toByteArray(), StandardCharsets.UTF_8), 4));
            return body != null && "unauthorized".equals(body.get("code")) ? "unauthorized" : null;
        } catch (RuntimeBridgeFailure invalid) {
            return null;
        }
    }
}
