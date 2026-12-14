use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, Read, Result, Seek, SeekFrom},
    path::Path,
};

#[derive(PartialEq)]
struct Version {
    size: u64,
    identity: [u64; 2],
    times: [u64; 4],
}

#[cfg(unix)]
fn version(file: &File) -> Result<Version> {
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata()?;
    Ok(Version {
        size: meta.len(),
        identity: [meta.dev(), meta.ino()],
        times: [
            meta.mtime() as u64,
            meta.mtime_nsec() as u64,
            meta.ctime() as u64,
            meta.ctime_nsec() as u64,
        ],
    })
}

#[cfg(windows)]
fn version(file: &File) -> Result<Version> {
    use std::{ffi::c_void, os::windows::io::AsRawHandle};
    #[repr(C)]
    #[derive(Default)]
    struct FileInfo {
        attributes: u32,
        creation: [u32; 2],
        access: [u32; 2],
        write: [u32; 2],
        volume: u32,
        size_high: u32,
        size_low: u32,
        links: u32,
        index_high: u32,
        index_low: u32,
    }
    #[repr(C)]
    #[derive(Default)]
    struct BasicInfo {
        creation: u64,
        access: u64,
        write: u64,
        change: u64,
        attributes: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandle(handle: *mut c_void, info: *mut FileInfo) -> i32;
        fn GetFileInformationByHandleEx(
            handle: *mut c_void,
            class: i32,
            info: *mut c_void,
            size: u32,
        ) -> i32;
    }
    let handle = file.as_raw_handle();
    let mut info = FileInfo::default();
    let mut basic = BasicInfo::default();
    // File identity and change time are not exposed by stable Windows MetadataExt.
    if unsafe { GetFileInformationByHandle(handle, &mut info) } == 0
        || unsafe {
            GetFileInformationByHandleEx(
                handle,
                0,
                (&mut basic as *mut BasicInfo).cast(),
                size_of::<BasicInfo>() as u32,
            )
        } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let join = |high: u32, low: u32| (u64::from(high) << 32) | u64::from(low);
    Ok(Version {
        size: join(info.size_high, info.size_low),
        identity: [info.volume.into(), join(info.index_high, info.index_low)],
        times: [basic.creation, basic.write, basic.change, 0],
    })
}

pub struct DownloadFile {
    file: File,
    version: Version,
}

impl DownloadFile {
    pub(super) fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let version = version(&file)?;
        Ok(Self { file, version })
    }
    pub(super) fn size(&self) -> u64 {
        self.version.size
    }
    pub(super) fn etag(&self) -> String {
        let mut hash = Sha256::new();
        hash.update(self.version.size.to_be_bytes());
        for n in self.version.identity.into_iter().chain(self.version.times) {
            hash.update(n.to_be_bytes());
        }
        let digest = hash.finalize();
        let mut tag = String::with_capacity(66);
        tag.push('"');
        for byte in digest {
            use std::fmt::Write;
            write!(tag, "{byte:02x}").unwrap();
        }
        tag.push('"');
        tag
    }
}

impl Read for DownloadFile {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        let n = self.file.read(buf)?;
        if version(&self.file)? != self.version {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "file changed during download",
            ));
        }
        Ok(n)
    }
}

impl Seek for DownloadFile {
    fn seek(&mut self, pos: SeekFrom) -> Result<u64> {
        self.file.seek(pos)
    }
}
