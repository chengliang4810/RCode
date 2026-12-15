package com.jimuqu.gcode.nsh;

import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.Socket;
import java.net.SocketTimeoutException;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.Locale;
import java.util.Map;

final class PairedHostProbe {
    private static final int LIMIT = 8192;

    private PairedHostProbe() {}

    static void verify(Socket socket, InputStream input, String host, int port,
                       String expectedHostId, int timeoutMs) throws IOException {
        if (expectedHostId == null) return;
        if (!expectedHostId.matches("[!-~]+")) throw mismatch();
        int previous = socket.getSoTimeout();
        int budget = Math.min(3000, Math.max(1, timeoutMs));
        if (previous > 0) budget = Math.min(previous, budget);
        long deadline = System.nanoTime() + budget * 1_000_000L;
        String authority = (host.contains(":") ? "[" + host + "]" : host) + ":" + port;
        OutputStream output = socket.getOutputStream();
        output.write(("GET /health HTTP/1.1\r\nHost: " + authority
            + "\r\nAccept: application/json\r\nConnection: keep-alive\r\n\r\n").getBytes(StandardCharsets.US_ASCII));
        output.flush();
        int length = responseLength(socket, input, deadline);
        byte[] bytes = new byte[length];
        int offset = 0;
        while (offset < length) {
            remaining(socket, deadline);
            int count = input.read(bytes, offset, length - offset);
            if (count <= 0) throw mismatch();
            offset += count;
        }
        if (input.available() != 0) throw mismatch();
        try {
            String text = StandardCharsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(bytes)).toString();
            Map<String, Object> body = RuntimeBridgeJson.object(RuntimeBridgeJson.parse(text, 8, true));
            if (body == null || !"ok".equals(body.get("status")) || !expectedHostId.equals(body.get("hostId"))) {
                throw mismatch();
            }
        } catch (RuntimeBridgeFailure | java.nio.charset.CharacterCodingException invalid) {
            throw mismatch();
        }
        remaining(socket, deadline);
        socket.setSoTimeout(previous);
    }

    // The embedded Host returns a fixed-size JSON response. Never guess where the next response starts.
    private static int responseLength(Socket socket, InputStream input, long deadline) throws IOException {
        StringBuilder line = new StringBuilder();
        boolean status = true;
        int length = -1;
        int lines = 0;
        for (int i = 0; i < LIMIT; i++) {
            if (i == 0 || input.available() == 0) remaining(socket, deadline);
            int ch = input.read();
            if (ch == '\r') {
                remaining(socket, deadline);
                if (++i >= LIMIT || input.read() != '\n' || ++lines > 64) throw mismatch();
            } else {
                if (ch < 32 || ch > 126) throw mismatch();
                line.append((char) ch);
                continue;
            }
            String raw = line.toString();
            line.setLength(0);
            if (status) {
                if (!raw.startsWith("HTTP/1.1 200 ")) throw mismatch();
                status = false;
                continue;
            }
            if (raw.isEmpty()) {
                if (length < 1 || length > LIMIT) throw mismatch();
                return length;
            }
            int colon = raw.indexOf(':');
            if (colon < 1 || !raw.substring(0, colon).matches("[A-Za-z0-9-]+")) throw mismatch();
            String name = raw.substring(0, colon).toLowerCase(Locale.ROOT);
            String value = raw.substring(colon + 1).trim();
            if ("content-length".equals(name)) {
                if (length != -1 || !value.matches("[0-9]{1,4}")) throw mismatch();
                length = Integer.parseInt(value);
            } else if ("transfer-encoding".equals(name) || "content-encoding".equals(name)
                    || "upgrade".equals(name) || ("connection".equals(name) && !"keep-alive".equalsIgnoreCase(value))) {
                throw mismatch();
            }
        }
        throw mismatch();
    }

    private static void remaining(Socket socket, long deadline) throws IOException {
        long left = deadline - System.nanoTime();
        if (left <= 0) throw new SocketTimeoutException("host_probe_timeout");
        socket.setSoTimeout((int) ((left + 999_999) / 1_000_000));
    }

    private static IOException mismatch() { return new IOException("host_mismatch"); }
}
