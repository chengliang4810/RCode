use gcode_core::file_actions::{remove, rename};
use serde_json::json;
use std::{fs, io};
#[test]
fn preserve_conflicts_and_recover_directory_contents() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "gcode-files-{}-{}",
        std::process::id(),
        std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos()
    ));
    fs::create_dir(&dir)?;
    let root = &dir;
    let a = dir.join("a");
    let b = dir.join("b");
    fs::create_dir(&a)?;
    fs::write(a.join("file"), "test")?;
    fs::write(&b, "keep")?;
    assert_eq!(
        rename(&json!({"oldPath":a,"newPath":b}))
            .unwrap_err()
            .kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read_to_string(&b)?, "keep");
    let c = dir.join("c");
    rename(&json!({"oldPath":a,"newPath":c}))?;
    remove(root, &json!({"path":c}))?;
    assert!(!c.exists());
    let saved = fs::read_dir(root.join("deleted-files"))?
        .next()
        .unwrap()?
        .path();
    assert_eq!(fs::read_to_string(saved.join("entry/file"))?, "test");
    assert_eq!(
        fs::read_to_string(saved.join("original.json"))?,
        json!(c).to_string()
    );
    assert!(remove(root, &json!({"path":dir})).is_err());
    fs::remove_dir_all(dir)
}
