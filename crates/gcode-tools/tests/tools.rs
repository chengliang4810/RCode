use gcode_tools::{definitions, execute};
use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    time::{Duration, Instant},
};

struct Project(PathBuf);
impl Project {
    fn open() -> Self {
        static ID: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "gcode 工具 {}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
    fn run(&self, name: &str, args: Value) -> Result<Value, String> {
        execute(&self.0, name, &args, &AtomicBool::new(false))
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn schema_and_invalid_inputs() {
    let p = Project::open();
    let tools = definitions();
    let names = tools
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        ["read", "write", "edit", "bash", "grep", "find", "ls"]
    );
    for tool in &tools {
        for parameter in tool["parameters"]["properties"]
            .as_object()
            .unwrap()
            .values()
        {
            assert!(parameter["description"]
                .as_str()
                .is_some_and(|s| !s.is_empty()));
        }
    }
    let edits = &tools[2]["parameters"]["properties"]["edits"]["items"]["properties"];
    for key in ["oldText", "newText"] {
        assert!(edits[key]["description"]
            .as_str()
            .is_some_and(|s| !s.is_empty()));
    }
    assert_eq!(tools[0]["description"], gcode_tools::read_description(true));
    assert!(!gcode_tools::read_description(false).contains("JPEG"));
    let shell = tools[3]["description"].as_str().unwrap();
    assert!(shell.contains(if cfg!(windows) { "PowerShell" } else { "Bash" }));
    assert!(shell.contains("last 2000 lines or 50 KiB"));
    for (name, args) in [
        ("unknown", json!({})),
        ("ls", json!({"limit":-1})),
        ("read", json!({"path":".","offset":0})),
        ("write", json!({"path":"file","content":"x","unknown":true})),
        ("bash", json!({"command":"echo test","timeout":0})),
    ] {
        assert!(p.run(name, args).is_err());
    }
    assert!(!p.0.join("file").exists());
}
#[test]
fn edit_matches_original_atomically_and_preserves_crlf() {
    let p = Project::open();
    let path = "src/a.txt";
    let original = "\u{feff}alpha\r\nbeta\r\nabcabc\r\n";
    p.run("write", json!({"path":path,"content":original}))
        .unwrap();
    for old in ["abc", "missing", "pha"] {
        assert!(p.run("edit",json!({"path":path,"edits":[{"oldText":"alpha","newText":"X"},{"oldText":old,"newText":"Y"}]})).is_err());
        assert_eq!(fs::read_to_string(p.0.join(path)).unwrap(), original);
    }
    p.run("edit",json!({"path":path,"edits":[{"oldText":"alpha","newText":"beta"},{"oldText":"beta","newText":"x\ny"}]})).unwrap();
    assert_eq!(
        fs::read_to_string(p.0.join(path)).unwrap(),
        "\u{feff}beta\r\nx\r\ny\r\nabcabc\r\n"
    );
    let result = p
        .run("read", json!({"path":path,"offset":2,"limit":2}))
        .unwrap();
    assert_eq!(
        result["text"],
        "x\r\ny\r\n\n[2 more lines in file. Use offset=4 to continue.]"
    );
}

#[test]
fn read_counts_selected_lines_and_returns_a_safe_continuation() {
    let p = Project::open();
    let path = p.0.join("a");
    let read = |offset: usize, limit: usize| {
        p.run("read", json!({"path":"a","offset":offset,"limit":limit}))
    };
    fs::write(&path, "a\nb\n").unwrap();
    assert_eq!(read(3, 1).unwrap()["text"], "");
    assert!(read(4, 1)
        .unwrap_err()
        .contains("Offset 4 is beyond end of file (3 lines total)"));
    fs::write(&path, "x\n".repeat(2001)).unwrap();
    let result = read(1, 3000).unwrap();
    assert_eq!(result["details"]["truncation"]["truncatedBy"], "lines");
    assert_eq!(result["details"]["truncation"]["outputLines"], 2000);
    assert!(result["text"]
        .as_str()
        .unwrap()
        .ends_with("[Showing lines 1-2000 of 2002. Use offset=2001 to continue.]"));
    assert_eq!(read(2001, 2).unwrap()["text"], "x\n");
    let full = "a".repeat(51200);
    fs::write(&path, format!("{full}\n")).unwrap();
    let boundary = read(1, 2).unwrap();
    assert_eq!(boundary["details"]["truncation"]["truncatedBy"], "lines");
    assert_eq!(boundary["details"]["truncation"]["outputBytes"], 51200);
    assert_eq!(
        boundary["text"],
        format!("{full}\n\n[Showing lines 1-1 of 2. Use offset=2 to continue.]")
    );
    fs::write(&path, format!("{full}\nsecond\n{full}b\nlast")).unwrap();
    assert_eq!(
        read(1, 1).unwrap()["text"],
        format!("{full}\n\n[3 more lines in file. Use offset=2 to continue.]")
    );
    let truncated = read(1, 2).unwrap();
    assert_eq!(truncated["details"]["truncation"]["outputBytes"], 51200);
    assert!(truncated["text"]
        .as_str()
        .unwrap()
        .ends_with("[Showing lines 1-1 of 4 (50.0KB limit). Use offset=2 to continue.]"));
    let large = read(3, 1).unwrap();
    assert_eq!(
        large["details"]["truncation"]["firstLineExceedsLimit"],
        true
    );
    assert_eq!(large["details"]["truncation"]["totalBytes"], 51201);
    assert!(large["text"]
        .as_str()
        .unwrap()
        .starts_with("[Line 3 is 50.0KB, exceeds 50.0KB limit."));
    assert_eq!(read(4, 1).unwrap()["text"], "last");
}

#[test]
fn fuzzy_edits_require_unique_original_and_folded_spans() {
    let p = Project::open();
    let path = p.0.join("a");
    let edit = |edits: Value| p.run("edit", json!({"path":"a","edits":edits}));
    fs::write(&path, "前文“原样”  \r\n‘A’—Ｂ\u{a0}C  \r\nnext\r\n尾部  ").unwrap();
    let result = edit(json!([{"oldText":"'A'-B C\nnext","newText":"new\nline"}])).unwrap();
    assert_eq!(
        result["details"]["edits"][0]["oldText"],
        "‘A’—Ｂ\u{a0}C  \r\nnext"
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "前文“原样”  \r\nnew\r\nline\r\n尾部  "
    );
    fs::write(&path, "“old” \"old\"").unwrap();
    assert!(edit(json!([{"oldText":"\"old\"","newText":"done"}])).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "“old” \"old\"");
    fs::write(&path, "before\r\n“old”\r\n").unwrap();
    edit(json!([{"oldText":"\n\"old\"","newText":"\nnew"}])).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "before\r\nnew\r\n");
    for (original, edits) in [
        (
            "abc “old” „old‟",
            json!([{"oldText":"abc","newText":"def"},{"oldText":"\"old\"","newText":"bad"}]),
        ),
        (
            "a—b",
            json!([{"oldText":"a-","newText":"bad"},{"oldText":"—b","newText":"bad"}]),
        ),
        ("–––", json!([{"oldText":"--","newText":"bad"}])),
        ("“old”", json!([{"oldText":"\"old\"","newText":"“old”"}])),
    ] {
        fs::write(&path, original).unwrap();
        assert!(edit(edits).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }
}

#[test]
fn latin_ligatures_match_only_whole_unique_original_spans() {
    let p = Project::open();
    let path = p.0.join("a");
    let edit = |edits: Value| p.run("edit", json!({"path":"a","edits":edits}));
    let source = "前ﬂ“邻”  \r\nﬀﬁﬂﬃﬄﬅﬆ\r\nﬁle 和 ﬃ  \r\n";
    fs::write(&path, source).unwrap();
    let result = edit(json!([{"oldText":"fffiflffifflstst\nfile","newText":"新\n行"}])).unwrap();
    assert_eq!(result["details"]["edits"][0]["oldText"], "ﬀﬁﬂﬃﬄﬅﬆ\r\nﬁle");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "前ﬂ“邻”  \r\n新\r\n行 和 ﬃ  \r\n"
    );
    fs::write(&path, "ﬁle file").unwrap();
    assert!(edit(json!([{"oldText":"file","newText":"ok"}])).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "ﬁle file");
    fs::write(&path, "file").unwrap();
    edit(json!([{"oldText":"ﬁle","newText":"ok"}])).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "ok");
    for (original, pattern) in [
        ("ﬁle", "f"),
        ("ﬁle", "ile"),
        ("aﬃ", "aff"),
        ("ﬃ", "fi"),
        ("ﬀﬀ", "fff"),
        ("ﬁle\r\nﬁle", "file"),
        ("ﬅ ﬆ", "st"),
    ] {
        fs::write(&path, original).unwrap();
        assert!(edit(json!([{"oldText":pattern,"newText":"bad"}])).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }
    fs::write(&path, "ﬁle").unwrap();
    assert!(edit(json!([
        {"oldText":"fil","newText":"bad"},
        {"oldText":"le","newText":"bad"}
    ]))
    .is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "ﬁle");
}

#[test]
fn local_file_urls_round_trip_and_reject_remote_or_ambiguous_paths() {
    let p = Project::open();
    let folder = p.0.to_str().unwrap().replace('\\', "/").replace(' ', "%20");
    let url = format!(
        "file:///{}/a%20%23%2520.txt",
        folder.trim_start_matches('/')
    );
    p.run("write", json!({"path":url,"content":"test"}))
        .unwrap();
    assert_eq!(p.run("read", json!({"path":url})).unwrap()["text"], "test");
    p.run("edit",json!({"path":url.replace("file:///","file://localhost/"),"edits":[{"oldText":"test","newText":"done"}]})).unwrap();
    assert_eq!(fs::read_to_string(p.0.join("a #%20.txt")).unwrap(), "done");
    assert_eq!(
        p.run("read", json!({"path":url.replace("/a%20","/a%E2%80%AF")}))
            .unwrap()["text"],
        "done"
    );
    fs::write(p.0.join("a\u{202f}#%20.txt"), "exact").unwrap();
    assert_eq!(
        p.run("read", json!({"path":url.replace("/a%20","/a%E2%80%AF")}))
            .unwrap()["text"],
        "exact"
    );
    let directory = url.rsplit_once('/').unwrap().0;
    for (tool, args) in [
        ("ls", json!({"path":directory})),
        ("find", json!({"path":directory,"pattern":"*.txt"})),
        ("grep", json!({"path":directory,"pattern":"done"})),
    ] {
        assert!(p.run(tool, args).unwrap()["text"]
            .as_str()
            .unwrap()
            .contains("a #%20.txt"));
    }
    for path in [
        "file://host/share/a",
        "file:////host/share/a",
        "file:///a%2Fb",
        "file:///a%5Cb",
        "file:///a%ZZ",
        "file:///a%00",
        "file:///a?query",
        "file:///a#fragment",
    ] {
        assert!(p
            .run("read", json!({"path":path}))
            .unwrap_err()
            .contains("file URL"));
    }
}

#[test]
fn mixed_endings_preserve_original_boundaries_and_reject_ambiguous_spans() {
    let p = Project::open();
    let path = p.0.join("mixed");
    let edit = |edits: Value| p.run("edit", json!({"path":"mixed","edits":edits}));
    fs::write(&path, "aaa\r\nbbb\nccc").unwrap();
    let output = edit(json!([{"oldText":"bbb\nccc","newText":"x\ny"}])).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "aaa\r\nx\ny");
    assert_eq!(
        output["details"]["edits"][0],
        json!({"line":2,"oldText":"bbb\nccc","newText":"x\ny"})
    );
    fs::write(&path, "\u{feff}头\r\n甲\r\n乙\n丙\n“丁”\r\n尾部\n").unwrap();
    edit(json!([
        {"oldText":"丙\n\"丁\"","newText":"3\r\n4"},
        {"oldText":"甲\n乙","newText":"1\n2"}
    ]))
    .unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "\u{feff}头\r\n1\r\n2\n3\n4\r\n尾部\n"
    );
    fs::write(&path, "a\r\nb\nc\r\nend").unwrap();
    edit(json!([{"oldText":"a\nb\nc","newText":"x\ny\nz"}])).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "x\r\ny\r\nz\r\nend");
    for (src, edits) in [
        ("a\r\nb\na\nb", json!([{"oldText":"a\nb","newText":"x"}])),
        (
            "“a”\r\nb\n“a”\nb",
            json!([{"oldText":"\"a\"\nb","newText":"x"}]),
        ),
        (
            "a\r\nb\nc",
            json!([{"oldText":"a\nb","newText":"x"},{"oldText":"b\nc","newText":"y"}]),
        ),
    ] {
        fs::write(&path, src).unwrap();
        assert!(edit(edits).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), src);
    }
}

#[test]
fn concurrent_edits_are_serialized() {
    let p = Project::open();
    fs::write(p.0.join("a"), "first second").unwrap();
    std::thread::scope(|s| {
        for old in ["first", "second"] {
            let p = &p;
            s.spawn(move || {
                p.run(
                    "edit",
                    json!({"path":"a","edits":[{"oldText":old,"newText":"done"}]}),
                )
                .unwrap()
            });
        }
    });
    assert_eq!(fs::read_to_string(p.0.join("a")).unwrap(), "done done");
}

#[test]
fn searches_respect_ignore_rules_and_report_context() {
    let p = Project::open();
    fs::write(p.0.join(".gitignore"), "ignored/").unwrap();
    for dir in ["src", "ignored"] {
        p.run(
            "write",
            json!({"path":format!("{dir}/model.rs"),"content":"before\nGCode.Foo\nafter"}),
        )
        .unwrap();
    }
    let found = p.run("find", json!({"pattern":"*.rs"})).unwrap();
    assert_eq!(found["text"], "src/model.rs");
    let matched = p
        .run(
            "grep",
            json!({"pattern":"gcode.","glob":"*.rs","literal":true,"ignoreCase":true,"context":1}),
        )
        .unwrap();
    assert_eq!(
        matched["text"],
        "src/model.rs-1- before\nsrc/model.rs:2: GCode.Foo\nsrc/model.rs-3- after"
    );
    assert_eq!(
        p.run("ls", json!({"limit":2})).unwrap()["details"]["truncated"],
        true
    );
    assert!(p.run("grep", json!({"pattern":"["})).is_err());
}

#[test]
fn read_detects_image_bytes_and_resizes() {
    use base64::{engine::general_purpose::STANDARD, Engine};

    let p = Project::open();
    let img = image::RgbaImage::new(4096, 10);
    img.save_with_format(p.0.join("file"), image::ImageFormat::Png)
        .unwrap();
    let output = p.run("read", json!({"path":"file"})).unwrap();
    assert_eq!(output["image"]["mimeType"], "image/png");
    assert_eq!(output["details"]["sentWidth"], 2048);
    assert_eq!(output["details"]["scaleX"], 2.0);
    let data = STANDARD.encode(fs::read(p.0.join("file")).unwrap());
    assert_eq!(gcode_tools::inline_image(&data).unwrap(), output);
    let bytes = STANDARD
        .decode(output["image"]["data"].as_str().unwrap())
        .unwrap();
    let decoded = image::load_from_memory(&bytes).unwrap();
    assert_eq!(decoded.width(), 2048);
    assert_eq!(decoded.to_rgba8().get_pixel(0, 0).0[3], 0);
    for invalid in ["", "!!!!", "YWJj", "iVBORw0KGgo="] {
        assert!(gcode_tools::inline_image(invalid).is_err());
    }
}

#[test]
fn compressed_inline_picture_fits_the_encoded_byte_budget() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let mut seed = 1_u32;
    let img = image::RgbaImage::from_fn(1024, 1024, |_, _| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        image::Rgba(seed.to_le_bytes())
    });
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let data = STANDARD.encode(png.into_inner());
    assert!(data.len() > 4 << 20);
    let result = gcode_tools::inline_image(&data).unwrap();
    let encoded = result["image"]["data"].as_str().unwrap();
    assert!(encoded.len() <= 4 << 20);
    let resized = image::load_from_memory(&STANDARD.decode(encoded).unwrap()).unwrap();
    assert!(resized.width() < 1024 && resized.color().has_alpha());
}

#[test]
fn command_runs_with_unicode_and_reports_exit() {
    let p = Project::open();
    let result = p.run("bash", json!({"command":"echo 中文"})).unwrap();
    assert_eq!(result["text"].as_str().unwrap().trim(), "中文");
    let error = p.run("bash", json!({"command":"exit 17"})).unwrap_err();
    assert!(error.contains("17") || error.contains("0x11"), "{error}");
}

#[test]
fn command_cancellation_and_timeout() {
    let p = Project::open();
    let command = if cfg!(windows) {
        "Start-Sleep 30"
    } else {
        "sleep 30"
    };
    let start = Instant::now();
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(Duration::from_millis(300));
            stop.store(true, Ordering::Release)
        });
        assert!(execute(&p.0, "bash", &json!({"command":command}), &stop)
            .unwrap_err()
            .contains("cancelled"));
    });
    assert!(p
        .run("bash", json!({"command":command,"timeout":0.3}))
        .unwrap_err()
        .contains("timed out"));
    assert!(start.elapsed() < Duration::from_secs(15));
}

#[test]
fn streamed_command_keeps_complete_log_for_truncated_output() {
    let p = Project::open();
    let command = if cfg!(windows) {
        "'abc' * 20000"
    } else {
        "printf 'abc%.0s' {1..20000}"
    };
    let mut chunks = Vec::new();
    let result = gcode_tools::execute_with_output(
        &p.0,
        "bash",
        &json!({"command":command}),
        &AtomicBool::new(false),
        |bytes| chunks.extend_from_slice(bytes),
    )
    .unwrap();
    let log = result["details"]["fullOutputPath"].as_str().unwrap();
    assert_eq!(fs::read(log).unwrap(), chunks);
    fs::remove_file(log).unwrap();
    assert!(chunks.len() >= 60000);
    assert!(result["text"].as_str().unwrap().len() < 53000);
}

#[test]
fn unicode_command_tail_preserves_complete_characters_and_blank_lines() {
    let p = Project::open();
    let input = p.0.join("中文 记录.txt");
    let command = if cfg!(windows) {
        "[Console]::Write([IO.File]::ReadAllText((Resolve-Path -LiteralPath '中文 记录.txt').Path))"
    } else {
        "cat '中文 记录.txt'"
    };
    for (raw, expected) in [
        ("语".repeat(20_000), "语".repeat(51_200 / 3)),
        (format!("🚀{}", "a".repeat(51_199)), "a".repeat(51_199)),
        (format!("头{}", "\n".repeat(2_001)), "\n".repeat(1_999)),
        ("\n".repeat(2_000), "\n".repeat(2_000)),
        (format!("{}\n", "x".repeat(51_200)), "x".repeat(51_200)),
        (
            format!("{}\n\n", "界".repeat(20_000)),
            format!("{}\n", "界".repeat(17_066)),
        ),
        (
            format!("前言\n{}\n末行\n", "长".repeat(19_000)),
            "末行".to_owned(),
        ),
        (
            format!("{}\n末行\n", "长".repeat(100_000)),
            "末行\n".to_owned(),
        ),
        (
            "甲\r\n".repeat(2_001),
            format!("{}甲\r", "甲\r\n".repeat(1_999)),
        ),
    ] {
        fs::write(&input, &raw).unwrap();
        let result = p.run("bash", json!({"command":command})).unwrap();
        assert_eq!(result["details"]["truncated"], raw != expected);
        let text = result["text"].as_str().unwrap();
        if raw == expected {
            assert_eq!(text, expected);
            assert!(result["details"]["fullOutputPath"].is_null());
        } else {
            let path = result["details"]["fullOutputPath"].as_str().unwrap();
            assert_eq!(text, format!("{expected}\n[Full output: {path}]"));
            assert_eq!(fs::read_to_string(path).unwrap(), raw);
            fs::remove_file(path).unwrap();
        }
    }
}

#[test]
fn background_tail_keeps_explicit_byte_limit_and_full_stream() {
    let p = Project::open();
    let raw = format!("{}\n末行\n", "甲".repeat(20_000));
    fs::write(p.0.join("tail.txt"), &raw).unwrap();
    let command = if cfg!(windows) {
        "[Console]::Write([IO.File]::ReadAllText((Resolve-Path 'tail.txt').Path))"
    } else {
        "cat tail.txt"
    };
    let mut stream = Vec::new();
    let result = gcode_tools::execute_managed_shell(
        &p.0.join("managed.log"),
        &p.0,
        &json!({"command":command}),
        &AtomicBool::new(false),
        |bytes| stream.extend_from_slice(bytes),
        || Some(9),
    )
    .unwrap();
    assert_eq!(stream, raw.as_bytes());
    assert_eq!(result["text"], "\n末行\n");
    assert_eq!(result["details"]["truncated"], true);
    let path = result["details"]["fullOutputPath"].as_str().unwrap();
    assert_eq!(fs::read(path).unwrap(), stream);
    fs::remove_file(path).unwrap();
}

fn tracked(
    turn: &gcode_tools::TurnChanges,
    p: &Project,
    name: &str,
    args: Value,
) -> Result<Value, String> {
    turn.execute(&p.0, name, &args, &AtomicBool::new(false), |_| {})
}

#[test]
fn failed_publish_preserves_both_conflicting_destination_and_unowned_files() -> std::io::Result<()>
{
    use gcode_tools::StagedFile;
    use std::io::{ErrorKind, Write};
    let p = Project::open();
    let dir = p.0.canonicalize()?;
    let temp = dir.join("stage.tmp");
    let dest = dir.join("target");
    let mut staged = StagedFile::create(&temp)?;
    staged.file().write_all(b"partial")?;
    assert!(StagedFile::create(&temp).is_err());
    assert_eq!(fs::read(&temp)?, b"partial");
    fs::write(&dest, b"external")?;
    let error = staged.publish_new(&dest, |_| Ok(())).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    assert!(!temp.exists());
    assert_eq!(fs::read(&dest)?, b"external");
    let mut cancelled = StagedFile::create(&temp)?;
    cancelled.file().write_all(b"cancel")?;
    #[cfg(windows)]
    {
        assert!(fs::write(&temp, b"other").is_err());
        assert!(fs::rename(&temp, dir.join("outside")).is_err());
        assert!(fs::remove_file(&temp).is_err());
        drop(cancelled);
        assert!(!temp.exists());
    }
    #[cfg(unix)]
    {
        fs::rename(&temp, dir.join("outside"))?;
        fs::write(&temp, b"other")?;
        drop(cancelled);
        assert_eq!(fs::read(&temp)?, b"other");
    }
    Ok(())
}

#[cfg(windows)]
#[test]
fn transient_snapshot_reader_releases_before_publish_and_external_edit_wins() -> std::io::Result<()>
{
    use std::os::windows::fs::OpenOptionsExt;
    let p = Project::open();
    let root = p.0.join("snapshot");
    let turn = gcode_tools::TurnChanges::open(&root, "reader")?;
    let dir = root.join("turn-reader-changes");
    let dest = p.0.join("a");
    tracked(&turn, &p, "write", json!({"path":"a","content":"one"})).unwrap();
    for (text, external) in [("two", false), ("three", true)] {
        let reader = fs::OpenOptions::new()
            .read(true)
            .share_mode(3)
            .open(dir.join("changes.json"))?;
        let result = std::thread::scope(|scope| {
            let writer =
                scope.spawn(|| tracked(&turn, &p, "write", json!({"path":"a","content":text})));
            let start = Instant::now();
            while !fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .any(|entry| entry.file_name().to_string_lossy().starts_with(".gcode-"))
            {
                assert!(!writer.is_finished() && start.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(1));
            }
            std::thread::sleep(Duration::from_millis(20));
            if external {
                fs::write(&dest, "external").unwrap();
            }
            drop(reader);
            writer.join().unwrap()
        });
        if external {
            assert!(result
                .unwrap_err()
                .contains("file changed outside this turn"));
            assert!(turn.undo().is_err());
            assert_eq!(fs::read(&dest)?, b"external");
        } else {
            result.unwrap();
            assert_eq!(fs::read(&dest)?, b"two");
        }
    }
    Ok(())
}

#[cfg(windows)]
#[test]
fn persistent_snapshot_reader_preserves_previous_record_and_work_files() -> std::io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let p = Project::open();
    let root = p.0.join("snapshot");
    let turn = gcode_tools::TurnChanges::open(&root, "reader")?;
    let dir = root.join("turn-reader-changes");
    let record = dir.join("changes.json");
    tracked(&turn, &p, "write", json!({"path":"a","content":"one"})).unwrap();
    let before = fs::read(&record)?;
    let reader = fs::OpenOptions::new()
        .read(true)
        .share_mode(3)
        .open(&record)?;
    let error = tracked(&turn, &p, "write", json!({"path":"b","content":"two"})).unwrap_err();
    assert!(
        error.contains("snapshot writing: replace changes.json"),
        "{error}"
    );
    drop(reader);
    assert_eq!(fs::read(&record)?, before);
    assert_eq!(fs::read(p.0.join("a"))?, b"one");
    assert!(!p.0.join("b").exists());
    assert_eq!(turn.undo()?.len(), 1);
    assert!(!p.0.join("a").exists());
    Ok(())
}

#[cfg(windows)]
#[test]
fn concurrent_writer_blocks_removal_and_rolls_back_prior_restores() -> std::io::Result<()> {
    let p = Project::open();
    let turn = gcode_tools::TurnChanges::open(&p.0.join("snapshot"), "undo")?;
    let a = p.0.join("a");
    let b = p.0.join("b");
    fs::write(&a, b"original")?;
    for path in ["a", "b"] {
        tracked(
            &turn,
            &p,
            "write",
            json!({"path":path,"content":"generated"}),
        )
        .unwrap();
    }
    let external = fs::OpenOptions::new().write(true).open(&b)?;
    assert!(turn.undo().is_err());
    assert_eq!(fs::read(&a)?, b"generated");
    assert_eq!(fs::read(&b)?, b"generated");
    drop(external);
    assert_eq!(turn.undo()?.len(), 2);
    assert_eq!(fs::read(&a)?, b"original");
    assert!(!b.exists());
    Ok(())
}

#[test]
fn undo_persists_and_only_restores_the_requested_turn() {
    let p = Project::open();
    let root = p.0.join("snapshot");
    let first = gcode_tools::TurnChanges::open(&root, "first").unwrap();
    tracked(&first, &p, "write", json!({"path":"a","content":"first"})).unwrap();
    let second = gcode_tools::TurnChanges::open(&root, "second").unwrap();
    tracked(
        &second,
        &p,
        "edit",
        json!({"path":"a","edits":[{"oldText":"first","newText":"second"}]}),
    )
    .unwrap();
    tracked(&second, &p, "write", json!({"path":"b","content":"new"})).unwrap();
    tracked(&second, &p, "write", json!({"path":"a","content":"third"})).unwrap();
    assert_eq!(second.paths().unwrap().len(), 2);
    assert!(first.undo().is_err());
    drop(second);
    let reopened = gcode_tools::TurnChanges::open(&root, "second").unwrap();
    assert_eq!(reopened.undo().unwrap().len(), 2);
    assert_eq!(fs::read_to_string(p.0.join("a")).unwrap(), "first");
    assert!(!p.0.join("b").exists());
    assert!(reopened.paths().unwrap().is_empty());
    assert!(reopened.undo().unwrap().is_empty());
    assert!(tracked(&reopened, &p, "write", json!({"path":"a","content":"bad"})).is_err());
}

#[test]
fn undo_checks_every_file_before_applying_and_protects_external_edits() {
    let p = Project::open();
    let turn = gcode_tools::TurnChanges::open(&p.0.join("snapshot"), "2").unwrap();
    for name in ["a", "b"] {
        fs::write(p.0.join(name), [0xff, 0, 1]).unwrap();
        tracked(&turn, &p, "write", json!({"path":name,"content":"changed"})).unwrap();
    }
    fs::write(p.0.join("b"), "user").unwrap();
    assert!(tracked(
        &turn,
        &p,
        "write",
        json!({"path":"b","content":"overwritten"})
    )
    .is_err());
    assert!(turn
        .undo()
        .unwrap_err()
        .to_string()
        .contains("file changed"));
    assert_eq!(fs::read(p.0.join("a")).unwrap(), b"changed");
    assert_eq!(fs::read(p.0.join("b")).unwrap(), b"user");
    fs::write(p.0.join("b"), "changed").unwrap();
    assert_eq!(turn.undo().unwrap().len(), 2);
    assert_eq!(fs::read(p.0.join("a")).unwrap(), [0xff, 0, 1]);
}

#[test]
fn bad_edit_and_cancel_do_not_publish_changes() {
    let p = Project::open();
    let root = p.0.join("snapshot");
    assert!(gcode_tools::TurnChanges::open(&root, "../other").is_err());
    let turn = gcode_tools::TurnChanges::open(&root, "ok").unwrap();
    fs::write(p.0.join("a"), "same").unwrap();
    assert!(tracked(
        &turn,
        &p,
        "edit",
        json!({"path":"a","edits":[{"oldText":"missing","newText":"bad"}]})
    )
    .is_err());
    assert!(turn
        .execute(
            &p.0,
            "write",
            &json!({"path":"a","content":"bad"}),
            &AtomicBool::new(true),
            |_| {}
        )
        .is_err());
    assert!(turn.paths().unwrap().is_empty());
    assert!(turn.undo().unwrap().is_empty());
    assert_eq!(fs::read(p.0.join("a")).unwrap(), b"same");
}

#[test]
fn cancelled_command_keeps_bounded_tail_and_complete_output() {
    let p = Project::open();
    let stop = AtomicBool::new(false);
    let command = if cfg!(windows) {
        "[Console]::Write(('音' * 20000) + '取消前'); Start-Sleep 30"
    } else {
        "printf '音%.0s' {1..20000}; printf 取消前; sleep 30"
    };
    let mut chunks = Vec::new();
    let error = gcode_tools::execute_with_output(
        &p.0,
        "bash",
        &json!({"command":command,"timeout":15}),
        &stop,
        |bytes| {
            chunks.extend_from_slice(bytes);
            if chunks.len() >= 60000 + "取消前".len() {
                stop.store(true, Ordering::Release);
            }
        },
    )
    .unwrap_err();
    assert!(error.starts_with("bash: cancelled\n"));
    assert!(error.contains("取消前"));
    assert!(!error.contains('\u{fffd}'));
    assert!(error.len() < 53000);
    let (_, path) = error.rsplit_once("[Full output: ").unwrap();
    let path = path.strip_suffix(']').unwrap();
    assert_eq!(fs::read(path).unwrap(), chunks);
    fs::remove_file(path).unwrap();
}

#[test]
fn timeout_keeps_partial_unicode_output_and_does_not_resume() {
    let p = Project::open();
    let command = if cfg!(windows) {
        "[Console]::WriteLine('超时前'); Start-Sleep 30; 'unexpected'"
    } else {
        "echo 超时前; sleep 30; echo unexpected"
    };
    let mut chunks = Vec::new();
    let error = gcode_tools::execute_with_output(
        &p.0,
        "bash",
        &json!({"command":command,"timeout":5}),
        &AtomicBool::new(false),
        |bytes| chunks.extend_from_slice(bytes),
    )
    .unwrap_err();
    assert_eq!(error.trim_end(), "bash: command timed out\n超时前");
    assert_eq!(String::from_utf8(chunks).unwrap().trim_end(), "超时前");
}
