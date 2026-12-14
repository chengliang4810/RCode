package com.jimuqu.gcode.nsh;

import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.io.IOException;
import java.net.ServerSocket;
import java.net.InetAddress;
import java.net.URI;
import java.net.URLDecoder;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.Map;
import java.util.concurrent.CompletableFuture;

public final class MediaRangeCheck implements HostLease {
    static final String FILE = "D:/视频/clip +&#%.mp4";
    static final long SIZE = 32L * 1024 * 1024 + 3;
    final ServerSocket server;
    final Thread worker;
    volatile String version = "\"v1\"";

    MediaRangeCheck() throws IOException {
        server = new ServerSocket(0, 1, InetAddress.getByName("127.0.0.1"));
        worker = new Thread(this::serve);
        worker.start();
    }

    void serve() {
        while (!server.isClosed()) {
            try (var peer = server.accept()) {
                peer.setSoTimeout(3000);
                BufferedReader reader = new BufferedReader(new InputStreamReader(peer.getInputStream(), StandardCharsets.US_ASCII));
                URI uri = URI.create(reader.readLine().split(" ")[1]);
                assert uri.getPath().equals("/api/fs/raw");
                assert URLDecoder.decode(uri.getRawQuery(), StandardCharsets.UTF_8).equals("path=" + FILE);
                String line, header = "";
                while (!(line = reader.readLine()).isEmpty()) {
                    if (line.regionMatches(true, 0, "Range: bytes=", 0, 13)) header = line.substring(13);
                }
                String[] range = header.split("-");
                long start = Long.parseLong(range[0]), end = Long.parseLong(range[1]);
                String tag = version;
                byte[] bytes = new byte[(int)(end - start + 1)];
                Arrays.fill(bytes, (byte)(start / ResourceMediaSource.CHUNK_SIZE + ("\"v2\"".equals(tag) ? 1 : 0)));
                String response = "HTTP/1.1 206 Partial Content\r\nContent-Type: video/mp4\r\n"
                    + "Content-Range: bytes " + start + "-" + end + "/" + SIZE + "\r\n"
                    + (tag == null ? "" : "ETag: " + tag + "\r\n")
                    + "Connection: close\r\nContent-Length: " + bytes.length + "\r\n\r\n";
                peer.getOutputStream().write(response.getBytes(StandardCharsets.US_ASCII));
                peer.getOutputStream().write(bytes);
            } catch (IOException failure) {
                if (!server.isClosed()) throw new AssertionError(failure);
            }
        }
    }

    public CompletableFuture<RawResponse> readMediaRange(String path, long start, long end) {
        String route = ResourceMediaSource.rangeRoute(path, start, end);
        try {
            RuntimeBridgeHttp.Response response = RuntimeBridgeHttp.read(
                "http://127.0.0.1:" + server.getLocalPort() + route, "GET",
                Map.of("Range", "bytes=" + start + "-" + end), null, (int)(end - start + 1), 3000, 3000);
            return CompletableFuture.completedFuture(new RawResponse(
                response.status, response.header("content-type"), response.data, response.headers));
        } catch (IOException e) {
            return CompletableFuture.failedFuture(e);
        }
    }

    interface Operation { void run() throws IOException; }
    static void reject(Operation operation) {
        try {
            operation.run();
            throw new AssertionError("unexpected media read");
        } catch (IOException expected) {}
    }

    public static void main(String[] args) throws Exception {
        for (String path : new String[]{"D:relative", "../clip", "/a/../b", "//server/file", "https://example.com/file"}) {
            assert ResourceMediaSource.rangeRoute(path, 0, 0) == null;
        }
        assert ResourceMediaSource.rangeRoute("/clip.mp4", 0, 0) != null;
        assert ResourceMediaSource.rangeRoute(FILE, 0, ResourceMediaSource.CHUNK_SIZE) == null;
        MediaRangeCheck host = new MediaRangeCheck();
        try {
            ResourceMediaSource media = ResourceMediaSource.open(host, FILE, SIZE);
            try (ResourceMediaSource.Reader reader = media.reader()) {
                byte[] buf = new byte[8];
                assert reader.readAt(0, buf, 0, 8) == 8 && buf[0] == 0;
                assert reader.readAt(SIZE - 3, buf, 0, 8) == 3 && buf[0] == 32;
                host.version = "\"v2\"";
                reject(() -> reader.readAt(0, buf, 0, 1));
                reject(() -> reader.readAt(SIZE - 3, buf, 0, 1));
            }
            host.version = null;
            reject(() -> ResourceMediaSource.open(host, FILE, SIZE));
            host.version = "W/\"v1\"";
            reject(() -> ResourceMediaSource.open(host, FILE, SIZE));
            System.out.println("MEDIA_RANGE_OK");
        } finally {
            host.server.close();
            host.worker.join();
        }
    }

    public boolean isCurrent() { return !server.isClosed(); }
    public Scope scope() { throw new UnsupportedOperationException(); }
    public void onRetire(Runnable cleanup) { throw new UnsupportedOperationException(); }
    public CompletableFuture<JsonResponse> json(String path, String method, Map<String, ?> body) { throw new UnsupportedOperationException(); }
    public CompletableFuture<RawResponse> read(String path, int limit) { throw new UnsupportedOperationException(); }
    public CompletableFuture<Socket> openWebSocket(String path, SocketListener listener) { throw new UnsupportedOperationException(); }
}
