//! Local font families only. No font files or paths cross the desktop bridge.
use std::collections::BTreeSet;

pub fn families() -> Vec<String> {
    let mut names = BTreeSet::new();
    enumerate(&mut names);
    names
        .into_iter()
        .filter(|name| {
            !name.is_empty()
                && !name.starts_with(['@', '.'])
                && !name.contains([',', '"', '\'', '\\'])
                && !name.chars().any(char::is_control)
        })
        .collect()
}

#[cfg(target_os = "windows")]
fn enumerate(names: &mut BTreeSet<String>) {
    use windows_sys::Win32::Graphics::Gdi::{
        EnumFontFamiliesExW, GetDC, ReleaseDC, DEFAULT_CHARSET, LOGFONTW, TEXTMETRICW,
    };
    unsafe extern "system" fn collect(
        face: *const LOGFONTW,
        _: *const TEXTMETRICW,
        _: u32,
        data: isize,
    ) -> i32 {
        // GDI invokes the callback synchronously and owns the face for the duration of the call.
        let family = unsafe { &(*face).lfFaceName };
        let len = family
            .iter()
            .position(|&ch| ch == 0)
            .unwrap_or(family.len());
        if let Ok(name) = String::from_utf16(&family[..len]) {
            unsafe { &mut *(data as *mut BTreeSet<String>) }.insert(name);
        }
        1
    }
    let query = LOGFONTW {
        lfCharSet: DEFAULT_CHARSET,
        ..Default::default()
    };
    // The screen DC is acquired and released on this same worker thread.
    unsafe {
        let dc = GetDC(std::ptr::null_mut());
        if !dc.is_null() {
            EnumFontFamiliesExW(dc, &query, Some(collect), names as *mut _ as isize, 0);
            ReleaseDC(std::ptr::null_mut(), dc);
        }
    }
}

#[cfg(target_os = "macos")]
fn enumerate(names: &mut BTreeSet<String>) {
    use objc2::rc::Retained;
    use objc2_foundation::{NSArray, NSString};
    #[link(name = "CoreText", kind = "framework")]
    unsafe extern "C" {
        fn CTFontManagerCopyAvailableFontFamilyNames() -> *mut std::ffi::c_void;
    }
    // The Copy rule returns a retained CFArray of CFStrings, bridged to NSArray<NSString>.
    let ptr = unsafe { CTFontManagerCopyAvailableFontFamilyNames() };
    if let Some(list) = unsafe { Retained::<NSArray<NSString>>::from_raw(ptr.cast()) } {
        for index in 0..list.count() {
            names.insert(list.objectAtIndex(index).to_string());
        }
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn enumerate(_: &mut BTreeSet<String>) {}

#[cfg(all(test, any(target_os = "windows", target_os = "macos")))]
#[test]
fn system_families_are_unique_and_horizontal() {
    let names = families();
    assert!(!names.is_empty());
    assert!(names.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(names.iter().all(|name| !name.starts_with('@')));
}
