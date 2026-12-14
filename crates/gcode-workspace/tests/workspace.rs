use gcode_workspace::{LineEnding, Search, SearchKind, Workspace};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};
struct Project {
    dir: PathBuf,
    w: Workspace,
}
impl Project {
    fn new() -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gcode 项目 {}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let w = Workspace::open(&dir).unwrap();
        Self { dir, w }
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.dir).unwrap()
    }
}
#[test]
fn save_retains_line_ending_and_bom_and_blocks_external_edits() {
    let p = Project::new();
    let file = Path::new("文档.txt");
    let first = p.w.save_as(file, "\u{feff}hello\r\nworld").unwrap();
    assert_eq!(first.line_ending, LineEnding::Crlf);
    assert!(first.bom);
    let second = p.w.save(file, "你好\nworld", &first.revision).unwrap();
    assert_eq!(
        fs::read_to_string(p.dir.join(file)).unwrap(),
        "\u{feff}你好\r\nworld"
    );
    let external = "external";
    fs::write(p.dir.join(file), external).unwrap();
    assert_eq!(
        p.w.save(file, "bad", &second.revision).unwrap_err().kind(),
        ErrorKind::WouldBlock
    );
    assert_eq!(p.w.read(file).unwrap().content, external);
    assert_eq!(
        p.w.save_as(file, "override").unwrap_err().kind(),
        ErrorKind::AlreadyExists
    );
    assert_eq!(p.w.read(file).unwrap().content, external);
}

#[test]
fn save_as_is_exclusive_even_when_callers_race() {
    let p = Project::new();
    let file = Path::new("copy.txt");
    let results = std::thread::scope(|s| {
        let a = s.spawn(|| p.w.save_as(file, "A"));
        let b = s.spawn(|| p.w.save_as(file, "B"));
        [a.join().unwrap(), b.join().unwrap()]
    });
    assert_eq!(results.iter().filter(|x| x.is_ok()).count(), 1);
    assert_eq!(fs::read_dir(&p.dir).unwrap().count(), 1);
    assert_eq!(
        p.w.read(file).unwrap().content,
        results.iter().flatten().next().unwrap().content
    );
}

#[test]
fn listing_and_search_are_paged_and_ignore_hidden_files() {
    let p = Project::new();
    p.w.mkdir(Path::new("src")).unwrap();
    p.w.save_as(Path::new(".gitignore"), "ignore.txt").unwrap();
    for path in ["ignore.txt", ".hidden", "src/a.rs", "b.rs"] {
        p.w.save_as(Path::new(path), "🦀你好 world\nWORLD").unwrap();
    }
    let first = p.w.list(Path::new("."), 0, 1, false, false).unwrap();
    assert_eq!(first.entries.len(), 1);
    assert_eq!(first.next_offset, Some(1));
    let second = p.w.list(Path::new("."), 1, 1, false, false).unwrap();
    assert!(second.next_offset.is_none());
    assert_ne!(first.entries[0].path, second.entries[0].path);
    assert_eq!(
        p.w.list(Path::new("."), 0, 10, true, true)
            .unwrap()
            .entries
            .len(),
        5
    );
    let stop = AtomicBool::new(false);
    let mut search = Search {
        kind: SearchKind::Content,
        query: "world".into(),
        case_sensitive: false,
        regex: false,
        offset: 0,
        limit: 2,
        include_hidden: false,
        include_ignored: false,
    };
    let page = p.w.search(&search, &stop).unwrap();
    assert_eq!(page.entries.len(), 2);
    assert_eq!(page.entries[0].column, Some(6));
    search.offset = page.next_offset.unwrap();
    let page2 = p.w.search(&search, &stop).unwrap();
    assert_eq!(page2.entries.len(), 2);
    assert!(page2.next_offset.is_none());
    assert_ne!(page.entries[0].path, page2.entries[0].path);
    search.offset = 0;
    search.kind = SearchKind::Path;
    search.regex = true;
    search.query = "^src/.+rs$".into();
    let names = p.w.search(&search, &stop).unwrap();
    assert_eq!(names.entries[0].path, Path::new("src/a.rs"));
    stop.store(true, Ordering::Release);
    assert_eq!(
        p.w.search(&search, &stop).unwrap_err().kind(),
        ErrorKind::Interrupted
    );
}

#[test]
fn rejects_outside_and_reads_binary_in_pages() {
    let p = Project::new();
    let outside = Project::new();
    let file = Path::new("notes");
    outside.w.save_as(file, "not shared").unwrap();
    assert!(p.w.read(&outside.dir.join(file)).is_err());
    assert!(p.w.list(Path::new(".."), 0, 1, true, true).is_err());
    assert!(p.w.save_as(&outside.dir.join("secret"), "bad").is_err());
    assert!(!outside.dir.join("secret").exists());
    fs::write(p.dir.join(file), [0xff, 0, 1, 2, 3]).unwrap();
    assert!(p.w.read(file).is_err());
    assert_eq!(p.w.read_range(file, 2, 2).unwrap(), [1, 2]);
    assert_eq!(p.w.read_range(file, 4, 20).unwrap(), [3]);
    assert!(p.w.read_range(file, 0, usize::MAX).is_err());
}

use gcode_workspace::native::Routes;
use serde_json::{json, Value};

#[test]
fn native_stat_distinguishes_directories_from_editor_files() {
    let p = Project::new();
    let routes = Routes::new(p.w.clone());
    let stop = AtomicBool::new(false);
    fs::create_dir(p.dir.join("src")).unwrap();
    let stat = routes
        .handle("GET", "/api/fs/stat?path=src", &Value::Null, &stop)
        .unwrap();
    assert_eq!(stat["isFile"], false);
    assert_eq!(stat["isDirectory"], true);
    assert!(routes
        .handle("GET", "/api/fs/read?path=src", &Value::Null, &stop)
        .is_err());
}

#[test]
fn native_stat_checks_utf8_across_the_probe_boundary_before_preview() {
    let p = Project::new();
    let routes = Routes::new(p.w.clone());
    let stop = AtomicBool::new(false);
    let path = p.dir.join("example.rs");
    let stat = || {
        routes
            .handle(
                "GET",
                "/api/fs/stat?path=example.rs&fingerprint=true",
                &Value::Null,
                &stop,
            )
            .unwrap()
    };
    for suffix in [&b"\xe6"[..], b"\xe6\xb1", b"\xe6\xb1a"] {
        let mut bytes = vec![b'a'; 8191];
        bytes.extend_from_slice(suffix);
        fs::write(&path, &bytes).unwrap();
        assert_eq!(stat()["isBinary"], true);
        assert!(p.w.read(&path).is_err());
    }
    let source = format!("{}汉字\n", "a".repeat(8191));
    fs::write(&path, &source).unwrap();
    let valid = stat();
    assert_eq!(valid["isBinary"], false);
    assert_eq!(valid["sha256"], p.w.read(&path).unwrap().revision);
    assert_eq!(
        routes
            .handle("GET", "/api/fs/read?path=example.rs", &Value::Null, &stop)
            .unwrap(),
        source
    );
}

#[test]
fn two_windows_sharing_routes_cannot_overwrite_a_newer_revision() {
    let p = Project::new();
    let routes = Routes::new(p.w.clone());
    let file = p.dir.join("main.ts");
    fs::write(&file, "\u{feff}let x = 0;\r\n").unwrap();
    let stop = AtomicBool::new(false);
    let read = || {
        routes
            .handle(
                "GET",
                "/api/fs/read?path=main.ts&revision=true",
                &Value::Null,
                &stop,
            )
            .unwrap()
    };
    let write = |revision: &Value, content: &str| {
        routes.handle(
            "POST",
            "/api/fs/write",
            &json!({
                "path":"main.ts", "revision":revision, "content":content
            }),
            &stop,
        )
    };
    let first = read();
    let other = read();
    assert_eq!(first["content"], "let x = 0;\r\n");
    assert_eq!(first["bom"], true);
    let saved = write(&other["revision"], "let x = 1;\n").unwrap();
    assert_eq!(read()["revision"], saved["revision"]);
    assert!(write(&first["revision"], "discarded").is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "\u{feff}let x = 1;\r\n");
    let next = write(&saved["revision"], "let x = 2;\n").unwrap();
    fs::write(&file, "external").unwrap();
    assert_eq!(read()["content"], "external");
    assert!(read().get("bom").is_none());
    assert!(write(&next["revision"], "stale").is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "external");
}

#[test]
fn editor_mixed_lines_and_bom_match_saved_copy_bytes() {
    let p = Project::new();
    let routes = Routes::new(p.w.clone());
    let file = p.dir.join("mixed.txt");
    let copy = p.dir.join("copy.txt");
    let stop = AtomicBool::new(false);
    let source = "\u{feff}a\r\nb\nc\rd";
    fs::write(&file, source).unwrap();
    let read = || {
        routes
            .handle(
                "GET",
                "/api/fs/read?path=mixed.txt&revision=true",
                &Value::Null,
                &stop,
            )
            .unwrap()
    };
    let original = read();
    assert_eq!(original["content"], "a\r\nb\nc\rd");
    assert_eq!(original["bom"], true);
    let encoded = "a\r\nadded\r\nb\nc\rd";
    let expected = "\u{feff}a\r\nadded\r\nb\nc\rd";
    routes
        .handle(
            "POST",
            "/api/fs/write",
            &json!({"path":copy,"content":expected,"createOnly":true}),
            &stop,
        )
        .unwrap();
    assert_eq!(fs::read(&file).unwrap(), source.as_bytes());
    assert_eq!(fs::read(&copy).unwrap(), expected.as_bytes());
    let saved = routes
        .handle(
            "POST",
            "/api/fs/write",
            &json!({"path":file,"content":encoded,"revision":original["revision"]}),
            &stop,
        )
        .unwrap();
    assert_eq!(fs::read(&file).unwrap(), expected.as_bytes());
    let reopened = read();
    assert_eq!(reopened["revision"], saved["revision"]);
    assert_eq!(reopened["content"], encoded);
    assert_eq!(reopened["bom"], true);
}

#[test]
fn editor_revision_conflicts_cover_deleted_and_unreadable_replacements() {
    let p = Project::new();
    let outside = Project::new();
    let file = p.dir.join("draft.txt");
    fs::write(&file, "original").unwrap();
    let version = p.w.read(&file).unwrap().revision;
    let routes = Routes::new(p.w.clone());
    let stop = AtomicBool::new(false);
    let save = |path: &Path, revision: &str| {
        routes.handle(
            "POST",
            "/api/fs/write",
            &json!({"path":path,"content":"draft","revision":revision}),
            &stop,
        )
    };
    fs::remove_file(&file).unwrap();
    for invalid in ["", "missing", "bad", &"0".repeat(63), &"z".repeat(64)] {
        assert_eq!(
            save(&file, invalid).unwrap_err().kind(),
            ErrorKind::InvalidInput
        );
    }
    let stale = || {
        assert_eq!(
            save(&file, &version).unwrap_err().kind(),
            ErrorKind::WouldBlock
        );
    };
    stale();
    assert_eq!(
        p.w.save(&file, "draft", &version).unwrap_err().kind(),
        ErrorKind::NotFound
    );
    assert!(!file.exists());
    fs::create_dir(&file).unwrap();
    stale();
    fs::remove_dir(&file).unwrap();
    for replacement in [
        b"x\0y".to_vec(),
        vec![0xff],
        vec![b'A'; 8 * 1024 * 1024 + 1],
    ] {
        fs::write(&file, &replacement).unwrap();
        stale();
        assert_eq!(
            p.w.save(&file, "draft", &version).unwrap_err().kind(),
            ErrorKind::InvalidInput
        );
        assert_eq!(fs::read(&file).unwrap(), replacement);
    }
    let other = outside.dir.join("other.txt");
    fs::write(&other, "original").unwrap();
    assert_eq!(
        save(&other, &version).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
    assert_eq!(fs::read_to_string(other).unwrap(), "original");
    fs::remove_file(&file).unwrap();
    let created = routes
        .handle(
            "POST",
            "/api/fs/write",
            &json!({"path":file,"content":"new","createOnly":true}),
            &stop,
        )
        .unwrap();
    assert_eq!(created["success"], true);
    assert_eq!(fs::read_to_string(&file).unwrap(), "new");
}

#[cfg(unix)]
#[test]
fn editor_does_not_follow_a_replacement_link_with_identical_content() {
    let p = Project::new();
    let file = p.dir.join("draft.txt");
    let other = p.dir.join("other.txt");
    fs::write(&file, "same").unwrap();
    let revision = p.w.read(&file).unwrap().revision;
    fs::rename(&file, &other).unwrap();
    std::os::unix::fs::symlink(&other, &file).unwrap();
    let error = Routes::new(p.w.clone())
        .handle(
            "POST",
            "/api/fs/write",
            &json!({"path":file,"revision":revision,"content":"unsaved"}),
            &AtomicBool::new(false),
        )
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::WouldBlock);
    assert!(file.is_symlink());
    assert_eq!(fs::read_to_string(other).unwrap(), "same");
}

#[test]
fn native_file_routes_preserve_a_revision_per_editor() {
    let p = Project::new();
    let a = Routes::new(Workspace::open(&p.dir).unwrap());
    let b = Routes::new(Workspace::open(&p.dir).unwrap());
    let stop = AtomicBool::new(false);
    let get = |route: &str| a.handle("GET", route, &Value::Null, &stop).unwrap();
    let path = "src/文件 a.txt";
    a.handle("POST", "/api/fs/mkdir", &json!({"path":"src"}), &stop)
        .unwrap();
    a.handle(
        "POST",
        "/api/fs/write",
        &json!({"path":path,"content":"hello","createOnly":true}),
        &stop,
    )
    .unwrap();
    let listing = get("/api/fs/list?path=src");
    assert_eq!(listing["entries"][0]["isFile"], true);
    assert_eq!(listing["entries"][0]["name"], "文件 a.txt");
    let full = listing["entries"][0]["path"].as_str().unwrap();
    assert!(Path::new(full).is_absolute());
    assert_eq!(
        Path::new(full).canonicalize().unwrap(),
        p.dir.join(path).canonicalize().unwrap()
    );
    let encoded = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("path", full)
        .finish();
    let stat = get(&format!("/api/fs/stat?{encoded}&fingerprint=true"));
    assert_eq!(stat["isBinary"], false);
    assert_eq!(stat["size"], 5);
    assert_eq!(
        stat["sha256"],
        "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
    );
    let read = format!("/api/fs/read?{encoded}");
    assert_eq!(
        b.handle("GET", &read, &Value::Null, &stop).unwrap(),
        "hello"
    );
    assert_eq!(get(&read), "hello");
    let version = get(&format!("{read}&revision=true"))["revision"].clone();
    for body in [
        json!({"path":full,"content":"","createOnly":true}),
        json!({"path":full,"content":""}),
        json!({"path":full,"content":"","createOnly":true,"revision":version}),
        json!({"path":full,"content":"","createOnly":"false","revision":version}),
    ] {
        assert!(a.handle("POST", "/api/fs/write", &body, &stop).is_err());
        assert_eq!(fs::read_to_string(full).unwrap(), "hello");
    }
    let saved = a
        .handle(
            "POST",
            "/api/fs/write",
            &json!({"path":full,"content":"updated","revision":version}),
            &stop,
        )
        .unwrap();
    assert_eq!(saved["success"], true);
    assert!(b
        .handle(
            "POST",
            "/api/fs/write",
            &json!({"path":full,"content":"old","revision":version}),
            &stop
        )
        .is_err());
    assert_eq!(get(&read), "updated");
    assert_eq!(
        get("/api/fs/stat?path=missing&optional=true")["exists"],
        false
    );
    assert!(a
        .handle("GET", "/api/fs/read?path=missing", &Value::Null, &stop)
        .is_err());
}

#[test]
fn native_routes_support_reference_search_and_project_boundaries() {
    let p = Project::new();
    p.w.mkdir(Path::new("src")).unwrap();
    p.w.save_as(Path::new("src/test.rs"), "a\nb test").unwrap();
    let api = Routes::new(p.w.clone());
    let stop = AtomicBool::new(false);
    let get = |route: &str| api.handle("GET", route, &Value::Null, &stop);
    let dir = get("/api/fs/find?location%5Bdirectory%5D=.&type=directory&query=&limit=40").unwrap();
    assert_eq!(dir["data"][0], json!({"path":"src","type":"directory"}));
    let files = get("/api/fs/find?directory=src&type=file&query=tesT&limit=150").unwrap();
    assert_eq!(files["files"][0]["relativePath"], "test.rs");
    assert_eq!(files["data"][0]["path"], "test.rs");
    let hit = get("/api/fs/find?content=true&query=test").unwrap();
    assert_eq!(hit["matches"][0]["path"], "src/test.rs");
    assert_eq!(hit["matches"][0]["line"], 2);
    assert_eq!(hit["matches"][0]["column"], 3);
    assert!(get("/api/fs/find?directory=..&query=test").is_err());
    assert!(get("/api/fs/list?path=%2e%2e").is_err());
    assert!(api
        .handle(
            "POST",
            "/api/fs/write",
            &json!({"path":"src/test.rs","content":""}),
            &stop
        )
        .is_err());
}
