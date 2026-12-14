package com.jimuqu.gcode.nsh;

import java.io.*;
import java.math.BigInteger;
import java.net.InetAddress;
import java.nio.charset.StandardCharsets;
import java.security.KeyStore;
import java.security.interfaces.ECPublicKey;
import java.util.*;
import java.util.concurrent.*;
import javax.net.ssl.*;

public final class RelayTlsTest {
    private enum Transport { RELAY, DIRECT, SESSION }

    public static void main(String[] args) throws Exception {
        char[] pass = System.getenv("RELAY_TLS_TEST_PASS").toCharArray();
        KeyStore keys = KeyStore.getInstance("PKCS12");
        try (var file = new FileInputStream(args[0])) { keys.load(file, pass); }
        var km = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm());
        km.init(keys, pass);
        var server = SSLContext.getInstance("TLS");
        server.init(km.getKeyManagers(), null, null);
        var point = ((ECPublicKey) keys.getCertificate("relay").getPublicKey()).getW();
        var jwk = Map.of("kty", "EC", "crv", "P-256", "x", coordinate(point.getAffineX()), "y", coordinate(point.getAffineY()));
        var trust = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm());
        trust.init(keys);
        var client = SSLContext.getInstance("TLS");
        client.init(null, trust.getTrustManagers(), null);
        var previous = SSLContext.getDefault();
        try {
            verify(server, jwk, "relay.test", false);
            SSLContext.setDefault(client);
            verify(server, jwk, "relay.test", true);
            verify(server, jwk, "wrong.test", false);
        } finally {
            SSLContext.setDefault(previous);
        }
        System.out.println("PASS Relay, direct WebSocket and session TLS trust, SNI and hostname");
    }

    private static String coordinate(BigInteger value) {
        byte[] raw = value.toByteArray(), fixed = new byte[32];
        int length = Math.min(raw.length, fixed.length);
        System.arraycopy(raw, raw.length - length, fixed, fixed.length - length, length);
        return RelayTunnelCrypto.base64Url(fixed);
    }

    private static void verify(SSLContext server, Map<String, String> jwk, String host, boolean allowed) throws Exception {
        for (Transport transport : Transport.values()) verify(server, jwk, host, allowed, transport);
    }

    private static void verify(SSLContext server, Map<String, String> jwk, String host, boolean allowed, Transport transport) throws Exception {
        InetAddress address = InetAddress.getByName(host);
        if (!address.isLoopbackAddress()) throw new AssertionError("Loopback required");
        try (var listener = server.getServerSocketFactory().createServerSocket(0, 1, address)) {
            listener.setSoTimeout(5000);
            var received = new FutureTask<Boolean>(() -> {
                try (var peer = (SSLSocket) listener.accept()) {
                    peer.setSoTimeout(5000);
                    try { peer.startHandshake(); }
                    catch (SSLException | java.net.SocketException rejected) { return false; }
                    var session = (ExtendedSSLSession) peer.getSession();
                    if (!session.getRequestedServerNames().contains(new SNIHostName(host))) throw new AssertionError("Missing SNI");
                    var input = new BufferedReader(new InputStreamReader(peer.getInputStream(), StandardCharsets.US_ASCII));
                    String request = input.readLine();
                    if (request == null || !request.startsWith("GET /ws")) throw new AssertionError("Missing upgrade");
                    peer.getOutputStream().write("HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n".getBytes(StandardCharsets.US_ASCII));
                    return true;
                }
            });
            new Thread(received).start();
            String endpoint = "wss://" + host + ":" + listener.getLocalPort() + "/ws";
            boolean upgraded = reachedUpgrade(endpoint, jwk, transport);
            if (received.get(6, TimeUnit.SECONDS) != allowed || upgraded != allowed)
                throw new AssertionError("Unexpected TLS result for " + transport + " " + host);
        }
    }

    private static boolean reachedUpgrade(String endpoint, Map<String, String> jwk, Transport transport) throws Exception {
        try {
            switch (transport) {
                case RELAY -> {
                    var tunnel = new RelayTunnel(endpoint, "fixture", jwk);
                    try { tunnel.request("/api/stats", "GET", Map.of(), null, 5); }
                    finally { tunnel.close(); }
                }
                case DIRECT -> RuntimeBridgeWebSocket.connect(endpoint, Map.of(), 5000, 1024, null);
                case SESSION -> SessionMessageStreamDirect.open(endpoint, Map.of(), 5000);
            }
            throw new AssertionError("Unexpected success");
        } catch (RelayTunnelFailure failure) {
            return failure.isAuthentication();
        } catch (RuntimeBridgeWebSocket.HandshakeException failure) {
            if (failure.status != 403) throw failure;
            return true;
        } catch (SSLHandshakeException rejected) {
            return false;
        }
    }
}
