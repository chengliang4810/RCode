use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

struct FileCase(PathBuf);

impl FileCase {
    fn new(text: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gcode-edit-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("input.txt"), text).unwrap();
        Self(dir)
    }

    fn edit(&self, pairs: &[(&str, &str)]) -> Result<Value, String> {
        let edits: Vec<_> = pairs
            .iter()
            .map(|(old, new)| json!({"oldText":old,"newText":new}))
            .collect();
        gcode_tools::execute(
            &self.0,
            "edit",
            &json!({"path":"input.txt","edits":edits}),
            &AtomicBool::new(false),
        )
    }

    fn assert_content(&self, expected: &str) {
        assert_eq!(
            fs::read(self.0.join("input.txt")).unwrap(),
            expected.as_bytes()
        );
    }
}

impl Drop for FileCase {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn bom_is_metadata_and_fuzzy_matches_leave_neighbors_intact() {
    let original = "\u{feff}开头\r\n“x” 与 “y”  \r\n🙂尾";
    let file = FileCase::new(original);
    assert!(file.edit(&[("\u{feff}开头", "替换")]).is_err());
    file.assert_content(original);
    let result = file
        .edit(&[("\"x\"", "甲"), ("开头", "首行\n新增")])
        .unwrap();
    file.assert_content("\u{feff}首行\r\n新增\r\n甲 与 “y”  \r\n🙂尾");
    assert_eq!(
        result["details"]["edits"],
        json!([
            {"line":2,"oldText":"“x”","newText":"甲"},
            {"line":1,"oldText":"开头","newText":"首行\r\n新增"}
        ])
    );
}

#[test]
fn mixed_line_endings_do_not_collapse_at_splices() {
    for (original, replacement, expected) in [
        ("a\rb\nc", "", "a\r\n\nc"),
        ("a\rb\nc", "\nX", "a\r\n\nX\nc"),
        ("a\rb\rc", "X\nY", "a\rX\rY\rc"),
        ("a\r\nb\nc", "", "a\r\n\nc"),
    ] {
        let file = FileCase::new(original);
        file.edit(&[("b", replacement)]).unwrap();
        file.assert_content(expected);
    }
}

#[test]
fn entire_batch_must_change_the_normalized_content() {
    let file = FileCase::new("ab");
    assert!(file
        .edit(&[("a", "ab"), ("b", "")])
        .unwrap_err()
        .contains("unchanged"));
    file.assert_content("ab");
    let file = FileCase::new("a\r\nb\nc\rd");
    file.edit(&[("a\nb\nc", "a\nb\nc"), ("d", "D")]).unwrap();
    file.assert_content("a\r\nb\nc\rD");
}

#[test]
fn ambiguous_or_partial_matches_reject_the_whole_batch() {
    for (source, pattern) in [
        ("aaa", "aa"),
        ("“a” \"a\"", "\"a\""),
        ("a—b a-b", "a-b"),
        ("ﬁle file", "file"),
        ("ﬁle", "ile"),
        ("ＡＢ AB", "AB"),
    ] {
        let original = format!("前文\n{source}");
        let file = FileCase::new(&original);
        assert!(file.edit(&[("前文", "错误"), (pattern, "错误")]).is_err());
        file.assert_content(&original);
    }
}
