package com.jimuqu.gcode.nsh;

import java.io.*;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.security.MessageDigest;
import java.util.*;
import java.util.concurrent.*;
import static java.nio.charset.StandardCharsets.US_ASCII;

public final class RemoteDesktopLifecycleTest {
    private static final class Endpoint implements RemoteDesktopTransport.RouteLease {
        final Scope scope;
        final String authority;
        volatile Endpoint next;
        volatile Runnable retired;
        volatile boolean active = true;

        Endpoint(ServerSocket listener, String generation) {
            authority = "127.0.0.1:" + listener.getLocalPort();
            scope = new Scope("desktop", generation);
        }

        public Scope scope() { return scope; }
        public boolean isCurrent() { return active; }
        public HostLease followVerifiedRelay() { return next; }
        public void onRetire(Runnable action) { retired = action; }
        public void release() {
            if (!active) return;
            active = false;
            if (retired != null) retired.run();
        }
        public CompletableFuture<RawResponse> read(String path, int limit) { throw new AssertionError(path); }
        public CompletableFuture<JsonResponse> json(String path, String method, Map<String, ?> body) {
            try (var stream = RuntimeBridgeHttp.open("http://" + authority + path, method, Map.of(), null, 2000, 2000)) {
                return CompletableFuture.completedFuture(new JsonResponse(stream.status,
                    RuntimeBridgeJson.parse(new String(stream.body.readAllBytes(), US_ASCII))));
            } catch (Exception error) { return CompletableFuture.failedFuture(error); }
        }
        public CompletableFuture<Socket> openWebSocket(String path, SocketListener listener) {
            try {
                var client = RuntimeBridgeWebSocket.connect("ws://" + authority + path, Map.of(), 2000, 4096,
                    new RuntimeBridgeWebSocket.Listener() {
                        public void onOpen() {}
                        public void onClosed(int code, String reason, Throwable failure) {
                            listener.onClosed(code == 4001 ? RemoteDesktopFailure.of("authentication_required") : failure);
                        }
                        public void onText(String value) { listener.onText(value); }
                        public void onBinary(byte[] value) { listener.onBinary(value); }
                    });
                return CompletableFuture.completedFuture(new Socket() {
                    public void close() { client.close(); }
                    public CompletableFuture<Void> sendBinary(byte[] value) { throw new AssertionError(); }
                    public CompletableFuture<Void> sendText(String value) {
                        try { client.sendText(value); return CompletableFuture.completedFuture(null); }
                        catch (Exception failure) { return CompletableFuture.failedFuture(failure); }
                    }
                });
            } catch (IOException failure) { return CompletableFuture.failedFuture(failure); }
        }
    }

    private static String headers(java.net.Socket peer, String path) throws Exception {
        peer.setSoTimeout(3000);
        var reader = new BufferedReader(new InputStreamReader(peer.getInputStream(), US_ASCII));
        Check.equal("GET " + path + " HTTP/1.1", reader.readLine(), "request");
        String line, key = "";
        while (!(line = reader.readLine()).isEmpty()) {
            if (line.startsWith("Sec-WebSocket-Key: ")) key = line.substring(19);
        }
        return key;
    }

    private static void capability(ServerSocket server, boolean enabled) throws Exception {
        try (var peer = server.accept()) {
            headers(peer, "/api/remote-desktop");
            String data = "{\"supported\":true,\"enabled\":" + enabled + "}";
            peer.getOutputStream().write(("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: "
                + data.length() + "\r\n\r\n" + data).getBytes(US_ASCII));
        }
    }

    private static void handshake(java.net.Socket peer) throws Exception {
        String key = headers(peer, "/api/remote-desktop/ws");
        String accept = Base64.getEncoder().encodeToString(MessageDigest.getInstance("SHA-1")
                .digest((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").getBytes(US_ASCII)));
        OutputStream out = peer.getOutputStream();
        out.write(("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
            + "Sec-WebSocket-Accept: " + accept + "\r\n\r\n").getBytes(US_ASCII));
        byte[] ready = "{\"type\":\"ready\"}".getBytes(US_ASCII);
        out.write(129);
        out.write(ready.length);
        out.write(ready);
        var in = new DataInputStream(peer.getInputStream());
        Check.equal(129, in.readUnsignedByte(), "fallback text");
        int length = in.readUnsignedByte() & 127;
        byte[] mask = in.readNBytes(4), message = in.readNBytes(length);
        for (int i = 0; i < length; i++) message[i] ^= mask[i % 4];
        Check.equal(Map.of("type", "fallback"), RuntimeBridgeJson.parse(new String(message, US_ASCII)), "fallback");
    }

    private static void lifecycle(boolean same) throws Exception {
        try (var server = new ServerSocket(0, 8, InetAddress.getByName("127.0.0.1"))) {
            server.setSoTimeout(3000);
            Endpoint direct = new Endpoint(server, "scope");
            Endpoint second = new Endpoint(server, same ? "scope" : "another");
            direct.next = second;
            var events = new LinkedBlockingQueue<Map<String, Object>>();
            var bridge = new RemoteDesktopBridge(null, expected -> direct, null, events::add);
            try {
                bridge.open(Map.of("owner", "desktop-1", "zoomed", false));
                capability(server, true);
                try (var peer = server.accept()) {
                    handshake(peer);
                    events.clear();
                    direct.release();
                    Check.equal("connecting", events.poll(2, TimeUnit.SECONDS).get("phase"), "clear before handoff");
                    int opcode = peer.getInputStream().read();
                    Check.isTrue(opcode < 0 || opcode == 136, "retired socket closed");
                }
                if (same) {
                    capability(server, false);
                    Check.equal("connecting", events.poll(2, TimeUnit.SECONDS).get("phase"), "new route connecting");
                }
                Check.equal(same ? "disabled" : "runtime_changed", events.poll(2, TimeUnit.SECONDS).get("code"), "terminal");
                bridge.detachSession("desktop-1").run();
                Check.isFalse(second.active, "release successor");
            } finally { bridge.shutdown(); }
        }
    }

    private static void closeAndRevoke() throws Exception {
        try (var server = new ServerSocket(0, 8, InetAddress.getByName("127.0.0.1"))) {
            server.setSoTimeout(3000);
            Endpoint first = new Endpoint(server, "first");
            Endpoint second = new Endpoint(server, "second");
            var leases = new ArrayDeque<>(List.of(first, second));
            var events = new LinkedBlockingQueue<Map<String, Object>>();
            var bridge = new RemoteDesktopBridge(null, expected -> leases.remove(), null, events::add);
            try {
                bridge.open(Map.of("owner", "desktop-1", "zoomed", false));
                try (var delayed = server.accept()) {
                    headers(delayed, "/api/remote-desktop");
                    Runnable release = bridge.detachSession("desktop-1");
                    events.clear();
                    bridge.open(Map.of("owner", "desktop-2", "zoomed", false));
                    release.run();
                    bridge.detachSession("desktop-1").run();
                    Check.isFalse(first.active, "previous lease released");
                    Check.isTrue(second.active, "new owner unaffected");
                }
                capability(server, true);
                try (var peer = server.accept()) {
                    handshake(peer);
                    events.clear();
                    peer.getOutputStream().write(new byte[]{(byte) 0x88, 2, 15, (byte) 161});
                    var closed = events.poll(2, TimeUnit.SECONDS);
                    Check.equal("desktop-2", closed.get("owner"), "revoked owner");
                    Check.equal("closed", closed.get("phase"), "clear revoked frame");
                    Check.equal("authentication_required", closed.get("code"), "revoked");
                    Check.nullValue(events.poll(1200, TimeUnit.MILLISECONDS), "no retry after revocation");
                }
            } finally { bridge.shutdown(); }
        }
    }

    private static void orderedInput() throws Exception {
        var queue = RemoteDesktopBridge.inputQueue();
        var latch = new CountDownLatch(1);
        var order = new ArrayList<Integer>();
        try {
            queue.execute(() -> {
                try { latch.await(); } catch (InterruptedException e) { Thread.currentThread().interrupt(); }
            });
            for (int n = 0; n < 31; n++) {
                int index = n;
                queue.execute(() -> order.add(index));
            }
            try { queue.execute(() -> order.add(99)); throw new AssertionError("queue capacity"); }
            catch (RejectedExecutionException full) { latch.countDown(); }
        } finally { latch.countDown(); queue.shutdown(); }
        Check.isTrue(queue.awaitTermination(3, TimeUnit.SECONDS), "input drained");
        Check.equal(31, order.size(), "bounded queue");
        for (int n = 0; n < 31; n++) Check.equal(n, order.get(n), "FIFO");
    }

    public static void main(String[] args) throws Exception {
        lifecycle(true);
        lifecycle(false);
        closeAndRevoke();
        orderedInput();
        System.out.println("RemoteDesktopLifecycleTest OK");
    }
}
