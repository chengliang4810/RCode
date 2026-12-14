package com.jimuqu.gcode.nsh;

import java.net.URI;

public final class HtmlPreviewCheck {
    interface Operation { void run() throws ResourceFailure; }

    static void reject(Operation operation) {
        try {
            operation.run();
            throw new AssertionError("Unexpected preview access");
        } catch (ResourceFailure expected) {}
    }

    public static void main(String[] args) throws Exception {
        String file = "C:/work/docs/预览 +#.html";
        var scope = ResourceWebPreviewScope.html("C:/work", file);
        String encoded = "C%3A/work/docs/%E9%A2%84%E8%A7%88%20%2B%23.html";
        assert scope.entryPath.equals("/" + encoded);
        assert ResourceWebPreviewScope.statRoute(file).equals("/api/fs/stat?path=" + encoded.replace("/", "%2F"));
        String origin = ResourceWebPreviewScope.SCHEME + "://owner";
        URI entry = URI.create(origin + scope.entryPath);
        assert scope.route(entry.toString(), "owner").equals("/api/fs/serve/" + encoded);
        assert scope.route(entry.resolve("../assets/site.css?v=1").toString(), "owner")
                .equals("/api/fs/serve/C%3A/work/assets/site.css");
        assert scope.route(entry.resolve("logo.png").toString(), "owner")
                .equals("/api/fs/serve/C%3A/work/docs/logo.png");
        reject(() -> scope.route(entry.toString(), "another"));
        reject(() -> scope.route(entry.resolve("../../private.txt").toString(), "owner"));
        for (String path : new String[]{"/C%3A/work2/secret", "/D%3A/work/page", "/C%3A/work/%2e%2e/file",
                "/C%3A/work/%252e%252e/file", "/C%3A/work/%5csecret", "/C%3A/work/f?token=value", "//server/work/f"}) {
            reject(() -> scope.route(origin + path, "owner"));
        }
        for (String path : new String[]{"D:/work/index.html", "C:work/index.html", "C:/work/../index.html",
                "C:/work//index.html", "C:\\work\\index.html", "/C:/work/index.html", "C:/work/other.txt"}) {
            reject(() -> ResourceWebPreviewScope.html("C:/work", path));
        }
        var drive = ResourceWebPreviewScope.html("d:/", "d:/index.htm");
        assert drive.route(origin + drive.entryPath, "owner").equals("/api/fs/serve/d%3A/index.htm");
        reject(() -> drive.route(origin + "/e%3A/index.htm", "owner"));
        var unix = ResourceWebPreviewScope.html("/work", "/work/index.html");
        assert unix.route(origin + unix.entryPath, "owner").equals("/api/fs/serve/work/index.html");
        reject(() -> unix.route(origin + "/work2/index.html", "owner"));
        System.out.println("HTML_PREVIEW_OK");
    }
}
