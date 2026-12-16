#[cfg(windows)]
use std::io::Error;
#[cfg(unix)]
use std::{fs, path::PathBuf};
use std::{
    fs::{File, OpenOptions},
    io::{ErrorKind, Read, Result},
    path::Path,
};

pub struct StagedFile {
    file: File,
    #[cfg(unix)]
    path: PathBuf,
    #[cfg(windows)]
    published: bool,
    #[cfg(windows)]
    delete_on_close: bool,
}

impl StagedFile {
    pub fn create(path: &Path) -> Result<Self> {
        Self::open_new(path, false)
    }

    pub fn create_upload(path: &Path) -> Result<Self> {
        Self::open_new(path, true)
    }

    fn open_new(path: &Path, delete_on_close: bool) -> Result<Self> {
        let mut options = OpenOptions::new();
        options.create_new(true).read(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            let _ = delete_on_close;
            options.mode(0o600);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const DELETE: u32 = 0x10000;
            const GENERIC_READ_WRITE: u32 = 0xc0000000;
            const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x04000000;
            if delete_on_close {
                options.custom_flags(FILE_FLAG_DELETE_ON_CLOSE);
            }
            options
                .share_mode(1)
                .access_mode(GENERIC_READ_WRITE | DELETE);
        }

        Ok(Self {
            file: options.open(path)?,
            #[cfg(unix)]
            path: path.to_owned(),
            #[cfg(windows)]
            published: false,
            #[cfg(windows)]
            delete_on_close,
        })
    }

    pub fn file(&mut self) -> &mut File {
        &mut self.file
    }

    // Managed commands expose the same exclusively created file while still running.
    pub(crate) fn retain(mut self) {
        #[cfg(windows)]
        {
            self.published = true;
        }
        #[cfg(unix)]
        {
            self.path.clear();
        }
    }

    pub fn publish_new(
        self,
        target: &Path,
        verify_unlocked: impl FnOnce(&mut File) -> Result<()>,
    ) -> Result<()> {
        self.publish(target, false, verify_unlocked, || Ok(()))
    }

    pub(crate) fn publish(
        self,
        target: &Path,
        replace: bool,
        verify_unlocked: impl FnOnce(&mut File) -> Result<()>,
        validate: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        #[cfg(windows)]
        {
            let _ = verify_unlocked;
            validate()?;
            let mut staged = self;
            staged.commit(target, replace)
        }
        #[cfg(unix)]
        {
            use std::io::Seek;
            let mut stage = self;
            stage.file.rewind()?;
            verify_unlocked(&mut stage.file)?;
            validate()?;
            if !same_file(&stage.path, &stage.file)? {
                return Err(ErrorKind::InvalidData.into());
            }
            if replace {
                fs::rename(&stage.path, target)
            } else {
                fs::hard_link(&stage.path, target)
            }
        }
    }
}

#[cfg(unix)]
fn same_file(path: &Path, file: &File) -> Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let current = path.symlink_metadata()?;
    let held = file.metadata()?;
    Ok(current.is_file() && current.dev() == held.dev() && current.ino() == held.ino())
}

#[cfg(unix)]
impl Drop for StagedFile {
    fn drop(&mut self) {
        if same_file(&self.path, &self.file).unwrap_or(false) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

pub(crate) fn verify(file: &mut File, expected: &[u8]) -> Result<()> {
    let mut buf = [0; 16384];
    for chunk in expected.chunks(buf.len()) {
        file.read_exact(&mut buf[..chunk.len()])?;
        if &buf[..chunk.len()] != chunk {
            return Err(ErrorKind::InvalidData.into());
        }
    }
    if file.read(&mut buf[..1])? != 0 {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(())
}

pub(crate) fn remove_checked(path: &Path, expected: &[u8]) -> Result<()> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x00200000;
        options
            .share_mode(1)
            .access_mode(0x80010000)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let mut file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(ErrorKind::InvalidData.into());
    }
    verify(&mut file, expected)?;
    #[cfg(windows)]
    {
        windows::delete(&file)
    }
    #[cfg(unix)]
    {
        if !same_file(path, &file)? {
            return Err(ErrorKind::InvalidData.into());
        }
        fs::remove_file(path)
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::{
        ffi::c_void,
        mem::{offset_of, size_of, size_of_val},
        os::windows::{ffi::OsStrExt, io::AsRawHandle},
    };

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetFileInformationByHandle(
            handle: *mut c_void,
            class: i32,
            buffer: *mut c_void,
            length: u32,
        ) -> i32;
    }

    #[repr(C)]
    struct Rename {
        flags: u32,
        root: usize,
        bytes: u32,
        name: [u16; 1],
    }

    impl StagedFile {
        pub(crate) fn replace_snapshot(mut self, target: &Path) -> Result<()> {
            for delay in [5, 15, 40, 80] {
                match self.commit(target, true) {
                    Err(e) if matches!(e.raw_os_error(), Some(5 | 32)) => {
                        std::thread::sleep(std::time::Duration::from_millis(delay));
                    }
                    result => return result,
                }
            }
            self.commit(target, true)
        }

        pub(super) fn commit(&mut self, target: &Path, replace: bool) -> Result<()> {
            let name = target.as_os_str().encode_wide().collect::<Vec<_>>();
            let bytes = size_of_val(name.as_slice());
            let length = u32::try_from(size_of::<Rename>() + bytes)
                .map_err(|_| crate::invalid("invalid target name"))?;
            let mut data = vec![0usize; (length as usize).div_ceil(size_of::<usize>())];
            let rename = data.as_mut_ptr().cast::<Rename>();
            let ok = unsafe {
                (*rename).flags = u32::from(replace);
                (*rename).bytes = bytes as u32;
                let dest = rename
                    .cast::<u8>()
                    .add(offset_of!(Rename, name))
                    .cast::<u16>();
                std::ptr::copy_nonoverlapping(name.as_ptr(), dest, name.len());
                if self.delete_on_close {
                    clear_delete_on_close(&self.file)?;
                }
                SetFileInformationByHandle(self.file.as_raw_handle(), 3, rename.cast(), length)
            };
            if ok == 0 {
                return Err(Error::last_os_error());
            }
            self.published = true;
            Ok(())
        }
    }

    fn clear_delete_on_close(file: &File) -> Result<()> {
        const FILE_DISPOSITION_INFO_EX: i32 = 21;
        const FILE_DISPOSITION_ON_CLOSE: u32 = 8;
        set_disposition(file, FILE_DISPOSITION_INFO_EX, FILE_DISPOSITION_ON_CLOSE)
    }

    pub(super) fn delete(file: &File) -> Result<()> {
        set_disposition(file, 4, 1)
    }

    fn set_disposition(file: &File, class: i32, mut flags: u32) -> Result<()> {
        let ok = unsafe {
            SetFileInformationByHandle(
                file.as_raw_handle(),
                class,
                (&mut flags as *mut u32).cast(),
                size_of::<u32>() as u32,
            )
        };
        if ok == 0 {
            return Err(Error::last_os_error());
        }
        Ok(())
    }
    impl Drop for StagedFile {
        fn drop(&mut self) {
            if !self.published {
                let _ = delete(&self.file);
            }
        }
    }
}
