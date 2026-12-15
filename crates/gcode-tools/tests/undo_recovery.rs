use gcode_tools::TurnChanges;
use serde_json::{json, Value};
use std::{fs, io, path::PathBuf};

struct Project(PathBuf);

impl Project {
    fn new() -> io::Result<Self> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "gcode-undo-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }

    fn turn(&self) -> io::Result<TurnChanges> {
        TurnChanges::open(&self.0.join("snapshots"), "one")
    }

    fn journal(&self) -> PathBuf {
        self.0.join("snapshots/turn-one-changes")
    }

    fn write(&self, path: &str, content: &str) -> io::Result<()> {
        self.turn()?
            .execute(
                &self.0,
                "write",
                &json!({"path":path,"content":content}),
                &false.into(),
                |_| {},
            )
            .map_err(io::Error::other)?;
        Ok(())
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn first_write_survives_unpublished_preview_and_preserves_external_edit() -> io::Result<()> {
    let p = Project::new()?;
    let turn = p.turn()?;
    let cache = p.journal().join("paths.json");
    let pending = p.journal().join("paths.pending");
    fs::create_dir(&cache)?;
    p.write("a", "generated")?;
    let path = p.0.join("a").canonicalize()?;
    assert!(pending.exists());
    fs::write(&path, "external")?;
    assert_eq!(turn.preview_paths()?, std::slice::from_ref(&path));
    assert!(pending.exists());
    assert!(turn.undo().is_err());
    fs::remove_dir(&cache)?;
    assert_eq!(p.turn()?.preview_paths()?, std::slice::from_ref(&path));
    assert!(!pending.exists());
    assert_eq!(fs::read_to_string(&path)?, "external");
    fs::write(&path, "generated")?;
    assert_eq!(turn.undo()?, std::slice::from_ref(&path));
    assert!(!path.exists());
    Ok(())
}

#[test]
fn first_publish_interrupted_during_writing_reconciles_only_the_journal() -> io::Result<()> {
    let p = Project::new()?;
    p.write("a", "generated")?;
    let path = p.0.join("a").canonicalize()?;
    let journal = p.journal().join("changes.json");
    let mut saved: Value = serde_json::from_slice(&fs::read(&journal)?)?;
    saved["phase"] = json!({"writing":{"path":path,"prior":null}});
    fs::write(&journal, serde_json::to_vec(&saved)?)?;
    fs::remove_file(p.journal().join("paths.json"))?;
    fs::write(p.journal().join("paths.pending"), [])?;
    fs::write(&path, "external")?;
    assert!(p.turn()?.preview_paths().is_err());
    assert_eq!(fs::read_to_string(&path)?, "external");
    fs::write(&path, "generated")?;
    assert_eq!(p.turn()?.preview_paths()?, std::slice::from_ref(&path));
    assert_eq!(fs::read_to_string(&path)?, "generated");
    assert!(!p.journal().join("paths.pending").exists());
    p.turn()?.undo()?;
    assert!(!path.exists());
    Ok(())
}

#[cfg(windows)]
#[test]
fn locked_preview_during_undo_cannot_resurrect_a_committed_change() -> io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let p = Project::new()?;
    let path = p.0.join("a");
    fs::write(&path, "original")?;
    p.write("a", "generated")?;
    let locked_journal = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(p.journal().join("changes.json"))?;
    assert_eq!(p.turn()?.preview_paths()?, [path.canonicalize()?]);
    drop(locked_journal);
    let cache = p.journal().join("paths.json");
    let pending = p.journal().join("paths.pending");
    let reader = fs::OpenOptions::new()
        .read(true)
        .share_mode(3)
        .open(&cache)?;
    assert_eq!(p.turn()?.undo()?.len(), 1);
    assert_eq!(fs::read_to_string(&path)?, "original");
    assert!(pending.exists());
    assert_ne!(fs::read(&cache)?, b"[]");
    assert!(p.turn()?.preview_paths()?.is_empty());
    drop(reader);
    fs::write(&path, "external")?;
    assert!(p.turn()?.preview_paths()?.is_empty());
    assert_eq!(fs::read(&cache)?, b"[]");
    assert!(!pending.exists());
    assert!(p.turn()?.undo()?.is_empty());
    assert_eq!(fs::read_to_string(path)?, "external");
    Ok(())
}

#[test]
fn interrupted_undo_resumes_only_after_unrelated_edits_are_safe() -> io::Result<()> {
    let p = Project::new()?;
    let a = p.0.join("a");
    let b = p.0.join("b");
    fs::write(&a, "original")?;
    p.write("a", "generated")?;
    p.write("b", "generated")?;
    let journal = p.journal().join("changes.json");
    let mut saved: Value = serde_json::from_slice(&fs::read(&journal)?)?;
    saved["phase"] = "undoing".into();
    fs::write(p.journal().join("paths.pending"), [])?;
    fs::write(&journal, serde_json::to_vec(&saved)?)?;
    fs::write(&a, "original")?;
    fs::write(&b, "external")?;
    assert_eq!(p.turn()?.preview_paths()?.len(), 2);
    assert!(p.turn()?.undo().is_err());
    assert_eq!(fs::read_to_string(&a)?, "original");
    assert_eq!(fs::read_to_string(&b)?, "external");
    fs::write(&b, "generated")?;
    assert_eq!(p.turn()?.undo()?.len(), 2);
    assert_eq!(fs::read_to_string(&a)?, "original");
    assert!(!b.exists());
    assert!(p.turn()?.preview_paths()?.is_empty());
    Ok(())
}

#[test]
fn net_zero_file_has_no_preview_diff_or_undo_conflict() -> io::Result<()> {
    let p = Project::new()?;
    let path = p.0.join("a");
    fs::write(&path, "A")?;
    p.write("a", "B")?;
    p.write("a", "A")?;
    assert!(p.turn()?.preview_paths()?.is_empty());
    assert!(p.turn()?.paths()?.is_empty());
    assert!(p.turn()?.contents()?.is_empty());
    assert!(p.turn()?.undo()?.is_empty());
    fs::write(&path, "external")?;
    assert!(p.write("a", "C").is_err());
    p.write("b", "created")?;
    let b = p.0.join("b").canonicalize()?;
    assert_eq!(p.turn()?.preview_paths()?, std::slice::from_ref(&b));
    assert_eq!(p.turn()?.undo()?, std::slice::from_ref(&b));
    assert!(!b.exists());
    assert_eq!(fs::read_to_string(path)?, "external");
    Ok(())
}
