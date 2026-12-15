package com.jimuqu.gcode.nsh;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.Map;
import java.util.Objects;
import java.util.concurrent.FutureTask;

public final class GlobalStreamAccessTest {
    private static final String JSON = "application/json; charset=utf-8";
    private static final String DENIED = "{\"code\":\"unauthorized\"}";

    public static void main(String[] args) throws Exception {
        verify(401, JSON, DENIED, "unauthorized");
        verify(401, JSON, "null", null);
        verify(401, JSON, "{\"code\":\"proxy\"}", null);
        verify(401, JSON, DENIED + "!", null);
        verify(401, "text/html", DENIED, null);
        verify(403, JSON, DENIED, null);
        verify(503, JSON, DENIED, null);
        GlobalStreamAccess access = new GlobalStreamAccess();
        access.begin(401, JSON);
        access.consume(DENIED.getBytes(StandardCharsets.UTF_8), DENIED.length());
        expect(access.reason(new RelayTunnelFailure(RelayTunnelFailure.Kind.DISCONNECTED)), null);
        expect(access.reason(new RelayTunnelFailure(RelayTunnelFailure.Kind.AUTHENTICATION, 401)), "relay_auth");
        try {
            access.consume(new byte[513], 513);
            throw new AssertionError("Bound missing");
        } catch (IOException oversized) {
            expect(access.reason(oversized), null);
        }
    }

    private static void verify(int status, String mime, String body, String expected) throws Exception {
        GlobalStreamAccess relay = new GlobalStreamAccess();
        if (relay.begin(status, mime)) {
            for (byte part : body.getBytes(StandardCharsets.UTF_8)) relay.consume(new byte[]{part}, 1);
        }
        expect(relay.reason(null), expected);
        try (ServerSocket listener = new ServerSocket(0, 1, InetAddress.getByName("127.0.0.1"))) {
            listener.setSoTimeout(3000);
            FutureTask<Void> serve = new FutureTask<>(() -> {
                try (Socket peer = listener.accept()) {
                    peer.setSoTimeout(3000);
                    BufferedReader input = new BufferedReader(new InputStreamReader(peer.getInputStream(), StandardCharsets.US_ASCII));
                    while (!input.readLine().isEmpty()) {}
                    String response = "HTTP/1.1 " + status + " Error\r\nContent-Type: " + mime
                        + "\r\nContent-Length: " + body.length() + "\r\n\r\n" + body;
                    peer.getOutputStream().write(response.getBytes(StandardCharsets.US_ASCII));
                }
                return null;
            });
            new Thread(serve).start();
            String url = "http://127.0.0.1:" + listener.getLocalPort() + "/api/gcode/events";
            try (RuntimeBridgeHttp.Stream stream = RuntimeBridgeHttp.open(url, "GET", Map.of(), null, 3000, 3000)) {
                GlobalStreamAccess direct = new GlobalStreamAccess();
                if (direct.begin(stream.status, stream.header("content-type"))) direct.read(stream);
                expect(direct.reason(null), expected);
            }
            serve.get();
        }
    }

    private static void expect(String actual, String expected) {
        if (!Objects.equals(actual, expected)) throw new AssertionError("Expected " + expected + ", received " + actual);
    }
}
