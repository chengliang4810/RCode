package com.jimuqu.gcode.nsh;

import java.net.URLEncoder;
import java.util.Arrays;
import java.util.Map;
import static java.nio.charset.StandardCharsets.UTF_8;

public final class PairedMobile {
    private static Map<String, Object> decode(byte[] body) {
        return ResourceJson.object(ResourceJson.parse(new String(body, UTF_8)));
    }

    private static void expect(RelayTunnel.Response response, int status, String operation) {
        if (response.status != status) throw new AssertionError(operation + " HTTP " + response.status);
    }

    public static void main(String[] args) throws Exception {
        var input = decode(System.in.readAllBytes());
        RelayTunnel relay = connect(input);
        try {
            run(relay, input);
        } finally {
            relay.close();
        }
    }

    private static RelayTunnel connect(Map<String, Object> input) throws Exception {
        var candidate = ResourceJson.object(input.get("candidate"));
        var key = ResourceJson.object(candidate.get("hostEncPubJwk"));
        return new RelayTunnel(ResourceJson.text(candidate.get("relayUrl")),
            ResourceJson.text(candidate.get("serverId")), Map.of("kty", "EC", "crv", "P-256",
                "x", ResourceJson.text(key.get("x")), "y", ResourceJson.text(key.get("y"))));
    }

    private static void run(RelayTunnel relay, Map<String, Object> input) throws Exception {
        String redeem = "/api/client-auth/pairing/redeem";
        var json = Map.of("Content-Type", "application/json");
        byte[] request = ResourceJson.stringify(input.get("redeem"), false).getBytes(UTF_8);
        var paired = relay.request(redeem, "POST", json, request, 8);
        expect(paired, 200, "pair");
        expect(relay.request(redeem, "POST", json, request, 8), 410, "replay");
        String auth = "Bearer " + ResourceJson.text(decode(paired.body).get("clientToken"));
        String project = ResourceJson.text(input.get("directory"));
        String directory = "?directory=" + URLEncoder.encode(project, UTF_8);
        var session = relay.request("/api/session" + directory, "POST",
            Map.of("Authorization", auth, "Content-Type", "application/json"), "{}".getBytes(UTF_8), 8);
        expect(session, 200, "session");
        String id = ResourceJson.text(decode(session.body).get("id"));
        if (id.isEmpty()) throw new AssertionError("session id");
        byte[] bytes = new byte[196_613];
        for (int i = 0; i < bytes.length; ++i) bytes[i] = (byte)i;
        String name = "移动 + #.bin";
        String raw = "/api/fs/raw" + directory + "&path=" + URLEncoder.encode(name, UTF_8);
        var modified = bytes.clone();
        modified[65536] ^= 1;
        upload(relay, auth, project, name, modified, bytes, 400);
        expect(relay.request(raw, "GET", Map.of("Authorization", auth), null, 8), 404, "rejected file");
        upload(relay, auth, project, name, bytes, bytes, 200);
        upload(relay, auth, project, name, modified, modified, 409);
        expect(relay.request(raw, "GET", Map.of(), null, 8), 401, "unauthenticated download");
        var part = relay.request(raw, "GET", Map.of("Authorization", auth, "Range", "bytes=65534-131073"), null, 8);
        expect(part, 206, "range");
        if (!"bytes 65534-131073/196613".equals(part.header("content-range"))
                || !Arrays.equals(part.body, Arrays.copyOfRange(bytes, 65534, 131074))) {
            throw new AssertionError("range data");
        }
        String version = part.header("etag");
        if (version == null || version.isEmpty()) throw new AssertionError("missing file version");
        var tail = relay.request(raw, "GET", Map.of("Authorization", auth, "Range", "bytes=131074-",
            "If-Range", version), null, 8);
        expect(tail, 206, "resume");
        if (!Arrays.equals(tail.body, Arrays.copyOfRange(bytes, 131074, bytes.length))) {
            throw new AssertionError("resume data");
        }
        var restart = relay.request(raw, "GET", Map.of("Authorization", auth, "Range", "bytes=131074-",
            "If-Range", "\"previous-version\""), null, 8);
        expect(restart, 200, "restart");
        if (restart.header("content-range") != null || !Arrays.equals(restart.body, bytes)) {
            throw new AssertionError("restart data");
        }
        var full = relay.request(raw, "GET", Map.of("Authorization", auth), null, 8);
        expect(full, 200, "download");
        if (!Arrays.equals(full.body, bytes)) throw new AssertionError("download data");
        if (!Boolean.TRUE.equals(input.get("coding"))) return;
        String base = "/api/session/" + id;
        byte[] source = SOURCE.getBytes(UTF_8);
        upload(relay, auth, project, "hello.ts", source, source, 200);
        submit(relay, auth, directory, base);
        relay.close();
        RelayTunnel resumed = connect(input);
        try {
            verify(resumed, auth, directory, base);
        } finally {
            resumed.close();
        }
    }

    private static final String SOURCE = "export const status = 'pending';\n";

    private static void upload(RelayTunnel relay, String auth, String project, String name,
                               byte[] payload, byte[] original, int status) throws Exception {
        String digest = AttachmentUploadPolicy.sha256(original);
        String mime = "application/octet-stream";
        String route = AttachmentUploadPolicy.projectRoute(project, name);
        var result = relay.request(route, "PUT",
            Map.of("Authorization", auth, "Content-Type", mime, "X-GCode-Mime", mime,
                "X-GCode-Content-Length", Integer.toString(original.length), "X-GCode-Sha256", digest,
                "X-GCode-Filename", AttachmentUploadPolicy.encode(name)), payload, 8);
        expect(result, status, "upload");
        var conflict = AttachmentUploadPolicy.projectConflict(route, result.status, name);
        if (status == 409) {
            if (!Map.of("status", 409, "code", "project_file_exists", "name", name).equals(conflict)
                    || AttachmentUploadPolicy.projectConflict(null, result.status, name) != null) {
                throw new AssertionError("project file conflict");
            }
        } else if (conflict != null) {
            throw new AssertionError("unexpected conflict");
        }
        if (status != 200) return;
        var receipt = decode(result.body);
        if (!Boolean.TRUE.equals(receipt.get("success")) || !digest.equals(receipt.get("sha256"))
                || AttachmentUploadPolicy.safeInteger(receipt.get("size")) != original.length
                || !java.nio.file.Path.of(project, name).toRealPath().equals(
                    java.nio.file.Path.of(ResourceJson.text(receipt.get("path"))).normalize())) {
            throw new AssertionError("upload receipt");
        }
    }

    private static void submit(RelayTunnel relay, String auth, String directory, String base) throws Exception {
        String text = "Only use read and edit. Read hello.ts, edit pending to ready, read it again to verify, then reply DONE.";
        byte[] body = ResourceJson.stringify(Map.of("id", "mobile-edit", "text", text), false).getBytes(UTF_8);
        expect(relay.request(base + "/prompt" + directory, "POST",
            Map.of("Authorization", auth, "Content-Type", "application/json"), body, 8), 200, "prompt");
    }

    private static void verify(RelayTunnel relay, String auth, String directory, String base) throws Exception {
        var headers = Map.of("Authorization", auth);
        long end = System.nanoTime() + java.util.concurrent.TimeUnit.SECONDS.toNanos(150);
        while (System.nanoTime() < end) {
            var page = relay.request(base + "/message" + directory + "&limit=16", "GET", headers, null, 8);
            expect(page, 200, "history");
            var tools = new java.util.ArrayList<String>();
            boolean finished = false;
            var rows = ResourceJson.array(decode(page.body).get("data"));
            for (int i = rows.size() - 1; i >= 0; --i) {
                var message = ResourceJson.object(rows.get(i));
                if (!"assistant".equals(message.get("type"))) continue;
                for (Object value : ResourceJson.array(message.get("parts"))) {
                    var part = ResourceJson.object(value);
                    if ("tool".equals(part.get("type")) &&
                            "completed".equals(ResourceJson.object(part.get("state")).get("status"))) {
                        tools.add(ResourceJson.text(part.get("tool")));
                    }
                    if (i == 0 && "stop".equals(message.get("finish")) && "text".equals(part.get("type"))
                            && ResourceJson.text(part.get("text")).contains("DONE")) finished = true;
                }
            }
            if (finished) {
                if (!tools.equals(java.util.List.of("read", "edit", "read"))) throw new AssertionError("tool sequence");
                var file = relay.request("/api/fs/raw" + directory + "&path=hello.ts", "GET", headers, null, 8);
                expect(file, 200, "source download");
                if (!SOURCE.replace("pending", "ready").equals(new String(file.body, UTF_8))) {
                    throw new AssertionError("source content");
                }
                verifyBranches(relay, auth, directory, base, rows, file.body);
                return;
            }
            Thread.sleep(500);
        }
        throw new AssertionError("coding timeout");
    }

    private static Map<String, Object> post(RelayTunnel relay, String auth, String path,
                                            Map<String, String> body, int status) throws Exception {
        var response = relay.request(path, "POST", Map.of("Authorization", auth, "Content-Type", "application/json"),
            ResourceJson.stringify(body, false).getBytes(UTF_8), 8);
        expect(response, status, "session operation");
        return status == 200 ? decode(response.body) : Map.of();
    }

    private static java.util.List<String> ids(java.util.List<Object> rows) {
        return rows.stream().map(row -> ResourceJson.text(ResourceJson.object(row).get("id"))).toList();
    }

    private static void checkHistory(RelayTunnel relay, String auth, String path,
                                     java.util.List<String> expected) throws Exception {
        var page = relay.request(path, "GET", Map.of("Authorization", auth), null, 8);
        expect(page, 200, "branch history");
        if (!ids(ResourceJson.array(decode(page.body).get("data"))).equals(expected)) {
            throw new AssertionError("branch messages");
        }
    }

    private static void verifyBranches(RelayTunnel relay, String auth, String directory, String base,
                                       java.util.List<Object> rows, byte[] edited) throws Exception {
        var original = ids(rows);
        var turn = Map.of("messageID", original.get(original.size() - 1));
        String last = original.get(0);
        String history = "/message" + directory + "&limit=16";
        String undo = "/changes/undo" + directory;
        var copies = new java.util.HashSet<String>();
        for (String action : java.util.List.of("fork", "clone")) {
            var copy = post(relay, auth, base + "/" + action + directory,
                action.equals("fork") ? Map.of("entryID", last, "position", "at") : Map.of(), 200);
            String path = "/api/session/" + ResourceJson.text(copy.get("id"));
            if (path.equals(base) || !copies.add(path)) throw new AssertionError("copy identity");
            checkHistory(relay, auth, path + history, original);
            post(relay, auth, path + undo, turn, 404);
        }
        post(relay, auth, base + "/revert/stage" + directory, turn, 200);
        post(relay, auth, base + "/revert/commit" + directory, Map.of(), 200);
        checkHistory(relay, auth, base + history, java.util.List.of());
        post(relay, auth, base + undo, turn, 400);
        for (String copy : copies) checkHistory(relay, auth, copy + history, original);
        String raw = "/api/fs/raw" + directory + "&path=hello.ts";
        var headers = Map.of("Authorization", auth);
        var current = relay.request(raw, "GET", headers, null, 8);
        expect(current, 200, "file after rewind");
        if (!Arrays.equals(current.body, edited)) throw new AssertionError("rewind modified code");
        post(relay, auth, base + "/branch" + directory, Map.of("entryID", last), 200);
        checkHistory(relay, auth, base + history, original);
        post(relay, auth, base + undo, turn, 200);
        checkHistory(relay, auth, base + history, original);
        var restored = relay.request(raw, "GET", headers, null, 8);
        expect(restored, 200, "file after undo");
        if (!SOURCE.equals(new String(restored.body, UTF_8))) throw new AssertionError("undo content");
    }
}
