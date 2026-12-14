use super::{Hook, HookEvent, HookInput};
use std::{
    io,
    path::Path,
    process::Stdio,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::{Child, Command},
    time,
};

async fn read_output(reader: impl AsyncRead + Unpin, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .await?;
    if bytes.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "hook output limit exceeded",
        ));
    }
    Ok(bytes)
}

#[cfg(windows)]
fn shells(command: &str) -> Vec<Command> {
    let script=format!("[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); [Console]::InputEncoding=[Console]::OutputEncoding; $ErrorActionPreference='Stop'; {command}");
    ["pwsh.exe", "powershell.exe"]
        .into_iter()
        .map(|exe| {
            let mut shell = Command::new(exe);
            shell.creation_flags(0x08000000).args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &script,
            ]);
            shell
        })
        .collect()
}

#[cfg(unix)]
fn shells(command: &str) -> Vec<Command> {
    let mut shell = Command::new("/bin/bash");
    shell.process_group(0).args(["-c", command]);
    vec![shell]
}

async fn terminate(child: &mut Child) {
    if let Some(id) = child.id() {
        #[cfg(windows)]
        {
            let _ = Command::new("taskkill.exe")
                .creation_flags(0x08000000)
                .args(["/T", "/F", "/PID", &id.to_string()])
                .output()
                .await;
        }
        #[cfg(unix)]
        unsafe {
            libc::kill(-(id as i32), libc::SIGKILL);
        }
    }
    let _ = child.kill().await;
}

async fn wait_for_cancel(cancel: &AtomicBool) {
    while !cancel.load(Ordering::Acquire) {
        time::sleep(Duration::from_millis(15)).await;
    }
}

async fn exchange(child: &mut Child, payload: Vec<u8>, limit: usize) -> io::Result<String> {
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let write = async move {
        match stdin.write_all(&payload).await {
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
            result => result,
        }
    };
    let (_, stdout, stderr) = tokio::try_join!(
        write,
        read_output(stdout, limit),
        read_output(stderr, limit)
    )?;
    if stdout.len() + stderr.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "hook output limit exceeded",
        ));
    }
    let status = child.wait().await?;
    if !status.success() {
        return Err(io::Error::other(format!("hook exited with {status}")));
    }
    String::from_utf8(stdout)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid hook output encoding"))
}

pub(super) async fn run(
    project: &Path,
    hook: &Hook,
    event: HookEvent,
    input: &HookInput<'_>,
    cancel: &AtomicBool,
) -> io::Result<String> {
    let event = serde_json::to_value(event)?;
    let event = event.as_str().unwrap();
    let mode = input.ponytail.map_or("", |v| v.as_str());
    let payload = serde_json::to_vec(
        &serde_json::json!({"Event":event,"SessionID":input.session_id,"Prompt":input.prompt,"Ponytail":mode}),
    )?;
    for mut shell in shells(&hook.command) {
        let child = shell
            .current_dir(&hook.dir)
            .kill_on_drop(true)
            .env("GCODE_PROJECT_DIR", project)
            .env("GCODE_HOOK_EVENT", event)
            .env("GCODE_SESSION_ID", input.session_id)
            .env("GCODE_PONYTAIL", mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut child = match child {
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            other => other?,
        };
        let result = tokio::select! {
            biased;
            _=wait_for_cancel(cancel)=>Err(io::Error::new(io::ErrorKind::Interrupted,"hook cancelled")),
            _=time::sleep(hook.timeout)=>Err(io::Error::new(io::ErrorKind::TimedOut,"hook timed out")),
            result=exchange(&mut child,payload,hook.max_output)=>result,
        };
        if result.is_err() {
            terminate(&mut child).await;
        }
        return result;
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "hook shell or working directory unavailable",
    ))
}
