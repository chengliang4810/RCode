use super::{Error, Result};
use std::{
    ffi::c_void,
    fs::{self, File},
    io::{Read, Write},
    path::Path,
    ptr::{null, null_mut},
};

#[repr(C)]
struct Data {
    len: u32,
    bytes: *mut u8,
}
#[link(name = "Crypt32")]
extern "system" {
    fn CryptProtectData(
        input: *const Data,
        label: *const u16,
        entropy: *const Data,
        reserved: *const c_void,
        prompt: *const c_void,
        flags: u32,
        out: *mut Data,
    ) -> i32;
    fn CryptUnprotectData(
        input: *const Data,
        label: *mut *mut u16,
        entropy: *const Data,
        reserved: *const c_void,
        prompt: *const c_void,
        flags: u32,
        out: *mut Data,
    ) -> i32;
}
#[link(name = "Kernel32")]
extern "system" {
    fn LocalFree(ptr: *mut c_void) -> *mut c_void;
}
fn transform(data: &[u8], id: &str, protect: bool) -> Result<Vec<u8>> {
    fn blob(bytes: &[u8]) -> Result<Data> {
        Ok(Data {
            len: u32::try_from(bytes.len()).map_err(|_| Error::Vault)?,
            bytes: bytes.as_ptr().cast_mut(),
        })
    }
    let input = blob(data)?;
    let name = format!("gcode-model-{id}");
    let entropy = blob(name.as_bytes())?;
    let mut out = Data {
        len: 0,
        bytes: null_mut(),
    };
    const NO_UI: u32 = 1;
    unsafe {
        let ok = if protect {
            CryptProtectData(&input, null(), &entropy, null(), null(), NO_UI, &mut out)
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                &entropy,
                null(),
                null(),
                NO_UI,
                &mut out,
            )
        };
        if ok == 0 || out.bytes.is_null() {
            return Err(Error::Vault);
        }
        let bytes = std::slice::from_raw_parts_mut(out.bytes, out.len as usize);
        let result = bytes.to_vec();
        for byte in bytes {
            std::ptr::write_volatile(byte, 0)
        }
        LocalFree(out.bytes.cast());
        Ok(result)
    }
}
pub(super) fn store(root: &Path, id: &str, bytes: &[u8]) -> Result<()> {
    let data = transform(bytes, id, true)?;
    if data.len() > 128 * 1024 {
        return Err(Error::Invalid);
    }
    let path = root.join(format!("model-{id}.dpapi"));
    let mut file = File::create_new(&path).map_err(|_| Error::Vault)?;
    if file.write_all(&data).and_then(|_| file.sync_all()).is_err() {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(Error::Vault);
    }
    Ok(())
}
pub(super) fn load(root: &Path, id: &str) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    File::open(root.join(format!("model-{id}.dpapi")))
        .map_err(|_| Error::Vault)?
        .take(128 * 1024 + 1)
        .read_to_end(&mut data)
        .map_err(|_| Error::Vault)?;
    if data.len() > 128 * 1024 {
        return Err(Error::Vault);
    }
    transform(&data, id, false)
}
pub(super) fn remove(root: &Path, id: &str) -> Result<()> {
    match fs::remove_file(root.join(format!("model-{id}.dpapi"))) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(Error::Vault),
    }
}
