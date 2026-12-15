package com.jimuqu.gcode.nsh;

import java.io.*;
import java.net.*;
import java.util.Map;
import java.util.concurrent.FutureTask;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicReference;

import static java.nio.charset.StandardCharsets.US_ASCII;

public final class PairedHostProbeTest {
    private static final String OK = "{\"status\":\"ok\",\"hostId\":\"host-a\",\"serverId\":\"other\"}";
    private static final String PREFIX = "HTTP/1.1 200 OK\r\n";
    private static final Map<String, String> HEADERS = Map.of("Authorization", "Bearer synthetic");
    private enum Mode { HTTP, WS, STREAM }
    private enum Outcome { ACCEPT, SKIP, REJECT, CANCEL, TIMEOUT }

    public static void main(String[] args) throws Exception {
        for (Mode mode : Mode.values()) {
            exchange(mode, Outcome.ACCEPT, response(OK));
            exchange(mode, Outcome.SKIP, null);
            exchange(mode, Outcome.REJECT, response("{\"status\":\"ok\",\"hostId\":\"other\",\"serverId\":\"host-a\"}"));
            exchange(mode, Outcome.CANCEL, null);
            exchange(mode, Outcome.TIMEOUT, null);
        }
        for (String malformed : new String[] {
            response(OK.replace("ok", "error")),
            response(OK.replace("\"hostId\"", "\"hostId\":\"other\",\"hostId\"")),
            response(OK).replace("200 OK", "302 Found"),
            PREFIX + "Content-Length: 8193\r\n\r\n",
            PREFIX + "X-Test: " + "a".repeat(8192) + "\r\n\r\n",
            PREFIX + "\r\n" + OK,
            PREFIX + "Content-Length: 1\r\n" + response(OK).substring(PREFIX.length()),
            PREFIX + "Transfer-Encoding: chunked\r\n" + response(OK).substring(PREFIX.length()),
            PREFIX + "Connection: close\r\n" + response(OK).substring(PREFIX.length())
        }) exchange(Mode.HTTP, Outcome.REJECT, malformed);
    }

    private static String response(String body) {
        return PREFIX + "Content-Length: " + body.length() + "\r\n\r\n" + body;
    }

    private static void exchange(Mode mode, Outcome outcome, String reply) throws Exception {
        AtomicBoolean began = new AtomicBoolean();
        AtomicReference<Socket> channel = new AtomicReference<>();
        boolean allowed = outcome == Outcome.ACCEPT || outcome == Outcome.SKIP;
        try (ServerSocket server = new ServerSocket(0, 1, InetAddress.getByName("127.0.0.1"))) {
            server.setSoTimeout(3000);
            String host = "127.0.0.1:" + server.getLocalPort();
            String expected = outcome == Outcome.SKIP ? null : "host-a";
            int timeout = outcome == Outcome.TIMEOUT ? 250 : 2000;
            FutureTask<Void> request = new FutureTask<>(() -> {
                try {
                    if (mode == Mode.WS) {
                        RuntimeBridgeWebSocket.connect("ws://" + host + "/session", HEADERS, timeout, 4096,
                            null, channel::set, expected);
                        throw new AssertionError();
                    } else if (mode == Mode.STREAM) {
                        try (var stream = RuntimeBridgeHttp.open("http://" + host + "/session", "GET", HEADERS,
                                null, timeout, 0, channel::set, expected)) {
                            require(allowed && stream.status == 200);
                        }
                    } else {
                        var result = RuntimeBridgeHttp.read("http://" + host + "/session", "PUT", HEADERS,
                            new byte[] {42}, 64, timeout, timeout, channel::set, () -> began.compareAndSet(false, true), expected);
                        require(allowed && result.status == 200);
                    }
                } catch (RuntimeBridgeWebSocket.HandshakeException error) {
                    require(allowed && error.status == 403);
                } catch (SocketTimeoutException error) {
                    require(outcome == Outcome.TIMEOUT);
                } catch (IOException error) {
                    require(outcome == Outcome.CANCEL || (outcome == Outcome.REJECT && "host_mismatch".equals(error.getMessage())));
                }
                return null;
            });
            new Thread(request).start();
            try (Socket peer = server.accept()) {
                peer.setSoTimeout(3000);
                InputStream input = peer.getInputStream();
                if (expected != null) {
                    require(head(input).equals("GET /health HTTP/1.1\r\nHost: " + host
                        + "\r\nAccept: application/json\r\nConnection: keep-alive\r\n\r\n"));
                    require(!began.get());
                    if (outcome == Outcome.CANCEL) channel.get().close();
                    if (reply != null) peer.getOutputStream().write(reply.getBytes(US_ASCII));
                }
                if (allowed) {
                    String business = head(input);
                    require(business.startsWith((mode == Mode.HTTP ? "PUT" : "GET") + " /session HTTP/1.1\r\n"));
                    require(business.contains("\r\nAuthorization: Bearer synthetic\r\n"));
                    if (mode == Mode.HTTP) require(began.get() && input.read() == 42);
                    if (mode == Mode.WS) require(business.contains("\r\nUpgrade: websocket\r\n"));
                    String result = mode == Mode.WS ? "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n" : response("ok");
                    peer.getOutputStream().write(result.getBytes(US_ASCII));
                } else {
                    try { require(input.read() == -1); }
                    catch (SocketException reset) { require(!peer.isClosed()); }
                    require(!began.get());
                }
                request.get(4, TimeUnit.SECONDS);
            }
        }
    }

    private static String head(InputStream input) throws IOException {
        StringBuilder result = new StringBuilder();
        while (result.length() < 4096) {
            int value = input.read();
            if (value < 0) throw new EOFException();
            result.append((char) value);
            if (value == '\n' && result.toString().endsWith("\r\n\r\n")) return result.toString();
        }
        throw new AssertionError();
    }

    private static void require(boolean value) {
        if (!value) throw new AssertionError();
    }
}
