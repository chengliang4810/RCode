use gcode_core::runtime_log::{locations, record, Event};
use std::{
    fs::{self, File},
    io,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "gcode-log-{}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn concurrent_records_only_contain_numbers_and_known_events() -> io::Result<()> {
    let home = Home::new();
    let root = &home.0;
    assert!(locations(root)?.is_empty());
    std::thread::scope(|scope| {
        for event in [
            Event::Started,
            Event::ManualCompleted,
            Event::ScheduledCompleted,
            Event::ManualFailed,
            Event::ScheduledFailed,
            Event::Interrupted,
        ] {
            scope.spawn(move || {
                for _ in 0..10 {
                    record(root, event).unwrap();
                    assert_eq!(locations(root).unwrap().len(), 1);
                }
            });
        }
    });
    let paths = locations(root)?;
    assert_eq!(paths.len(), 1);
    let content = fs::read_to_string(&paths[0])?;
    assert_eq!(content.lines().count(), 60);
    for line in content.lines() {
        let fields: Vec<_> = line.split_whitespace().collect();
        assert_eq!(fields.len(), 3);
        assert!(fields[0].parse::<u64>().is_ok());
        assert!(fields[1].parse::<u64>().is_ok());
        assert!(matches!(
            fields[2],
            "Started"
                | "ManualCompleted"
                | "ScheduledCompleted"
                | "ManualFailed"
                | "ScheduledFailed"
                | "Interrupted"
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&paths[0])?.permissions().mode() & 0o777, 0o600);
        assert_eq!(
            fs::metadata(root.join("logs"))?.permissions().mode() & 0o777,
            0o700
        );
    }
    Ok(())
}

#[test]
fn rotation_keeps_seven_archives_and_expires_only_owned_files() -> io::Result<()> {
    let home = Home::new();
    let root = &home.0;
    record(root, Event::Started)?;
    let current = locations(root)?.remove(0);
    let other = root.join("logs/gcode.log");
    fs::write(&other, b"original")?;
    for _ in 0..10 {
        File::options()
            .write(true)
            .open(&current)?
            .set_len(8 * 1024 * 1024 - 1)?;
        record(root, Event::Interrupted)?;
    }
    let paths = locations(root)?;
    assert_eq!(paths.len(), 8);
    assert_eq!(paths[0], current);
    assert!(fs::read_to_string(current)?.ends_with(" Interrupted\n"));
    assert_eq!(fs::metadata(&paths[1])?.len(), 8 * 1024 * 1024 - 1);
    let old = SystemTime::now() - Duration::from_secs(15 * 86400);
    for file in [&other, &paths[1]] {
        File::options().write(true).open(file)?.set_modified(old)?;
    }
    record(root, Event::Started)?;
    assert_eq!(locations(root)?.len(), 7);
    assert!(!paths[1].exists());
    assert_eq!(fs::read(other)?, b"original");
    Ok(())
}

#[test]
fn rejects_hard_links_and_unrelated_contents() -> io::Result<()> {
    let home = Home::new();
    let root = &home.0;
    record(root, Event::Started)?;
    let current = locations(root)?.remove(0);
    let other = root.join("other");
    fs::hard_link(&current, &other)?;
    let bytes = fs::read(&other)?;
    assert!(record(root, Event::Started).is_err());
    assert!(locations(root).is_err());
    assert_eq!(fs::read(&other)?, bytes);
    fs::remove_file(&current)?;
    fs::write(&current, b"unrelated")?;
    assert!(record(root, Event::Started).is_err());
    assert_eq!(fs::read(&current)?, b"unrelated");
    Ok(())
}

#[test]
fn a_writer_in_another_instance_prevents_rotation_and_listing() -> io::Result<()> {
    let home = Home::new();
    record(&home.0, Event::Started)?;
    let lock = File::options()
        .read(true)
        .write(true)
        .open(home.0.join("logs/.gcode-runtime-v2.lock"))?;
    lock.lock()?;
    assert!(record(&home.0, Event::Interrupted).is_err());
    assert!(locations(&home.0).is_err());
    drop(lock);
    assert_eq!(locations(&home.0)?.len(), 1);
    Ok(())
}

#[cfg(unix)]
#[test]
fn rejects_linked_directories_and_files() -> io::Result<()> {
    use std::os::unix::fs::symlink;
    let home = Home::new();
    let root = &home.0;
    let other = Home::new();
    symlink(&other.0, root.join("logs"))?;
    assert!(record(root, Event::Started).is_err());
    assert_eq!(fs::read_dir(&other.0)?.count(), 0);
    fs::remove_file(root.join("logs"))?;
    record(root, Event::Started)?;
    let file = locations(root)?.remove(0);
    let target = other.0.join("file");
    fs::rename(&file, &target)?;
    symlink(&target, &file)?;
    assert!(record(root, Event::Started).is_err());
    assert!(locations(root).is_err());
    Ok(())
}
