use super::{check, invalid, StagedFile, MAX_BYTES, MAX_LINES};
use serde_json::{json, Value};
use std::{
    fs,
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

fn log_error(error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("command output log: {error}"))
}

fn save_log(mut log: StagedFile, path: &Path, len: u64) -> io::Result<()> {
    log.file().sync_data()?;
    if log.file().metadata()?.len() != len || path.to_str().is_none() {
        return Err(io::Error::other("output file changed or inaccessible"));
    }
    log.publish_new(path, |_| Ok(()))
}

fn foreground_tail(text: &str) -> &str {
    let lines = text.strip_suffix('\n').unwrap_or(text);
    if text.len() <= MAX_BYTES && lines.split('\n').nth(MAX_LINES).is_none() {
        return text;
    }
    let mut used = 0;
    let mut blank = true;
    for (index, line) in lines.rsplit('\n').take(MAX_LINES).enumerate() {
        let separator = usize::from(index > 0);
        let next = used + separator + line.len();
        if next > MAX_BYTES {
            if index == 0 || (blank && !line.trim().is_empty() && used + separator < MAX_BYTES) {
                let mut start = lines.len() - MAX_BYTES;
                while !lines.is_char_boundary(start) {
                    start += 1;
                }
                return &lines[start..];
            }
            break;
        }
        blank &= line.trim().is_empty();
        used = next;
    }
    &lines[lines.len() - used..]
}

pub fn run(
    cwd: &Path,
    command: &str,
    timeout: Option<f64>,
    stop: &AtomicBool,
    output: &mut dyn FnMut(&[u8]),
    background_limit: impl FnOnce() -> Option<usize>,
    managed_path: Option<&Path>,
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
    let path = managed_path.map_or(path, Path::to_owned);
    let stage = if managed_path.is_some() {
        path.clone()
    } else {
        path.with_extension("partial")
    };
    let mut log = StagedFile::create(&stage).map_err(log_error)?;
    let mut reader = fs::File::open(&stage).map_err(log_error)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let source = log.file().metadata().map_err(log_error)?;
        let opened = reader.metadata().map_err(log_error)?;
        if source.dev() != opened.dev() || source.ino() != opened.ino() {
            return Err(log_error(io::ErrorKind::InvalidData.into()));
        }
    }
    let mut keep = false;
    check(stop)?;
    let mut child = shell(command, cwd, log.file())?;
    let mut chunk = [0u8; 16384];
    // Keep Pi's rolling window as an offset into the existing log.
    let mut retained = 0;
    let mut emit = |bytes: &[u8]| {
        retained += bytes.len();
        if retained > MAX_BYTES * 4 {
            retained = MAX_BYTES * 2;
        }
        output(bytes);
    };
    let start = Instant::now();
    const MAX_LOG: u64 = 64 * 1024 * 1024;
    let status = loop {
        if managed_path.is_some() && reader.metadata().is_ok_and(|m| m.len() > MAX_LOG) {
            terminate(&mut child);
            break Err(io::Error::other("Shell output exceeded the 64 MiB limit"));
        }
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
            Ok(n) => emit(&chunk[..n]),
            Err(err) => {
                terminate(&mut child);
                return Err(log_error(err));
            }
        }
    };
    let mut len = reader.metadata().map_err(log_error)?.len();
    let status = if managed_path.is_some() && len > MAX_LOG {
        log.file().set_len(MAX_LOG).map_err(log_error)?;
        len = MAX_LOG;
        Err(io::Error::other("Shell output exceeded the 64 MiB limit"))
    } else {
        status
    };
    let remaining = len.saturating_sub(reader.stream_position().map_err(log_error)?);
    let mut pending = reader.by_ref().take(remaining);
    loop {
        let n = pending.read(&mut chunk).map_err(log_error)?;
        if n == 0 {
            break;
        }
        emit(&chunk[..n]);
    }
    let background = background_limit();
    let limit = background.map_or(retained, |n| n.min(MAX_BYTES));
    let offset = len.saturating_sub(limit as u64);
    let from = offset.saturating_sub(1);
    reader.seek(SeekFrom::Start(from)).map_err(log_error)?;
    let mut bytes = vec![0; (len - from) as usize];
    reader.read_exact(&mut bytes).map_err(log_error)?;
    let start = if offset == 0 {
        0
    } else {
        1 + bytes[1..].iter().take_while(|b| **b & 0xc0 == 0x80).count()
    };
    let tail = String::from_utf8_lossy(&bytes[start..]);
    let visible = if background.is_some() {
        let cut = tail
            .strip_suffix('\n')
            .unwrap_or(&tail)
            .rmatch_indices('\n')
            .nth(MAX_LINES - 1)
            .map_or(0, |(i, _)| i + 1);
        &tail[cut..]
    } else {
        let clipped = if start > 0 && bytes[start - 1] != b'\n' {
            tail.split_once('\n')
                .map(|(_, rest)| rest)
                .filter(|rest| !rest.trim().is_empty())
        } else {
            None
        };
        foreground_tail(clipped.unwrap_or(&tail))
    };
    let truncated = visible.len() < tail.len() || offset > 0;
    let mut text = visible.to_owned();
    let mut full_output_error = None;
    if managed_path.is_some() && (background.is_some() || truncated) {
        log.retain();
        keep = true;
        if background.is_none() {
            text.push_str(&format!("\n[Full output: {}]", path.display()));
        }
    } else if truncated {
        drop(reader);
        match save_log(log, &path, len) {
            Ok(()) => {
                keep = true;
                if background.is_none() {
                    text.push_str(&format!("\n[Full output: {}]", path.display()));
                }
            }
            Err(error) => {
                if background.is_none() {
                    text.push_str(&format!("\n[Full output unavailable: {error}]"));
                }
                full_output_error = Some(error.to_string());
            }
        }
    }
    let mut details = json!({"exitCode":status.as_ref().ok().and_then(|s|s.code()),"truncated":truncated,"fullOutputPath":keep.then_some(&path)});
    if let Some(error) = full_output_error {
        details["fullOutputError"] = Value::String(error);
    }
    if background.is_some() {
        let failure = match status {
            Err(error) => Some(error.to_string()),
            Ok(status) if !status.success() => Some(status.to_string()),
            Ok(_) => None,
        };
        if let Some(error) = &failure {
            details["error"] = json!(error);
        }
        return Ok(json!({"text":text,"details":details,"isError":failure.is_some()}));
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
    Ok(json!({"text":text,"details":details}))
}
