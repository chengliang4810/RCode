package com.jimuqu.gcode.nsh;

import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.TimeUnit;

/**
 * JVM contract test for the resources/preview bridges' pure logic.
 * Run with the commands in tests/resources-preview/README.md; no JUnit, no device.
 */
public final class ResourcesPreviewTest {
    private static int passed = 0;
    private static final List<String> failures = new ArrayList<>();

    public static void main(String[] args) throws Exception {
        mediaPolicy();
        canonicalFiles();
        previewScopeAdmission();
        loopbackAdmission();
        scopeRouting();
        responseValidation();
        json();
        contactAttachments();
        projectIcons();
        previewRequests();
        windowPresentationHold();
        mediaSavePolicy();
        System.out.println(passed + " assertions passed");
        if (!failures.isEmpty()) {
            System.out.println(failures.size() + " FAILED:");
            for (String failure : failures) System.out.println("  " + failure);
            System.exit(1);
        }
    }

    // ------------------------------------------------------------------- groups

    private static void windowPresentationHold() {
        check("window hold starts clear", !ForegroundHold.windowHeld() && !ForegroundHold.held());
        ForegroundHold.WindowToken first = new ForegroundHold.WindowToken();
        check("window token sets windowHeld without suppressing onPause held", ForegroundHold.windowHeld() && !ForegroundHold.held());
        ForegroundHold.WindowToken second = new ForegroundHold.WindowToken();
        first.release();
        first.release();
        check("duplicate release does not undercount active sibling token", ForegroundHold.windowHeld() && !ForegroundHold.held());
        second.release();
        check("window hold clears once all tokens release", !ForegroundHold.windowHeld() && !ForegroundHold.held());
    }

    private static void mediaSavePolicy() {
        check("document MIME keeps clean video/mp4", "video/mp4".equals(ResourceBridge.documentMimeType("video/mp4")));
        check("document MIME strips codec parameters and lowercases",
                "video/mp4".equals(ResourceBridge.documentMimeType(" VIDEO/MP4 ; codecs=\"avc1.42E01E\" ")));
        check("document MIME strips audio parameters",
                "audio/ogg".equals(ResourceBridge.documentMimeType("audio/ogg; codecs=opus")));
        check("document MIME falls back on blank or malformed values",
                "application/octet-stream".equals(ResourceBridge.documentMimeType(null))
                        && "application/octet-stream".equals(ResourceBridge.documentMimeType(""))
                        && "application/octet-stream".equals(ResourceBridge.documentMimeType("video"))
                        && "application/octet-stream".equals(ResourceBridge.documentMimeType("video/mp4/extra"))
                        && "application/octet-stream".equals(ResourceBridge.documentMimeType("video/mp 4")));
        check("share MIME strips parameters and falls back to wildcard",
                "video/quicktime".equals(ResourceBridge.shareMimeType("Video/QuickTime; charset=binary"))
                        && "*/*".equals(ResourceBridge.shareMimeType("invalid")));

        check("gallery save enabled for image and video on Android 10+",
                ResourceBridge.shouldSaveToGallery("image", 29)
                        && ResourceBridge.shouldSaveToGallery("video", 35)
                        && !ResourceBridge.shouldSaveToGallery("image", 28)
                        && !ResourceBridge.shouldSaveToGallery("video", 28)
                        && !ResourceBridge.shouldSaveToGallery("audio", 35)
                        && !ResourceBridge.shouldSaveToGallery("svg", 35)
                        && !ResourceBridge.shouldSaveToGallery("pdf", 35)
                        && !ResourceBridge.shouldSaveToGallery("text", 35)
                        && !ResourceBridge.shouldSaveToGallery("binary", 35));
        check("gallery MIME preserves clean image/video MIME and falls back to extension",
                "image/jpeg".equals(ResourceBridge.galleryMimeType("image", "IMAGE/JPEG; charset=binary", "photo"))
                        && "image/webp".equals(ResourceBridge.galleryMimeType("image", "", "pic.webp"))
                        && "image/png".equals(ResourceBridge.galleryMimeType("image", "image/svg+xml", "opaque"))
                        && "video/quicktime".equals(ResourceBridge.galleryMimeType("video", "", "clip.mov"))
                        && "video/mp4".equals(ResourceBridge.galleryMimeType("video", "application/octet-stream", "clip")));

        ForegroundHold.WindowToken dialogHold = new ForegroundHold.WindowToken();
        ForegroundHold.Token pickerHold = new ForegroundHold.Token();
        check("in-player picker holds both window and foreground tokens",
                ForegroundHold.windowHeld() && ForegroundHold.held());
        pickerHold.release();
        check("releasing picker hold keeps preview dialog window hold intact",
                ForegroundHold.windowHeld() && !ForegroundHold.held());
        dialogHold.release();
        check("releasing dialog hold clears all holds",
                !ForegroundHold.windowHeld() && !ForegroundHold.held());

        final boolean[] saveCalled = { false };
        ResourceBridge.SaveRequest.pending = uri -> saveCalled[0] = (uri == null);
        check("SaveRequest ignores unrelated request code", !ResourceBridge.SaveRequest.deliver(0x1111, null));
        check("SaveRequest delivers once for matching code", ResourceBridge.SaveRequest.deliver(ResourceBridge.SaveRequest.REQUEST_CODE, null) && saveCalled[0]);
        check("SaveRequest clears pending callback after delivery", ResourceBridge.SaveRequest.pending == null);
    }

    private static void projectIcons() throws Exception {
        Map<String, Object> source = new LinkedHashMap<>(Map.of("kind", "projectIcon", "projectID", "é #?", "updatedAt", 123));
        check("project icon route", ResourceBridge.ProjectIcon.parse(source).route.equals("/api/projects/%C3%A9%20%23%3F/icon?v=123"));
        for (String invalid : List.of("https://example.invalid/icon", "../a", "%2F", "..", " id", "bad\n")) {
            source.put("projectID", invalid);
            expectInvalid("project icon ID rejected: " + invalid, () -> ResourceBridge.ProjectIcon.parse(source));
        }
        source.put("projectID", "p");
        source.put("updatedAt", true);
        expectInvalid("project icon boolean version", () -> ResourceBridge.ProjectIcon.parse(source));
        source.put("updatedAt", 123);
        source.put("url", "https://example.invalid/icon");
        expectInvalid("project icon URL override", () -> ResourceBridge.ProjectIcon.parse(source));
        byte[] bytes = {1, 2, 3};
        check("project icon SVG", ResourceBridge.ProjectIcon.imageSource(new HostLease.RawResponse(200, "image/svg+xml; charset=utf-8", bytes, Map.of()))
                .equals("data:image/svg+xml;base64,AQID"));
        expectInvalid("project icon HTML response", () -> ResourceBridge.ProjectIcon.imageSource(new HostLease.RawResponse(200, "text/html", bytes, Map.of())));
        expectInvalid("project icon redirect response", () -> ResourceBridge.ProjectIcon.imageSource(new HostLease.RawResponse(302, "image/png", bytes, Map.of())));
        expectInvalid("project icon byte cap", () -> ResourceBridge.ProjectIcon.imageSource(new HostLease.RawResponse(200, "image/png", new byte[ResourceBridge.ProjectIcon.LIMIT + 1], Map.of())));
    }

    private static void mediaPolicy() {
        check("m3u playlist", ResourceMediaPolicy.kind("/a/list.m3u", "", false, false).equals("binary"));
        check("hls mime", ResourceMediaPolicy.kind("/a/x", "application/vnd.apple.mpegurl", false, false).equals("binary"));
        check("png", ResourceMediaPolicy.kind("/a/b.PNG", "", false, false).equals("image"));
        check("jpeg mime", ResourceMediaPolicy.kind("/a/opaque", "image/jpeg; charset=x", false, false).equals("image"));
        check("svg by ext", ResourceMediaPolicy.kind("/a/b.svg", "", false, false).equals("svg"));
        check("svg by mime", ResourceMediaPolicy.kind("/a/b", "image/svg+xml", false, false).equals("svg"));
        check("pdf", ResourceMediaPolicy.kind("/a/b.pdf", "", false, false).equals("pdf"));
        check("video mime", ResourceMediaPolicy.kind("/a/b", "video/mp4", false, false).equals("video"));
        check("audio mime", ResourceMediaPolicy.kind("/a/b", "audio/mpeg; charset=x", false, false).equals("audio"));
        check("mp4 ext", ResourceMediaPolicy.kind("/a/b.mp4", "", false, false).equals("video"));
        check("flac ext", ResourceMediaPolicy.kind("/a/b.flac", "", false, false).equals("audio"));
        check("text default", ResourceMediaPolicy.kind("/a/b.txt", "", false, false).equals("text"));
        check("binary flag", ResourceMediaPolicy.kind("/a/b.txt", "", true, false).equals("binary"));
        check("null byte", ResourceMediaPolicy.kind("/a/b.txt", "", false, true).equals("binary"));
        check("trailing dot extension", ResourceMediaPolicy.kind("/a/dir.v2/file", "", false, false).equals("text"));
        check("html path", ResourceMediaPolicy.isHtmlPath("/a/b.HTM"));
        check("HTML file reads use the native preview limit", ResourceMediaPolicy.readLimit("/a/b.HTM", "text") == ResourceWebPreviewScope.RESPONSE_LIMIT);
        check("text and SVG keep their source limit", ResourceMediaPolicy.readLimit("/a/b.txt", "text") == ResourceMediaPolicy.TEXT_LIMIT
                && ResourceMediaPolicy.readLimit("/a/b.svg", "svg") == ResourceMediaPolicy.TEXT_LIMIT);
        check("attachment text does not receive the HTML file limit", ResourceMediaPolicy.readLimit(null, "text") == ResourceMediaPolicy.TEXT_LIMIT);
        check("null scan", ResourceMediaPolicy.containsNull(new byte[] {1, 0, 2}));
    }

    private static void canonicalFiles() {
        check("root", ResourceWebPreviewScope.canonicalFile("/"));
        check("nested", ResourceWebPreviewScope.canonicalFile("/a/b.html"));
        check("relative", !ResourceWebPreviewScope.canonicalFile("a/b"));
        check("double slash", !ResourceWebPreviewScope.canonicalFile("//a"));
        check("empty segment", !ResourceWebPreviewScope.canonicalFile("/a//b"));
        check("dot", !ResourceWebPreviewScope.canonicalFile("/a/./b"));
        check("dotdot", !ResourceWebPreviewScope.canonicalFile("/a/../b"));
        check("backslash", !ResourceWebPreviewScope.canonicalFile("/a\\b"));
        check("control", !ResourceWebPreviewScope.canonicalFile("/a\u0001b"));
        check("within root", ResourceWebPreviewScope.within("/a/b", "/"));
        check("within dir", ResourceWebPreviewScope.within("/a/b", "/a"));
        check("within prefix trap", !ResourceWebPreviewScope.within("/ab/b", "/a"));
        check("utf8 length", ResourceWebPreviewScope.utf8Length("é") == 2);
    }

    private static void previewScopeAdmission() throws Exception {
        ResourceWebPreviewScope scope = ResourceWebPreviewScope.html("/project", "/project/index.html");
        check("html entry encoded", scope.entryPath.equals("/project/index.html"));
        check("html directory scope", scope.directory.equals("/project") && scope.proxyBase == null);
        expectInvalid("html outside", () -> ResourceWebPreviewScope.html("/project", "/other/index.html"));
        expectInvalid("html non html", () -> ResourceWebPreviewScope.html("/project", "/project/index.txt"));
        expectInvalid("html traversal", () -> ResourceWebPreviewScope.html("/project", "/project/../x.html"));
    }

    private static void loopbackAdmission() throws Exception {
        ResourceWebPreviewScope.loopback("https://localhost:3000/path?x=1");
        ResourceWebPreviewScope.loopback("http://127.0.0.1:5173/");
        ResourceWebPreviewScope.loopback("https://0.0.0.0:8080/a#b");
        expectInvalid("ftp scheme", () -> ResourceWebPreviewScope.loopback("ftp://localhost/x"));
        expectInvalid("external host", () -> ResourceWebPreviewScope.loopback("https://example.com/x"));
        expectInvalid("credentials", () -> ResourceWebPreviewScope.loopback("https://user:pass@localhost/x"));
        expectInvalid("token query", () -> ResourceWebPreviewScope.loopback("https://localhost/x?token=1"));
        expectInvalid("preview token", () -> ResourceWebPreviewScope.loopback("https://localhost/x?gcode_preview_token=1"));
        expectInvalid("port zero", () -> ResourceWebPreviewScope.loopback("https://localhost:0/x"));
        expectInvalid("control char", () -> ResourceWebPreviewScope.loopback("https://localhost/a b"));
        expectInvalid("backslash", () -> ResourceWebPreviewScope.loopback("https://localhost/a\\b"));
        expectInvalid("space in host", () -> ResourceWebPreviewScope.loopback("https://local host/x"));
    }

    private static void scopeRouting() throws Exception {
        ResourceWebPreviewScope scope = ResourceWebPreviewScope.html("/project", "/project/index.html");
        check("route entry", scope.route("gcode-resource://owner/project/index.html", "owner").equals("/api/fs/serve/project/index.html"));
        check("route space", scope.route("gcode-resource://owner/project/a%20b.txt", "owner").equals("/api/fs/serve/project/a%20b.txt"));
        expectInvalid("route outside", () -> scope.route("gcode-resource://owner/other/x.html", "owner"));
        expectInvalid("route wrong owner", () -> scope.route("gcode-resource://intruder/project/index.html", "owner"));
        expectInvalid("route port", () -> scope.route("gcode-resource://owner:80/project/index.html", "owner"));
        expectInvalid("route credentials", () -> scope.route("gcode-resource://u@owner/project/index.html", "owner"));
        expectInvalid("route token", () -> scope.route("gcode-resource://owner/project/index.html?access_token=1", "owner"));
        expectInvalid("route dotdot", () -> scope.route("gcode-resource://owner/project/../secret", "owner"));
        expectInvalid("encoded slash escape", () -> scope.route("gcode-resource://owner/project/a%2F..%2Fb", "owner"));

        ResourceWebPreviewScope.Loopback target = ResourceWebPreviewScope.loopback("https://localhost:3000/app/index.html?q=1");
        ResourceWebPreviewScope proxy = ResourceWebPreviewScope.proxy("/api/preview/proxy/" + "a".repeat(32), target);
        check("proxy entry", proxy.entryPath.equals("/api/preview/proxy/" + "a".repeat(32) + "/app/index.html?q=1"));
        check("proxy route", proxy.route("gcode-resource://owner" + proxy.entryPath, "owner").startsWith("/api/preview/proxy/"));
        expectInvalid("proxy base", () -> ResourceWebPreviewScope.proxy("/api/preview/proxy/xyz", target));
        expectInvalid("proxy outside", () -> proxy.route("gcode-resource://owner/api/elsewhere/x", "owner"));

        check("encode path", ResourceWebPreviewScope.encodePath("/a b/c.txt").equals("/a%20b/c.txt"));
        check("stat route", ResourceWebPreviewScope.statRoute("/a b/c.txt").equals("/api/fs/stat?path=%2Fa%20b%2Fc.txt"));
        check("decode", "/a b".equals(ResourceWebPreviewScope.percentDecode("%2Fa%20b")));
        check("decode invalid", ResourceWebPreviewScope.percentDecode("%2") == null);
    }

    private static void responseValidation() throws Exception {
        ResourceWebPreviewScope.validate(new ResourceWebPreviewScope.ResourceWebPreviewResponse(200, "text/html; charset=utf-8",
                "x".getBytes(StandardCharsets.UTF_8)), true);
        expectFailure("300 status", () -> ResourceWebPreviewScope.validate(
                new ResourceWebPreviewScope.ResourceWebPreviewResponse(300, "text/html", new byte[0]), true));
        expectFailure("document mime", () -> ResourceWebPreviewScope.validate(
                new ResourceWebPreviewScope.ResourceWebPreviewResponse(200, "text/plain", new byte[0]), true));
        expectFailure("mime newline", () -> ResourceWebPreviewScope.validate(
                new ResourceWebPreviewScope.ResourceWebPreviewResponse(200, "text/html\nx", new byte[0]), true));

        ResourceWebPreviewScope.validateStat(new ResourceWebPreviewScope.ResourceWebPreviewResponse(200, "application/json",
                "{\"isFile\":true,\"size\":10}".getBytes(StandardCharsets.UTF_8)));
        expectFailure("stat not file", () -> ResourceWebPreviewScope.validateStat(
                new ResourceWebPreviewScope.ResourceWebPreviewResponse(200, "application/json",
                        "{\"isFile\":false}".getBytes(StandardCharsets.UTF_8))));
        expectFailure("stat mime", () -> ResourceWebPreviewScope.validateStat(
                new ResourceWebPreviewScope.ResourceWebPreviewResponse(200, "text/plain",
                        "{\"isFile\":true,\"size\":1}".getBytes(StandardCharsets.UTF_8))));
        expectCode("stat too large", "limit", () -> ResourceWebPreviewScope.validateStat(
                new ResourceWebPreviewScope.ResourceWebPreviewResponse(200, "application/json",
                        ("{\"isFile\":true,\"size\":" + (ResourceWebPreviewScope.RESPONSE_LIMIT + 1) + "}").getBytes(StandardCharsets.UTF_8))));
    }

    private static void json() {
        Map<String, Object> value = new LinkedHashMap<>();
        value.put("z", 1.0);
        value.put("a", Arrays.asList("x", true, null));
        check("json sorted", ResourceJson.stringify(value, true).equals("{\"a\":[\"x\",true,null],\"z\":1}"));
        Object parsed = ResourceJson.parse("{\"a\":[1,{\"b\":null}],\"c\":\"d\\u0041\"}");
        Map<String, Object> object = ResourceJson.object(parsed);
        check("json parse map", object != null && object.containsKey("c"));
        check("json unicode escape", "dA".equals(object.get("c")));
        check("json bad", ResourceJson.parse("{") == null);
        check("json integer helper", Long.valueOf(5).equals(ResourceJson.integer(5.0, 0, 10)));
        check("json integral check", ResourceJson.integer(5.5, 0, 10) == null);
        check("json bool not number", ResourceJson.number(Boolean.TRUE) == null);
    }

    private static void contactAttachments() throws Exception {
        Map<String, Object> descriptor = new LinkedHashMap<>();
        descriptor.put("type", "file");
        descriptor.put("attachmentID", "abc.DEF-1");
        byte[] data = "hello".getBytes(StandardCharsets.UTF_8);
        descriptor.put("sha256", ResourceBridge.sha256Hex(data));
        descriptor.put("size", (double) data.length);
        descriptor.put("mime", "text/plain");
        descriptor.put("filename", "note.txt");
        descriptor.put("generation", 7.0);
        Map<String, Object> source = new LinkedHashMap<>();
        source.put("kind", "contact");
        source.put("assistantID", "assistant 1");
        source.put("descriptor", descriptor);
        ResourceBridge.ContactAttachment contact = ResourceBridge.ContactAttachment.parse(source);
        check("contact route encodes", contact.route.equals("/api/gcode/assistants/assistant%201/contact/attachments/abc.DEF-1"));
        check("contact generation route", contact.generationRoute.endsWith("/contact/messages?limit=1"));
        check("contact name", contact.name.equals("note.txt"));
        check("contact descriptor round trip", contact.descriptor().get("generation").equals(7L));
        check("contact descriptor omits absent", !contact.descriptor().containsKey("filename") == false);

        FakeLease lease = new FakeLease();
        lease.raw("/api/gcode/assistants/assistant%201/contact/messages?limit=1", 200, "application/json",
                "{\"generation\":7}".getBytes(StandardCharsets.UTF_8));
        lease.raw(contact.route, 200, "text/plain", data);
        HostLease.RawResponse verified = contact.readVerified(1000, lease);
        check("contact verified bytes", verified.data.length == 5);

        lease.reset();
        lease.raw("/api/gcode/assistants/assistant%201/contact/messages?limit=1", 200, "application/json",
                "{\"generation\":8}".getBytes(StandardCharsets.UTF_8));
        expectCode("contact stale generation", "stale", () -> contact.readVerified(1000, lease));

        Map<String, Object> wrongHash = new LinkedHashMap<>(descriptor);
        wrongHash.put("sha256", "b".repeat(64));
        Map<String, Object> badSource = new LinkedHashMap<>(source);
        badSource.put("descriptor", wrongHash);
        ResourceBridge.ContactAttachment mismatch = ResourceBridge.ContactAttachment.parse(badSource);
        FakeLease mismatchLease = new FakeLease();
        mismatchLease.raw(mismatch.generationRoute, 200, "application/json", "{\"generation\":7}".getBytes(StandardCharsets.UTF_8));
        mismatchLease.raw(mismatch.route, 200, "text/plain", data);
        expectCode("contact digest mismatch", "invalid", () -> mismatch.readVerified(1000, mismatchLease));

        Map<String, Object> legacy = new LinkedHashMap<>(descriptor);
        legacy.remove("generation");
        Map<String, Object> legacySource = new LinkedHashMap<>(source);
        legacySource.put("descriptor", legacy);
        ResourceBridge.ContactAttachment legacyContact = ResourceBridge.ContactAttachment.parse(legacySource);
        check("legacy contact has no generation", legacyContact.generation == null);

        Map<String, Object> boolSize = new LinkedHashMap<>(descriptor);
        boolSize.put("size", Boolean.TRUE);
        Map<String, Object> badSizeSource = new LinkedHashMap<>(source);
        badSizeSource.put("descriptor", boolSize);
        expectInvalid("contact boolean size", () -> ResourceBridge.ContactAttachment.parse(badSizeSource));

        Map<String, Object> tooBig = new LinkedHashMap<>(descriptor);
        tooBig.put("size", (double) (ResourceMediaPolicy.BINARY_LIMIT + 1));
        Map<String, Object> tooBigSource = new LinkedHashMap<>(source);
        tooBigSource.put("descriptor", tooBig);
        expectInvalid("contact size limit", () -> ResourceBridge.ContactAttachment.parse(tooBigSource));

        Map<String, Object> extra = new LinkedHashMap<>(source);
        extra.put("path", "/etc/passwd");
        expectInvalid("contact extra key", () -> ResourceBridge.ContactAttachment.parse(extra));

        Map<String, Object> traversalName = new LinkedHashMap<>(descriptor);
        traversalName.put("filename", "../secret");
        Map<String, Object> traversalSource = new LinkedHashMap<>(source);
        traversalSource.put("descriptor", traversalName);
        expectInvalid("contact traversal name", () -> ResourceBridge.ContactAttachment.parse(traversalSource));
    }

    private static void previewRequests() throws Exception {
        Map<String, Object> expected = new LinkedHashMap<>();
        expected.put("hostID", "host");
        expected.put("lease", "1b4e28ba-2fa1-11d2-883f-0016d3cca427");
        Map<String, Object> html = new LinkedHashMap<>();
        html.put("kind", "html");
        html.put("directory", "/project");
        html.put("path", "/project/index.html");
        html.put("expectedHost", expected);
        html.put("owner", "owner-1");
        ResourceWebPreviewBridge.Request request = ResourceWebPreviewBridge.Request.parse(html);
        check("preview request scope", request.scope.directory.equals("/project"));

        Map<String, Object> loopback = new LinkedHashMap<>();
        loopback.put("kind", "loopback");
        loopback.put("url", "https://localhost:5173/app");
        loopback.put("expectedHost", expected);
        loopback.put("owner", "owner_2");
        ResourceWebPreviewBridge.Request parsed = ResourceWebPreviewBridge.Request.parse(loopback);
        check("preview loopback", parsed.url.equals("https://localhost:5173/app") && parsed.scope == null);

        Map<String, Object> badOwner = new LinkedHashMap<>(html);
        badOwner.put("owner", "bad owner!");
        expectInvalid("preview owner", () -> ResourceWebPreviewBridge.Request.parse(badOwner));

        Map<String, Object> extra = new LinkedHashMap<>(html);
        extra.put("sessionId", "x");
        expectInvalid("preview extra key", () -> ResourceWebPreviewBridge.Request.parse(extra));

        Map<String, Object> svg = new LinkedHashMap<>();
        svg.put("lease", "1b4e28ba-2fa1-11d2-883f-0016d3cca427");
        svg.put("expectedHost", expected);
        svg.put("active", true);
        ResourceSVGImageComponent.Request svgRequest = ResourceSVGImageComponent.Request.parse(svg);
        check("svg request", svgRequest.active && svgRequest.lease.startsWith("1b4e28ba"));
        Map<String, Object> inactive = new LinkedHashMap<>(svg);
        inactive.put("active", "yes");
        expectInvalid("svg active type", () -> ResourceSVGImageComponent.Request.parse(inactive));

        var leased = java.nio.file.Files.createTempFile("resource-preview", ".svg");
        try {
            byte[] original = "<svg xmlns=\"http://www.w3.org/2000/svg\"/>".getBytes(StandardCharsets.UTF_8);
            java.nio.file.Files.write(leased, original);
            check("svg source bytes", Arrays.equals(original, ResourceSVGImageComponent.load(leased.toFile())));
            java.nio.file.Files.write(leased, new byte[ResourceSVGImageComponent.BYTE_LIMIT + 1]);
            ResourceSVGImageComponent.load(leased.toFile());
            check("svg byte limit", false);
        } catch (ResourceFailure expectedFailure) {
            check("svg byte limit", expectedFailure.code.equals("limit"));
        } finally {
            java.nio.file.Files.deleteIfExists(leased);
        }
        var state = new ResourceSVGImageComponent.Presentation();
        state.begin(1);
        state.begin(2);
        check("svg stale pixel result", !state.decoded(1));
        check("svg current pixel result", state.decoded(2));
        state.expire();
        check("svg expired pixel result", !state.decoded(2));

        check("raster edge cap", ResourceRasterImageComponent.maximumPixel(8000, 1000) == 4096);
        check("raster no upscale", ResourceRasterImageComponent.maximumPixel(3000, 2000) == 3000);
        int rasterSquare = ResourceRasterImageComponent.maximumPixel(12000, 12000);
        check("raster square budget", rasterSquare > 0 && rasterSquare <= 4096
                && (long) rasterSquare * rasterSquare <= ResourceRasterImageComponent.MAX_PIXEL_COUNT);
        check("raster default budget", ResourceRasterImageComponent.maximumPixel(0, 0)
                == ResourceRasterImageComponent.MAX_PIXEL_SIZE);
        int[] rasterRotated = ResourceRasterImageComponent.displaySize(4000, 3000, 6);
        check("raster exif swap", rasterRotated[0] == 3000 && rasterRotated[1] == 4000);
        int[] rasterUpright = ResourceRasterImageComponent.displaySize(4000, 3000, 1);
        check("raster upright size", rasterUpright[0] == 4000 && rasterUpright[1] == 3000);
        int[] rasterUnknown = ResourceRasterImageComponent.displaySize(0, 0, 6);
        check("raster unknown bounds", rasterUnknown[0] == 0 && rasterUnknown[1] == 0);

    }

    // ------------------------------------------------------------------ helpers

    private interface Body { void run() throws Exception; }

    private static void check(String name, boolean condition) {
        if (condition) {
            passed += 1;
        } else {
            failures.add(name);
        }
    }

    private static void expectInvalid(String name, Body body) {
        expectCode(name, "invalid", body);
    }

    private static void expectFailure(String name, Body body) {
        try {
            body.run();
            check(name + " (no failure)", false);
        } catch (Exception expected) {
            check(name, true);
        }
    }

    private static void expectCode(String name, String code, Body body) {
        try {
            body.run();
            check(name + " (no failure)", false);
        } catch (ResourceFailure failure) {
            check(name + " [" + failure.code + "]", failure.code.equals(code));
        } catch (Exception other) {
            check(name + " (unexpected " + other.getClass().getSimpleName() + ": " + other.getMessage() + ")", false);
        }
    }

    /** Minimal authenticated transport: exact path -> fixed response, else 404. */
    private static final class FakeLease implements HostLease {
        private final Map<String, RawResponse> responses = new LinkedHashMap<>();
        private final Scope scope = new Scope("host", "1b4e28ba-2fa1-11d2-883f-0016d3cca427");
        private boolean current = true;

        void reset() { responses.clear(); current = true; }

        void raw(String path, int status, String mime, byte[] data) {
            responses.put(path, new RawResponse(status, mime, data));
        }

        @Override public Scope scope() { return scope; }

        @Override public boolean isCurrent() { return current; }

        @Override public void onRetire(Runnable cleanup) { }

        @Override public CompletableFuture<JsonResponse> json(String path, String method, Map<String, ?> body) {
            return CompletableFuture.completedFuture(new JsonResponse(404, null));
        }

        @Override public CompletableFuture<RawResponse> read(String path, int limit) {
            RawResponse response = responses.get(path);
            if (response == null) return CompletableFuture.completedFuture(new RawResponse(404, "text/plain", new byte[0]));
            return CompletableFuture.completedFuture(response);
        }

        @Override public CompletableFuture<Socket> openWebSocket(String path, SocketListener listener) {
            return CompletableFuture.completedFuture(null);
        }
    }
}
