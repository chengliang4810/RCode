package com.jimuqu.gcode.nsh;

import java.io.ByteArrayOutputStream;
import java.nio.charset.StandardCharsets;
import java.security.SecureRandom;
import java.util.Arrays;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

public final class MobileRelay {
    public static void main(String[] args) throws Exception {
        RelayTunnel relay = new RelayTunnel(args[0], args[1], Map.of(
            "kty", "EC", "crv", "P-256", "x", args[2], "y", args[3]));
        try {
            run(relay);
        } finally {
            relay.close();
        }
    }

    private static void preview(RelayTunnel relay) throws Exception {
        String target = "http://127.0.0.1:5173/app/index.html?q=1";
        byte[] body = ResourceJson.stringify(Map.of("url", target, "ttlMs", 300000, "allowExternal", false),
            false).getBytes(StandardCharsets.UTF_8);
        RelayTunnel.Response admitted = relay.request("/api/preview/targets", "POST",
            Map.of("Content-Type", "application/json", "X-GCode-Native-Preview", "1"), body, 8);
        if (admitted.status != 200) throw new AssertionError("preview admission");
        Map<String, Object> data = ResourceJson.object(ResourceJson.parse(
            new String(admitted.body, StandardCharsets.UTF_8)));
        String base = ResourceJson.text(data.get("proxyBasePath"));
        String token = ResourceJson.text(data.get("previewToken"));
        RelayTunnel.Response page = relay.request(base + "/app/index.html?q=1", "GET",
            Map.of("X-GCode-Preview-Token", token), null, 8);
        if (page.status != 200 || !"<p>preview</p>".equals(new String(page.body, StandardCharsets.UTF_8))) {
            throw new AssertionError("preview HTML");
        }
        RelayTunnel.WebSocket gui = relay.openWebSocket("/api/gui-network/ws", UUID.randomUUID().toString(), 8);
        try {
            if (!"{\"type\":\"ready\",\"version\":1}".equals(gui.receive().text)) throw new AssertionError("preview ready");
            byte[] packet = {0, 0, 0, 1, 0, -1, 42};
            gui.sendBinary(packet);
            if (!Arrays.equals(packet, gui.receive().binary)) throw new AssertionError("preview binary");
        } finally {
            gui.close();
        }
    }

    private static void run(RelayTunnel relay) throws Exception {
        preview(relay);
        byte[] bytes = new byte[196_613];
        new SecureRandom().nextBytes(bytes);
        RelayTunnel.Response put = relay.request("/api/fs/upload?path=mobile.bin", "PUT",
            Map.of("X-GCode-Content-Length", Integer.toString(bytes.length),
                "Content-Type", "application/octet-stream"), bytes, 8);
        if (put.status != 201) throw new AssertionError("upload");
        RelayTunnel.Response metadata = relay.request("/api/fs/raw?path=mobile.bin", "HEAD",
            Map.of("Range", "bytes=65496-"), null, 8);
        if (metadata.status != 200 || !Integer.toString(bytes.length).equals(metadata.header("content-length"))
                || metadata.body.length != 0) throw new AssertionError("download metadata");
        RelayTunnel.Response raw = relay.request("/api/fs/raw?path=mobile.bin", "GET",
            Map.of("Range", "bytes=65496-196600"), null, 8);
        if (raw.status != 206 || !"bytes 65496-196600/196613".equals(raw.header("content-range"))
                || !Arrays.equals(raw.body, Arrays.copyOfRange(bytes, 65496, 196601))) {
            throw new AssertionError("binary range");
        }
        RelayTunnel.WebSocket terminal = relay.openWebSocket("/api/terminal/ws", UUID.randomUUID().toString(), 8);
        CountDownLatch ready = new CountDownLatch(1);
        CompletableFuture<String> events = CompletableFuture.supplyAsync(() -> {
            ByteArrayOutputStream body = new ByteArrayOutputStream();
            try {
                relay.stream("/api/global/event", "GET", Map.of("Accept", "text/event-stream"),
                    null, 8, (status, headers) -> {
                        if (status != 200) throw new AssertionError("event status");
                    }, data -> {
                        body.write(data);
                        ready.countDown();
                    });
                return body.toString(StandardCharsets.UTF_8);
            } catch (Exception e) {
                throw new IllegalStateException(e);
            }
        });
        if (!ready.await(5, TimeUnit.SECONDS)) throw new AssertionError("SSE buffered");
        terminal.sendBinary(bytes);
        if (!Arrays.equals(terminal.receive().binary, bytes)) throw new AssertionError("terminal binary");
        terminal.close();
        if (!events.get(5, TimeUnit.SECONDS).equals(": connected\n\ndata: 196613\n\n")) {
            throw new AssertionError("event ordering");
        }
    }
}
