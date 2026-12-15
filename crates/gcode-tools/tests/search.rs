use gcode_tools::execute;
use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

struct Project(PathBuf);
impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "gcode-search-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
    fn put(&self, path: &str, body: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }
    fn run(&self, tool: &str, args: Value) -> Result<Value, String> {
        execute(&self.0, tool, &args, &AtomicBool::new(false))
    }
    fn text(&self, tool: &str, args: Value) -> String {
        self.run(tool, args).unwrap()["text"]
            .as_str()
            .unwrap()
            .into()
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap()
    }
}

#[test]
fn find_anchors_paths_and_keeps_ignore_boundaries() {
    let p = Project::new();
    p.put(".gitignore", "ignored/\n");
    for f in [
        "ignored/x.ts",
        "src/A.TS",
        "src/b.ts",
        "pkg/src/c.ts",
        "src/deep/d.ts",
        ".git/no.ts",
    ] {
        p.put(f, "line");
    }
    let find = |pattern: &str| p.text("find", json!({"pattern":pattern}));
    assert_eq!(find("././src/*.ts"), "src/A.TS\nsrc/b.ts");
    #[cfg(windows)]
    assert_eq!(find(r".\src\*.ts"), find("src/*.ts"));
    assert_eq!(find("*.TS"), "src/A.TS");
    assert_eq!(
        find("*.ts"),
        "pkg/src/c.ts\nsrc/A.TS\nsrc/b.ts\nsrc/deep/d.ts"
    );
    assert_eq!(find("**/src/*.ts"), "pkg/src/c.ts\nsrc/A.TS\nsrc/b.ts");
    assert_eq!(find("deep"), "src/deep/");
    assert_eq!(find(&format!("{}/src/b.ts", p.0.display())), "src/b.ts");
    assert_eq!(find("x.ts"), "No files found matching pattern");
    assert!(p
        .run("find", json!({"path":"src/b.ts","pattern":"*"}))
        .is_err());
    assert!(p.run("find", json!({"pattern":"["})).is_err());
}

#[test]
fn nested_repository_stops_outer_gitignore_but_preserves_local_filters() {
    for linked in [false, true] {
        let p = Project::new();
        p.put(".git/info/exclude", "outer-exclude.ts\n");
        p.put(".gitignore", "outer.ts\n");
        if linked {
            p.put("inner/.git", "gitdir: ../.git/worktrees/inner\n");
            p.put(".git/worktrees/inner/commondir", "../..\n");
        } else {
            p.put("inner/.git/info/exclude", "inner-exclude.ts\n");
        }
        p.put("inner/.gitignore", "inner.ts\n");
        p.put("inner/src/.gitignore", "source.ts\n");
        for name in ["outer.ts", "inner.ts", "source.ts", "visible.ts"] {
            p.put(&format!("inner/src/{name}"), "match");
        }
        p.put("outer.ts", "match");
        p.put("sibling.ts", "match");
        for (path, prefix) in [("inner", "src/"), ("inner/src", "")] {
            let files = p.text("find", json!({"path":path,"pattern":"*.ts"}));
            assert_eq!(files, format!("{prefix}outer.ts\n{prefix}visible.ts"));
            let lines = p.text("grep", json!({"path":path,"pattern":"match","glob":"*.ts"}));
            assert_eq!(
                lines,
                format!("{prefix}outer.ts:1: match\n{prefix}visible.ts:1: match")
            );
        }
        assert_eq!(
            p.text("find", json!({"pattern":"*.ts"})),
            "inner/src/outer.ts\ninner/src/visible.ts\nsibling.ts"
        );
    }
}

#[test]
fn ordinary_search_root_keeps_its_gitignore_without_a_repository_marker() {
    let p = Project::new();
    p.put(".gitignore", "generated/\n");
    p.put("generated/skip.ts", "match");
    p.put("keep.ts", "match");
    assert_eq!(p.text("find", json!({"pattern":"*.ts"})), "keep.ts");
    assert_eq!(
        p.text("grep", json!({"pattern":"match","glob":"*.ts"})),
        "keep.ts:1: match"
    );
}

#[test]
fn grep_caps_matches_and_retains_only_the_last_trailing_context() {
    let p = Project::new();
    p.put("src/example.txt", "a\nhit\nhit\nb\nc\nhit\n");
    p.put("nested/src/wrong.txt", "hit");
    let grep = |limit| {
        p.run(
            "grep",
            json!({"pattern":"hit","glob":"./src/*.txt","limit":limit,"context":1}),
        )
        .unwrap()
    };
    assert_eq!(grep(0), grep(1));
    assert_eq!(grep(1)["text"],"src/example.txt-1- a\nsrc/example.txt:2: hit\nsrc/example.txt-3- hit\n\n[1 matches limit reached. Use limit=2 for more, or refine pattern]");
    assert_eq!(grep(2)["details"]["matchLimitReached"], 2);
    assert!(!grep(2)["text"].as_str().unwrap().contains("-5-"));
    assert_eq!(grep(3)["details"]["truncated"], false);
    assert_eq!(
        p.text("grep", json!({"pattern":"missing"})),
        "No matches found"
    );
    assert_eq!(
        p.text("grep", json!({"pattern":"hit","glob":"!./src/*.txt"})),
        "nested/src/wrong.txt:1: hit"
    );
    p.put("long.txt", &format!("{}😀", "a".repeat(499)));
    let result = p
        .run("grep", json!({"pattern":"a","path":"long.txt"}))
        .unwrap();
    assert_eq!(result["details"]["linesTruncated"], true);
    assert!(result["text"]
        .as_str()
        .unwrap()
        .starts_with(&format!("long.txt:1: {}... [truncated]", "a".repeat(499))));
}

#[test]
fn empty_and_exact_limits_do_not_claim_truncation() {
    let p = Project::new();
    assert_eq!(p.text("ls", json!({})), "(empty directory)");
    p.put("a.rs", "1");
    assert_eq!(p.text("ls", json!({"limit":1})), "a.rs");
    assert_eq!(p.text("find", json!({"pattern":"*.rs","limit":1})), "a.rs");
    p.put("b.rs", "2");
    assert_eq!(
        p.text("ls", json!({"limit":0})),
        "a.rs\n\n[1 entries limit reached. Use limit=2 for more]"
    );
    assert_eq!(
        p.text("find", json!({"pattern":"*.rs","limit":1})),
        "a.rs\n\n[1 results limit reached. Use limit=2 for more, or refine pattern]"
    );
}

#[test]
fn readonly_at_prefix_preserves_literal_names_and_mutation_targets() {
    let p = Project::new();
    p.put("src/a.txt", "value");
    assert_eq!(p.text("read", json!({"path":"@src/a.txt"})), "value");
    assert_eq!(p.text("ls", json!({"path":"@src"})), "a.txt");
    assert_eq!(
        p.text("find", json!({"path":"@src","pattern":"*"})),
        "a.txt"
    );
    assert_eq!(
        p.text("grep", json!({"path":"@src","pattern":"value"})),
        "a.txt:1: value"
    );
    assert!(p.run("ls", json!({"path":"@"})).is_err());
    assert!(p
        .run(
            "edit",
            json!({"path":"@src/a.txt","edits":[{"oldText":"value","newText":"changed"}]})
        )
        .is_err());
    p.run("write", json!({"path":"@src/b.txt","content":"literal"}))
        .unwrap();
    assert_eq!(p.text("ls", json!({"path":"@src"})), "b.txt");
    assert!(p.run("read", json!({"path":"@src/a.txt"})).is_err());
    assert_eq!(p.text("read", json!({"path":"@src/b.txt"})), "literal");
    assert!(!p.0.join("src/b.txt").exists());
    assert_eq!(fs::read_to_string(p.0.join("src/a.txt")).unwrap(), "value");
}
