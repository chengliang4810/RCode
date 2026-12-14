use super::Size;
use std::{
    ffi::{c_int, c_ulong, c_void},
    fs::File,
    io,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::process::CommandExt,
    },
    path::Path,
    process::{Child, Command},
    ptr::null_mut,
};

#[repr(C)]
struct WindowSize {
    rows: u16,
    cols: u16,
    width: u16,
    height: u16,
}
impl From<Size> for WindowSize {
    fn from(size: Size) -> Self {
        Self {
            rows: size.rows,
            cols: size.cols,
            width: 0,
            height: 0,
        }
    }
}

unsafe extern "C" {
    fn openpty(
        master: *mut c_int,
        slave: *mut c_int,
        name: *mut i8,
        termios: *mut c_void,
        size: *mut WindowSize,
    ) -> c_int;
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    fn setsid() -> c_int;
    fn kill(pid: c_int, signal: c_int) -> c_int;
}
const TIOCSCTTY: c_ulong = 0x20007461;
const TIOCSWINSZ: c_ulong = 0x80087467;
const F_SETFD: c_int = 2;
const FD_CLOEXEC: c_int = 1;

pub struct Process {
    control: File,
    child: Child,
    finished: bool,
}

impl Process {
    pub fn resize(&self, size: Size) -> io::Result<()> {
        let window = WindowSize::from(size);
        if unsafe { ioctl(self.control.as_raw_fd(), TIOCSWINSZ, &window) } == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub fn exited(&mut self) -> bool {
        self.finished = matches!(self.child.try_wait(), Ok(Some(_)));
        self.finished
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        unsafe {
            kill(-(self.child.id() as i32), 1);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn spawn(cwd: &Path, size: Size) -> io::Result<(Process, File, File)> {
    let (mut master, mut slave) = (-1, -1);
    if unsafe {
        openpty(
            &mut master,
            &mut slave,
            null_mut(),
            null_mut(),
            &mut size.into(),
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    let master = unsafe { File::from_raw_fd(master) };
    let slave = unsafe { File::from_raw_fd(slave) };
    for fd in [master.as_raw_fd(), slave.as_raw_fd()] {
        if unsafe { fcntl(fd, F_SETFD, FD_CLOEXEC) } < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    let reader = master.try_clone()?;
    let writer = master.try_clone()?;
    let shell = std::env::var_os("SHELL")
        .filter(|s| Path::new(s).is_absolute())
        .unwrap_or_else(|| "/bin/zsh".into());
    let mut command = Command::new(shell);
    command
        .arg("-l")
        .current_dir(cwd)
        .env("TERM", "xterm-256color")
        .stdin(slave.try_clone()?)
        .stdout(slave.try_clone()?)
        .stderr(slave);
    unsafe {
        command.pre_exec(|| {
            if setsid() == -1 || ioctl(0, TIOCSCTTY, 0) < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = command.spawn()?;
    Ok((
        Process {
            control: master,
            child,
            finished: false,
        },
        reader,
        writer,
    ))
}
