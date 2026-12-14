use std::{
    io::{self, Read, Write},
    path::Path,
    sync::mpsc::{self, SyncSender},
    thread,
    time::Duration,
};

#[derive(Clone, Copy)]
pub struct Size {
    cols: u16,
    rows: u16,
}

impl Size {
    pub fn new(cols: u64, rows: u64) -> Self {
        Self {
            cols: cols.clamp(1, 1000) as u16,
            rows: rows.clamp(1, 1000) as u16,
        }
    }
}

pub struct Session {
    input: SyncSender<String>,
    resize: SyncSender<Size>,
}

pub enum Event {
    Data(String),
    Closed,
}

impl Session {
    pub fn start(
        cwd: &Path,
        size: Size,
        emit: impl Fn(Event) + Send + 'static,
    ) -> io::Result<Self> {
        let (mut process, reader, mut writer) = platform::spawn(cwd, size)?;
        let (input, commands) = mpsc::sync_channel::<String>(32);
        let (resize, sizes) = mpsc::sync_channel(16);
        #[cfg(windows)]
        let keep_stdin_open = input.clone();
        #[cfg(windows)]
        let (mut started, attached) = {
            let (tx, rx) = mpsc::channel();
            (Some(tx), rx)
        };
        thread::Builder::new()
            .name("pty-output".into())
            .spawn(move || {
                read_output(reader, |text| {
                    #[cfg(windows)]
                    if let Some(tx) = started.take() {
                        let _ = tx.send(());
                    }
                    emit(Event::Data(text));
                });
                emit(Event::Closed);
            })?;
        // The shell can stop reading stdin. Closing a tab must still release its PTY.
        thread::Builder::new()
            .name("pty-input".into())
            .spawn(move || {
                for text in commands {
                    if writer.write_all(text.as_bytes()).is_err() {
                        break;
                    }
                }
            })?;
        thread::Builder::new()
            .name("pty-control".into())
            .spawn(move || {
                while !process.exited() {
                    match sizes.recv_timeout(Duration::from_millis(250)) {
                        Ok(size) => {
                            if process.resize(size).is_err() {
                                break;
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            #[cfg(windows)]
                            {
                                // ConPTY can hang if stdin or the console closes while cmd attaches.
                                let _ = attached.recv_timeout(Duration::from_secs(1));
                                drop(keep_stdin_open);
                            }
                            break;
                        }
                    }
                }
            })?;
        Ok(Self { input, resize })
    }

    pub fn input(&self, input: String) -> Result<(), &'static str> {
        if input.len() > 1024 * 1024 {
            return Err("terminal_input_too_large");
        }
        Self::send(&self.input, input)
    }

    pub fn resize(&self, size: Size) -> Result<(), &'static str> {
        Self::send(&self.resize, size)
    }

    fn send<T>(sender: &SyncSender<T>, action: T) -> Result<(), &'static str> {
        sender.try_send(action).map_err(|err| match err {
            mpsc::TrySendError::Full(_) => "terminal_busy",
            mpsc::TrySendError::Disconnected(_) => "terminal_closed",
        })
    }
}

fn read_output(mut reader: impl Read, mut emit: impl FnMut(String)) {
    let mut bytes = [0u8; 16384];
    let mut buffered = 0;
    loop {
        match reader.read(&mut bytes[buffered..]) {
            Ok(0) => break,
            Ok(n) => buffered += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
        let mut offset = 0;
        let mut data = String::new();
        while offset < buffered {
            match std::str::from_utf8(&bytes[offset..buffered]) {
                Ok(text) => {
                    data.push_str(text);
                    offset = buffered;
                }
                Err(err) => {
                    let valid = offset + err.valid_up_to();
                    data.push_str(std::str::from_utf8(&bytes[offset..valid]).unwrap());
                    offset = valid;
                    let Some(length) = err.error_len() else { break };
                    data.push(char::REPLACEMENT_CHARACTER);
                    offset += length;
                }
            }
        }
        if !data.is_empty() {
            emit(data);
        }
        bytes.copy_within(offset..buffered, 0);
        buffered -= offset;
    }
    if buffered != 0 {
        emit(char::REPLACEMENT_CHARACTER.to_string());
    }
}

#[cfg(windows)]
#[path = "pty_windows.rs"]
mod platform;
#[cfg(target_os = "macos")]
#[path = "pty_macos.rs"]
mod platform;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_accepts_input_and_exits_after_resize() {
        let (tx, rx) = mpsc::channel();
        let session = Session::start(&std::env::temp_dir(), Size::new(100, 24), move |ev| {
            let _ = tx.send(ev);
        })
        .unwrap();
        session.resize(Size::new(84, 32)).unwrap();
        #[cfg(windows)]
        session.input("set /a 112233+331122\r".into()).unwrap();
        #[cfg(target_os = "macos")]
        session.input("echo $((112233+331122))\n".into()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(12);
        let mut output = String::new();
        while !output.contains("443355") {
            match rx
                .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
                .unwrap()
            {
                Event::Data(text) => output.push_str(&text),
                Event::Closed => panic!("shell exited before processing input"),
            }
        }
        session.input("exit\r".into()).unwrap();
        while let Event::Data(_) = rx
            .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            .unwrap()
        {}
    }

    #[test]
    fn utf8_survives_a_read_boundary() {
        let text = format!("{}终端", "a".repeat(16383));
        let mut result = String::new();
        read_output(text.as_bytes(), |data| result.push_str(&data));
        assert_eq!(result, text);
    }

    #[test]
    fn invalid_project_directory_does_not_spawn_a_fallback_shell() {
        let invalid = std::env::current_exe().unwrap().join("missing");
        assert!(Session::start(&invalid, Size::new(80, 24), |_| {}).is_err());
    }

    #[test]
    fn dropping_a_tab_closes_the_shell() {
        let (tx, rx) = mpsc::channel();
        let session = Session::start(&std::env::temp_dir(), Size::new(80, 25), move |ev| {
            let _ = tx.send(ev);
        })
        .unwrap();
        drop(session);
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        while let Event::Data(_) = rx
            .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            .unwrap()
        {}
    }
}
