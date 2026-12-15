use super::{Error, Result};
use tokio::process::{Child, Command};

#[cfg(windows)]
mod windows {
    use super::*;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
    use std::ptr::null;

    #[repr(C)]
    #[derive(Default)]
    struct ThreadEntry {
        size: u32,
        usage: u32,
        thread_id: u32,
        process_id: u32,
        base_priority: i32,
        delta_priority: i32,
        flags: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(attributes: *const (), name: *const u16) -> RawHandle;
        fn AssignProcessToJobObject(job: RawHandle, child: RawHandle) -> i32;
        fn TerminateJobObject(job: RawHandle, code: u32) -> i32;
        fn CreateToolhelp32Snapshot(flags: u32, process: u32) -> RawHandle;
        fn Thread32First(snapshot: RawHandle, entry: *mut ThreadEntry) -> i32;
        fn Thread32Next(snapshot: RawHandle, entry: *mut ThreadEntry) -> i32;
        fn OpenThread(access: u32, inherit: i32, thread: u32) -> RawHandle;
        fn GetProcessIdOfThread(thread: RawHandle) -> u32;
        fn ResumeThread(thread: RawHandle) -> u32;
    }

    fn owned(raw: RawHandle) -> Result<OwnedHandle> {
        if raw.is_null() || raw as isize == -1 {
            return Err(Error::Connect);
        }
        Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
    }

    fn resume(child: &Child) -> Result<()> {
        const SNAP_THREADS: u32 = 4;
        const QUERY_AND_RESUME: u32 = 0x0800 | 0x0002;
        let pid = child.id().ok_or(Error::Connect)?;
        let snapshot = owned(unsafe { CreateToolhelp32Snapshot(SNAP_THREADS, 0) })?;
        let mut entry = ThreadEntry {
            size: std::mem::size_of::<ThreadEntry>() as u32,
            ..Default::default()
        };
        let mut found = unsafe { Thread32First(snapshot.as_raw_handle(), &mut entry) };
        while found != 0 {
            if entry.process_id == pid {
                let thread = owned(unsafe { OpenThread(QUERY_AND_RESUME, 0, entry.thread_id) })?;
                if unsafe { GetProcessIdOfThread(thread.as_raw_handle()) } == pid
                    && unsafe { ResumeThread(thread.as_raw_handle()) } == 1
                {
                    return Ok(());
                }
                return Err(Error::Connect);
            }
            found = unsafe { Thread32Next(snapshot.as_raw_handle(), &mut entry) };
        }
        Err(Error::Connect)
    }

    pub(crate) struct Group(OwnedHandle);

    pub(crate) fn spawn(command: &mut Command) -> Result<(Group, Child)> {
        const CREATE_SUSPENDED: u32 = 0x00000004;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let group = Group(owned(unsafe { CreateJobObjectW(null(), null()) })?);
        // Bind before the primary thread can launch any descendants.
        let child = command
            .creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW)
            .spawn()
            .map_err(|_| Error::Connect)?;
        let process = child.raw_handle().ok_or(Error::Connect)?;
        if unsafe { AssignProcessToJobObject(group.0.as_raw_handle(), process) } == 0 {
            return Err(Error::Connect);
        }
        resume(&child)?;
        Ok((group, child))
    }

    impl Drop for Group {
        fn drop(&mut self) {
            unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) };
        }
    }
}

#[cfg(windows)]
pub(crate) use windows::{spawn, Group};

#[cfg(unix)]
pub(crate) struct Group(i32);

#[cfg(unix)]
pub(crate) fn spawn(command: &mut Command) -> Result<(Group, Child)> {
    let child = command
        .process_group(0)
        .spawn()
        .map_err(|_| Error::Connect)?;
    let id = child.id().filter(|id| *id > 1).ok_or(Error::Connect)?;
    Ok((Group(id as i32), child))
}

#[cfg(unix)]
impl Drop for Group {
    fn drop(&mut self) {
        extern "C" {
            fn kill(pid: i32, signal: i32) -> i32;
        }
        // Retire the group before reaping its leader while its PID is reserved.
        unsafe { kill(-self.0, 9) };
    }
}
