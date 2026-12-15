use std::{
    fs, io,
    net::TcpListener,
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use gcode_tools::execute_with_output;
use serde_json::json;

fn listening_child() -> io::Result<()> {
    let socket = TcpListener::bind("127.0.0.1:0")?;
    println!("已启动 {}", socket.local_addr()?.port());
    std::thread::sleep(Duration::from_secs(20));
    drop(socket);
    Ok(())
}

#[test]
fn cancellation_and_timeout_release_the_shell_child() -> io::Result<()> {
    if std::env::var_os("GCODE_SHELL_TEST_CHILD").is_some() {
        return listening_child();
    }
    let cwd = std::env::temp_dir().join(format!("gcode 命令树 {}", std::process::id()));
    fs::create_dir(&cwd)?;
    let executable = std::env::current_exe()?;
    #[cfg(windows)]
    let command = format!(
        "$env:GCODE_SHELL_TEST_CHILD='1'; & '{}' --exact cancellation_and_timeout_release_the_shell_child --nocapture; 'unexpected'",
        executable.display().to_string().replace('\'', "''")
    );
    #[cfg(unix)]
    let command = format!(
        "GCODE_SHELL_TEST_CHILD=1 '{}' --exact cancellation_and_timeout_release_the_shell_child --nocapture; echo unexpected",
        executable.display().to_string().replace('\'', "'\\''")
    );
    for cancel in [true, false] {
        let stop = AtomicBool::new(false);
        let mut chunks = Vec::new();
        let start = Instant::now();
        let error = execute_with_output(
            &cwd,
            "bash",
            &json!({"command":command,"timeout":5}),
            &stop,
            |bytes| {
                chunks.extend_from_slice(bytes);
                if cancel
                    && String::from_utf8_lossy(&chunks)
                        .split_once("已启动 ")
                        .is_some_and(|(_, rest)| rest.contains('\n'))
                {
                    stop.store(true, Ordering::Release);
                }
            },
        )
        .unwrap_err();
        assert!(
            error.contains(if cancel { "cancelled" } else { "timed out" }),
            "{error}"
        );
        assert!(!error.contains("unexpected"));
        let port = error
            .split_once("已启动 ")
            .unwrap()
            .1
            .split_whitespace()
            .next()
            .unwrap()
            .parse::<u16>()
            .unwrap();
        let limit = Instant::now() + Duration::from_secs(2);
        loop {
            match TcpListener::bind(("127.0.0.1", port)) {
                Ok(_) => break,
                Err(error)
                    if error.kind() == io::ErrorKind::AddrInUse && Instant::now() < limit =>
                {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Err(error) => return Err(error),
            }
        }
        assert!(start.elapsed() < Duration::from_secs(12));
    }
    fs::remove_dir(&cwd)
}

#[test]
fn occupied_log_destination_is_not_reported_as_saved() -> io::Result<()> {
    if std::env::var_os("GCODE_TEST_LOG_CONFLICT").is_none() {
        let root = std::env::temp_dir().join(format!("gcode 日志 {}", std::process::id()));
        fs::create_dir(&root)?;
        let status = Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "occupied_log_destination_is_not_reported_as_saved",
                "--nocapture",
            ])
            .env("GCODE_TEST_LOG_CONFLICT", "1")
            .env("TEMP", &root)
            .env("TMP", &root)
            .env("TMPDIR", &root)
            .current_dir(&root)
            .status()?;
        assert!(status.success());
        return fs::remove_dir(root);
    }
    let root = std::env::temp_dir();
    let command = if cfg!(windows) {
        "[Console]::Write('音' * 20000)"
    } else {
        "printf '音%.0s' {1..20000}"
    };
    let mut collision = None;
    let result = execute_with_output(
        &root,
        "bash",
        &json!({"command":command}),
        &AtomicBool::new(false),
        |_| {
            if collision.is_none() {
                let stage = fs::read_dir(&root)
                    .unwrap()
                    .flatten()
                    .map(|e| e.path())
                    .find(|p| p.extension().is_some_and(|s| s == "partial"))
                    .unwrap();
                let target = stage.with_extension("log");
                fs::File::create_new(&target).unwrap();
                collision = Some(target);
            }
        },
    )
    .unwrap();
    let path = collision.unwrap();
    assert_eq!(fs::metadata(&path)?.len(), 0);
    assert!(result["details"]["fullOutputPath"].is_null());
    assert!(result["details"]["fullOutputError"].is_string());
    assert!(result["text"]
        .as_str()
        .unwrap()
        .contains("[Full output unavailable:"));
    fs::remove_file(path)
}
