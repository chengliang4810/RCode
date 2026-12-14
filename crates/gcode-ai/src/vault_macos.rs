use super::{Error, Result};
use std::{ffi::c_void, path::Path, ptr::null_mut};

type Ref = *mut c_void;
const SERVICE: &[u8] = b"com.jimuqu.gcode.model";
#[link(name = "Security", kind = "framework")]
extern "C" {
    fn SecKeychainAddGenericPassword(
        chain: Ref,
        service_len: u32,
        service: *const u8,
        account_len: u32,
        account: *const u8,
        len: u32,
        data: *const u8,
        item: *mut Ref,
    ) -> i32;
    fn SecKeychainFindGenericPassword(
        chain: Ref,
        service_len: u32,
        service: *const u8,
        account_len: u32,
        account: *const u8,
        len: *mut u32,
        data: *mut Ref,
        item: *mut Ref,
    ) -> i32;
    fn SecKeychainItemFreeContent(attrs: Ref, data: Ref) -> i32;
    fn SecKeychainItemDelete(item: Ref) -> i32;
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(item: Ref);
}
pub(super) fn store(_: &Path, id: &str, bytes: &[u8]) -> Result<()> {
    let len = u32::try_from(bytes.len()).map_err(|_| Error::Invalid)?;
    let status = unsafe {
        SecKeychainAddGenericPassword(
            null_mut(),
            SERVICE.len() as u32,
            SERVICE.as_ptr(),
            id.len() as u32,
            id.as_ptr(),
            len,
            bytes.as_ptr(),
            null_mut(),
        )
    };
    if status != 0 {
        return Err(Error::Vault);
    }
    Ok(())
}
pub(super) fn load(_: &Path, id: &str) -> Result<Vec<u8>> {
    let mut len = 0;
    let mut data = null_mut();
    unsafe {
        let status = SecKeychainFindGenericPassword(
            null_mut(),
            SERVICE.len() as u32,
            SERVICE.as_ptr(),
            id.len() as u32,
            id.as_ptr(),
            &mut len,
            &mut data,
            null_mut(),
        );
        if status != 0 || data.is_null() {
            return Err(Error::Vault);
        }
        let result = std::slice::from_raw_parts(data.cast::<u8>(), len as usize).to_vec();
        SecKeychainItemFreeContent(null_mut(), data);
        Ok(result)
    }
}
pub(super) fn remove(_: &Path, id: &str) -> Result<()> {
    let mut item = null_mut();
    unsafe {
        let status = SecKeychainFindGenericPassword(
            null_mut(),
            SERVICE.len() as u32,
            SERVICE.as_ptr(),
            id.len() as u32,
            id.as_ptr(),
            null_mut(),
            null_mut(),
            &mut item,
        );
        if status == -25300 {
            return Ok(());
        }
        if status != 0 || item.is_null() {
            return Err(Error::Vault);
        }
        let status = SecKeychainItemDelete(item);
        CFRelease(item);
        if status != 0 {
            return Err(Error::Vault);
        }
    }
    Ok(())
}
