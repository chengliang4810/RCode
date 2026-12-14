use super::Size;
use std::{
    ffi::{OsStr, c_void},
    io::{self, PipeReader, PipeWriter, pipe},
    mem::{size_of, zeroed},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
    },
    path::Path,
    ptr::{null, null_mut},
};

#[repr(C)]
struct StartupInfoEx {
    cb: u32,
    reserved: *mut u16,
    desktop: *mut u16,
    title: *mut u16,
    geometry: [u32; 7],
    flags: u32,
    show: u16,
    reserved_count: u16,
    reserved_bytes: *mut u8,
    std_handles: [RawHandle; 3],
    attributes: *mut c_void,
}

#[repr(C)]
struct ProcessInfo {
    process: RawHandle,
    thread: RawHandle,
    pid: u32,
    tid: u32,
}

#[repr(C)]
struct Coord(i16, i16);

impl From<Size> for Coord {
    fn from(s: Size) -> Self {
        Self(s.cols as i16, s.rows as i16)
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreatePseudoConsole(
        size: Coord,
        input: RawHandle,
        output: RawHandle,
        flags: u32,
        console: *mut isize,
    ) -> i32;
    fn ResizePseudoConsole(console: isize, size: Coord) -> i32;
    fn ClosePseudoConsole(console: isize);
    fn InitializeProcThreadAttributeList(
        list: *mut c_void,
        count: u32,
        flags: u32,
        length: *mut usize,
    ) -> i32;
    fn UpdateProcThreadAttribute(
        list: *mut c_void,
        flags: u32,
        key: usize,
        value: *mut c_void,
        length: usize,
        old: *mut c_void,
        written: *mut usize,
    ) -> i32;
    fn DeleteProcThreadAttributeList(list: *mut c_void);
    fn CreateProcessW(
        app: *const u16,
        cmd: *mut u16,
        process: *const c_void,
        thread: *const c_void,
        inherit: i32,
        flags: u32,
        env: *const c_void,
        dir: *const u16,
        info: *const StartupInfoEx,
        child: *mut ProcessInfo,
    ) -> i32;
    fn WaitForSingleObject(handle: RawHandle, timeout: u32) -> u32;
}

struct Console(isize);
impl Drop for Console {
    fn drop(&mut self) {
        unsafe {
            ClosePseudoConsole(self.0);
        }
    }
}

struct Attributes(Vec<usize>);
impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe {
            DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast());
        }
    }
}

pub struct Process {
    console: Console,
    child: OwnedHandle,
}

impl Process {
    pub fn resize(&self, size: Size) -> io::Result<()> {
        check_status(unsafe { ResizePseudoConsole(self.console.0, size.into()) })
    }

    pub fn exited(&mut self) -> bool {
        unsafe { WaitForSingleObject(self.child.as_raw_handle(), 0) == 0 }
    }
}

fn check_status(status: i32) -> io::Result<()> {
    if status < 0 {
        Err(io::Error::from_raw_os_error(status & 0xffff))
    } else {
        Ok(())
    }
}

fn wide(text: &OsStr) -> io::Result<Vec<u16>> {
    let mut chars: Vec<_> = text.encode_wide().collect();
    if chars.contains(&0) {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    chars.push(0);
    Ok(chars)
}

pub fn spawn(cwd: &Path, size: Size) -> io::Result<(Process, PipeReader, PipeWriter)> {
    let (input, writer) = pipe()?;
    let (reader, output) = pipe()?;
    let mut handle = 0;
    check_status(unsafe {
        CreatePseudoConsole(
            size.into(),
            input.as_raw_handle(),
            output.as_raw_handle(),
            0,
            &mut handle,
        )
    })?;
    let console = Console(handle);
    drop(input);
    drop(output);

    let mut length = 0;
    unsafe {
        InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut length);
    }
    if length == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut storage = vec![0usize; length.div_ceil(size_of::<usize>())];
    if unsafe { InitializeProcThreadAttributeList(storage.as_mut_ptr().cast(), 1, 0, &mut length) }
        == 0
    {
        return Err(io::Error::last_os_error());
    }
    let mut attributes = Attributes(storage);
    let mut startup: StartupInfoEx = unsafe { zeroed() };
    const STARTF_USESTDHANDLES: u32 = 0x100;
    // A GUI launched by a redirected parent must not pass those pipes to the shell.
    startup.flags = STARTF_USESTDHANDLES;
    startup.cb = size_of::<StartupInfoEx>() as u32;
    startup.attributes = attributes.0.as_mut_ptr().cast();
    const PSEUDOCONSOLE: usize = 0x20016;
    if unsafe {
        UpdateProcThreadAttribute(
            startup.attributes,
            0,
            PSEUDOCONSOLE,
            handle as *mut c_void,
            size_of::<isize>(),
            null_mut(),
            null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let dir = wide(cwd.as_os_str())?;
    let shell =
        std::env::var_os("SystemRoot").ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let app = wide(
        Path::new(&shell)
            .join("System32")
            .join("cmd.exe")
            .as_os_str(),
    )?;
    let mut cmd = wide(OsStr::new("cmd.exe /D"))?;
    let mut process: ProcessInfo = unsafe { zeroed() };
    const EXTENDED_STARTUPINFO_PRESENT: u32 = 0x80000;
    if unsafe {
        CreateProcessW(
            app.as_ptr(),
            cmd.as_mut_ptr(),
            null(),
            null(),
            0,
            EXTENDED_STARTUPINFO_PRESENT,
            null(),
            dir.as_ptr(),
            &startup,
            &mut process,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let child = unsafe { OwnedHandle::from_raw_handle(process.process) };
    drop(unsafe { OwnedHandle::from_raw_handle(process.thread) });
    Ok((Process { console, child }, reader, writer))
}
