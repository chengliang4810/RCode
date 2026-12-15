package com.jimuqu.gcode.nsh;

import java.net.URI;
import java.nio.charset.StandardCharsets;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicReference;

/** Uses the existing loopback JS Host fixture and production Android mux. */
public final class RelayStreamCancellationTest {
    private static final Map<String, String> HEADERS = Map.of("Authorization", "Bearer native-relay-test-only");

    public static void main(String[] args) throws Exception {
        previewInbox();
        remoteDesktopInbox();
        Map<String, Object> config;
        try (var input = URI.create(args[0]).toURL().openStream()) {
            config = json(input.readAllBytes());
        }
        Map<String, String> key = new LinkedHashMap<>();
        RuntimeBridgeJson.object(config.get("hostEncPubJwk")).forEach((name, value) -> key.put(name, (String) value));
        RelayTunnel tunnel = new RelayTunnel((String) config.get("relayUrl"), (String) config.get("serverId"), key);
        try {
            var before = stats(tunnel);
            CountDownLatch chunkReceived = new CountDownLatch(1);
            AtomicReference<Runnable> cancel = new AtomicReference<>();
            AtomicReference<Throwable> result = new AtomicReference<>();
            Thread waiter = new Thread(() -> {
                try {
                    tunnel.stream("/api/live", "GET", HEADERS, null, 3600,
                        (status, headers) -> check(status == 200, "wrong SSE response status"),
                        data -> chunkReceived.countDown(), cancel::set);
                    result.set(new AssertionError("live SSE returned a successful EOF"));
                } catch (Exception error) {
                    result.set(error);
                }
            });
            waiter.setDaemon(true);
            waiter.start();
            check(chunkReceived.await(4, TimeUnit.SECONDS), "SSE did not receive data");
            cancel.get().run();
            waiter.join(2000);
            check(!waiter.isAlive(), "cancelled Relay response is still waiting");
            check(result.get() instanceof RelayTunnelFailure failure && failure.kind == RelayTunnelFailure.Kind.CLOSED,
                "Relay waiter did not report cancellation");
            var after = stats(tunnel);
            check(after.get("connectionID").equals(before.get("connectionID")), "cancel reset the shared carrier");
            check(((Number) after.get("aborts")).intValue() == ((Number) before.get("aborts")).intValue() + 1,
                "Host did not receive exactly one StreamAbort");
            check(((Number) after.get("liveStreams")).intValue() == 0, "retired SSE substream leaked on Host");
            projectUpload(tunnel, after);
        } finally {
            tunnel.close();
        }
        System.out.println("RelayStreamCancellationTest: SSE and project PUT cancellation passed");
    }

    private static void projectUpload(RelayTunnel tunnel, Map<String, Object> before) throws Exception {
        ProjectUpload stopped = new ProjectUpload();
        stopped.cancel();
        byte[] content = new byte[192 * 1024];
        try {
            tunnel.request("/api/live", "PUT", HEADERS, content, 4, stopped::register, stopped::begin);
            throw new AssertionError("cancelled upload started");
        } catch (RelayTunnelFailure failure) {
            check(failure.kind == RelayTunnelFailure.Kind.CLOSED && !stopped.dispatched(), "early cancellation");
        }
        check(stats(tunnel).get("bodyFrames").equals(before.get("bodyFrames")), "early cancellation sent body");
        ProjectUpload upload = new ProjectUpload();
        AtomicReference<Throwable> outcome = new AtomicReference<>();
        Thread sender = new Thread(() -> {
            try {
                tunnel.request("/api/live", "PUT", HEADERS, content, 10, upload::register, upload::begin);
                outcome.set(new AssertionError("missing upload receipt"));
            } catch (Exception failure) {
                outcome.set(failure);
            } finally {
                upload.release();
            }
        });
        sender.setDaemon(true);
        sender.start();
        long until = System.nanoTime() + TimeUnit.SECONDS.toNanos(4);
        while (stats(tunnel).get("bodyFrames").equals(before.get("bodyFrames"))) {
            check(System.nanoTime() < until, "no file data on host");
            Thread.sleep(10);
        }
        upload.cancel();
        upload.cancel();
        sender.join(2000);
        check(!sender.isAlive() && upload.dispatched() && !upload.begin(), "request did not stop or could replay");
        check(outcome.get() instanceof RelayTunnelFailure failure && failure.kind == RelayTunnelFailure.Kind.CLOSED,
            "wrong PUT outcome");
        var after = stats(tunnel);
        check(after.get("connectionID").equals(before.get("connectionID")), "upload reset carrier");
        check(((Number) after.get("aborts")).intValue() == ((Number) before.get("aborts")).intValue() + 1,
            "expected one upload abort");
        check(((Number) after.get("liveStreams")).intValue() == 0, "upload stream leaked");
    }

    private static void previewInbox() throws Exception {
        RelayTunnel.Inbox inbox = RelayTunnel.Inbox.remotePreview();
        inbox.didOpen();
        int frames = 6 * 8;
        for (int index = 0; index < frames; index++) {
            byte[] data = new byte[16 * 1024 + 4];
            data[0] = (byte) index;
            inbox.consume(9, data, false);
        }
        for (int index = 0; index < frames; index++) {
            check(inbox.receive(100).binary[0] == index, "preview burst data must stay ordered");
        }
        try {
            inbox.consume(9, new byte[16 * 1024 + 5], false);
            throw new AssertionError("oversized preview frame was admitted");
        } catch (RelayTunnelFailure failure) {
            check(failure.kind == RelayTunnelFailure.Kind.LIMIT, "oversized frame must hit limit");
        }
    }

    private static void remoteDesktopInbox() throws Exception {
        RelayTunnel.Inbox inbox = RelayTunnel.Inbox.remoteDesktop();
        inbox.didOpen();
        // Real Electron capture emits ready + offer + several ICE candidates before fallback arrives.
        inbox.consume(8, "{\"type\":\"ready\",\"zoomQuality\":true}".getBytes(StandardCharsets.UTF_8), false);
        inbox.consume(8, "{\"type\":\"offer\",\"sdp\":\"v=0\"}".getBytes(StandardCharsets.UTF_8), false);
        for (int index = 0; index < 10; index++) {
            inbox.consume(8, ("{\"type\":\"ice\",\"candidate\":{\"candidate\":\"c" + index + "\"}}").getBytes(StandardCharsets.UTF_8), false);
        }
        check(inbox.receive(100).text.contains("\"ready\""), "desktop burst ready order");
        check(inbox.receive(100).text.contains("\"offer\""), "desktop burst offer order");
        for (int index = 0; index < 10; index++) {
            check(inbox.receive(100).text.contains("c" + index), "desktop burst ice order");
        }
        // Still bounded at 32 messages.
        for (int index = 0; index < 32; index++) {
            inbox.consume(8, "{\"type\":\"pong\"}".getBytes(StandardCharsets.UTF_8), false);
        }
        try {
            inbox.consume(8, "{\"type\":\"pong\"}".getBytes(StandardCharsets.UTF_8), false);
            throw new AssertionError("remote desktop inbox exceeded 32 messages");
        } catch (RelayTunnelFailure failure) {
            check(failure.kind == RelayTunnelFailure.Kind.LIMIT, "desktop flood must hit limit");
        }
    }

    private static Map<String, Object> stats(RelayTunnel tunnel) throws Exception {
        return json(tunnel.request("/api/stats", "GET", HEADERS, null, 5).body);
    }

    private static Map<String, Object> json(byte[] bytes) throws Exception {
        return RuntimeBridgeJson.object(RuntimeBridgeJson.parse(new String(bytes, StandardCharsets.UTF_8)));
    }

    private static void check(boolean condition, String message) {
        if (!condition) throw new AssertionError(message);
    }
}
