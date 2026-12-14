use super::{check, invalid, MAX_BYTES, MAX_LINES};
use serde_json::{json, Value};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read, Seek, SeekFrom},
    path::Path,
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::{Duration, Instant},
};

#[cfg(windows)]
fn shell(command: &str, cwd: &Path, log: &fs::File) -> io::Result<Child> {
    use std::os::windows::process::CommandExt;
    let code=format!("[Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false); $OutputEncoding=[Console]::OutputEncoding; {command}");
    let mut result = Err(invalid("missing shell"));
    for shell in ["pwsh.exe", "powershell.exe"] {
        result = Command::new(shell)
            .args(["-NoProfile", "-NonInteractive", "-Command", &code])
            .creation_flags(0x08000000)
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log.try_clone()?)
            .spawn();
        if !matches!(&result,Err(e) if e.kind()==io::ErrorKind::NotFound) {
            break;
        }
    }
    result
}
#[cfg(unix)]
fn shell(command: &str, cwd: &Path, log: &fs::File) -> io::Result<Child> {
    use std::os::unix::process::CommandExt;
    Command::new("/bin/bash")
        .args(["-c", command])
        .current_dir(cwd)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log.try_clone()?)
        .spawn()
}

fn terminate(child: &mut Child) {
    #[cfg(unix)]
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill.exe")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .creation_flags(0x08000000)
            .output();
    }
    let _ = child.kill();
    let _ = child.wait();
}

pub fn run(
    cwd: &Path,
    command: &str,
    timeout: Option<f64>,
    stop: &AtomicBool,
    output: &mut dyn FnMut(&[u8]),
) -> io::Result<Value> {
    if command.trim().is_empty() {
        return Err(invalid("missing command"));
    }
    let timeout = timeout
        .map(Duration::try_from_secs_f64)
        .transpose()
        .map_err(invalid)?;
    if timeout == Some(Duration::ZERO) {
        return Err(invalid("invalid timeout"));
    }
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "gcode-command-{}-{}-{}.log",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(invalid)?
            .as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let log = options.open(&path)?;
    let mut keep = false;
    let result = (|| {
        let mut reader = fs::File::open(&path)?;
        check(stop)?;
        let mut child = shell(command, cwd, &log)?;
        drop(log);
        let mut chunk = [0u8; 16384];
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break check(stop).map(|_| status),
                Ok(None) => (),
                Err(e) => {
                    terminate(&mut child);
                    return Err(e);
                }
            }
            if let Err(e) = check(stop) {
                terminate(&mut child);
                break Err(e);
            }
            if timeout.is_some_and(|t| start.elapsed() >= t) {
                terminate(&mut child);
                break Err(io::Error::new(io::ErrorKind::TimedOut, "command timed out"));
            }
            match reader.read(&mut chunk) {
                Ok(0) => std::thread::sleep(Duration::from_millis(20)),
                Ok(n) => output(&chunk[..n]),
                Err(err) => {
                    terminate(&mut child);
                    return Err(err);
                }
            }
        };
        let len = reader.metadata()?.len();
        let remaining = len.saturating_sub(reader.stream_position()?);
        let mut pending = reader.by_ref().take(remaining);
        loop {
            let n = pending.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            output(&chunk[..n]);
        }
        reader.seek(SeekFrom::Start(len.saturating_sub(MAX_BYTES as u64)))?;
        let mut bytes = Vec::new();
        reader.take(MAX_BYTES as u64).read_to_end(&mut bytes)?;
        let tail = String::from_utf8_lossy(&bytes);
        let cut = tail
            .trim_end_matches('\n')
            .rmatch_indices('\n')
            .nth(MAX_LINES - 1)
            .map_or(0, |(i, _)| i + 1);
        let truncated = cut > 0 || len > MAX_BYTES as u64;
        let mut text = tail[cut..].to_owned();
        if truncated {
            keep = true;
            text.push_str(&format!("\n[Full output: {}]", path.display()))
        }
        let status = status.map_err(|error| {
            if text.is_empty() {
                error
            } else {
                io::Error::new(error.kind(), format!("{error}\n{text}"))
            }
        })?;
        if !status.success() {
            return Err(io::Error::other(format!("{status}\n{text}")));
        }
        Ok(
            json!({"text":text,"details":{"exitCode":status.code(),"truncated":truncated,"fullOutputPath":truncated.then_some(&path)}}),
        )
    })();
    if !keep {
        let _ = fs::remove_file(path);
    }
    result
}
