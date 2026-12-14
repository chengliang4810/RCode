use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize,
        },
        UI::Shell::SHCreateMemStream,
    },
    core::GUID,
};

type Ptr = *mut c_void;
type Outcome<T> = Result<T, &'static str>;
const FAILED: &str = "speech_recognition_failed";
const UNSUPPORTED: &str = "local_unsupported";
const TIMEOUT: &str = "timeout";
const RECOGNIZERS: &str = r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Speech\Recognizers";

#[link(name = "sapi", kind = "static", modifiers = "-bundle")]
unsafe extern "system" {
    static CLSID_SpInprocRecognizer: GUID;
    static IID_ISpRecognizer: GUID;
    static CLSID_SpObjectTokenCategory: GUID;
    static IID_ISpObjectTokenCategory: GUID;
    static CLSID_SpStream: GUID;
    static IID_ISpStream: GUID;
    static SPDFID_WaveFormatEx: GUID;
    #[cfg(test)]
    static CLSID_SpVoice: GUID;
    #[cfg(test)]
    static IID_ISpVoice: GUID;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LCIDToLocaleName(locale: u32, name: *mut u16, count: i32, flags: u32) -> i32;
    fn GetUserDefaultLangID() -> u16;
}

fn hr(code: i32) -> Outcome<()> {
    if code < 0 { Err(FAILED) } else { Ok(()) }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

static ACTIVE: AtomicBool = AtomicBool::new(false);
struct Permit;
impl Drop for Permit {
    fn drop(&mut self) {
        ACTIVE.store(false, Ordering::Release);
    }
}

pub(super) fn worker<T: Send + 'static>(
    budget: Duration,
    task: impl FnOnce(Instant) -> Outcome<T> + Send + 'static,
) -> Outcome<T> {
    if ACTIVE.swap(true, Ordering::Acquire) {
        return Err("busy");
    }
    let permit = Permit;
    let deadline = Instant::now() + budget;
    let (tx, rx) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("gcode-sapi".into())
        .spawn(move || {
            let result = (|| {
                hr(unsafe { CoInitializeEx(null(), COINIT_MULTITHREADED as u32) })?;
                let _apartment = Apartment;
                task(deadline)
            })();
            drop(permit);
            let _ = tx.send(result);
        })
        .map_err(|_| FAILED)?;
    rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|e| match e {
            mpsc::RecvTimeoutError::Timeout => TIMEOUT,
            mpsc::RecvTimeoutError::Disconnected => FAILED,
        })?
}

struct Object(Ptr);
impl Object {
    fn take(ptr: Ptr) -> Outcome<Self> {
        if ptr.is_null() {
            Err(FAILED)
        } else {
            Ok(Self(ptr))
        }
    }
    unsafe fn create(class: &GUID, interface: &GUID) -> Outcome<Self> {
        let mut p = null_mut();
        hr(unsafe {
            CoCreateInstance(class, null_mut(), CLSCTX_INPROC_SERVER, interface, &mut p)
        })?;
        Self::take(p)
    }
    fn output(f: impl FnOnce(*mut Ptr) -> i32) -> Outcome<Self> {
        let mut p = null_mut();
        hr(f(&mut p))?;
        Self::take(p)
    }
}

// The slot numbers include inherited methods, as in the Windows SDK sapi.h C vtables.
macro_rules! method {
    ($object:expr, $slot:literal, ($($arg:ty),*) -> $ret:ty) => {{
        let table = *($object.0 as *const *const Ptr);
        std::mem::transmute::<Ptr,unsafe extern "system" fn(Ptr,$($arg),*)->$ret>(*table.add($slot))
    }};
    ($object:expr, $slot:literal, ($($arg:ty),*)) => {method!($object,$slot,($($arg),*) -> i32)};
}

impl Drop for Object {
    fn drop(&mut self) {
        unsafe {
            method!(self,2,()->u32)(self.0);
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn string_result(f: impl FnOnce(*mut *mut u16) -> i32) -> Outcome<String> {
    let mut ptr = null_mut();
    hr(f(&mut ptr))?;
    if ptr.is_null() {
        return Err(FAILED);
    }
    unsafe {
        let mut len = 0;
        while *ptr.add(len) != 0 {
            len += 1
        }
        let value = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
        CoTaskMemFree(ptr.cast());
        Ok(value)
    }
}

fn locale(id: u16) -> Option<String> {
    let mut name = [0; 85];
    let n = unsafe { LCIDToLocaleName(id.into(), name.as_mut_ptr(), name.len() as i32, 0) };
    (n > 1).then(|| String::from_utf16_lossy(&name[..n as usize - 1]))
}

fn tokens(category: &str) -> Outcome<Vec<(String, Rc<Object>)>> {
    let mut found = Vec::new();
    unsafe {
        let cat = Object::create(&CLSID_SpObjectTokenCategory, &IID_ISpObjectTokenCategory)?;
        hr(method!(cat, 15, (*const u16, i32))(
            cat.0,
            wide(category).as_ptr(),
            0,
        ))?;
        let list = Object::output(|out| {
            method!(cat, 18, (*const u16, *const u16, *mut Ptr))(cat.0, null(), null(), out)
        })?;
        loop {
            let mut ptr = null_mut();
            let mut count = 0;
            hr(method!(list, 3, (u32, *mut Ptr, *mut u32))(
                list.0, 1, &mut ptr, &mut count,
            ))?;
            if count == 0 {
                break;
            }
            let token = Object::take(ptr)?;
            let Ok(attributes) = Object::output(|out| {
                method!(token, 9, (*const u16, *mut Ptr))(token.0, wide("Attributes").as_ptr(), out)
            }) else {
                continue;
            };
            let Ok(ids) = string_result(|out| {
                method!(attributes, 6, (*const u16, *mut *mut u16))(
                    attributes.0,
                    wide("Language").as_ptr(),
                    out,
                )
            }) else {
                continue;
            };
            let token = Rc::new(token);
            for name in ids
                .split(';')
                .filter_map(|s| locale(u16::from_str_radix(s.trim(), 16).ok()?))
            {
                found.push((name, token.clone()));
            }
        }
    }
    if let Some(preferred) = locale(unsafe { GetUserDefaultLangID() }) {
        let language = preferred.split('-').next();
        found.sort_by_key(|(tag, _)| (tag != &preferred, tag.split('-').next() != language));
    }
    Ok(found)
}

fn language_list(tokens: &[(String, Rc<Object>)]) -> Vec<String> {
    let mut result = Vec::new();
    for (lang, _) in tokens {
        if !result.contains(lang) {
            result.push(lang.clone())
        }
    }
    result
}

pub(super) fn languages() -> Outcome<Vec<String>> {
    Ok(language_list(&tokens(RECOGNIZERS)?))
}

#[repr(C, packed(1))]
struct WaveFormat {
    tag: u16,
    channels: u16,
    samples: u32,
    rate: u32,
    alignment: u16,
    bits: u16,
    extra: u16,
}
fn stream(pcm: &[u8]) -> Outcome<(Object, Object)> {
    let format = WaveFormat {
        tag: 1,
        channels: 1,
        samples: 16000,
        rate: 32000,
        alignment: 2,
        bits: 16,
        extra: 0,
    };
    unsafe {
        let memory = Object::take(SHCreateMemStream(
            if pcm.is_empty() { null() } else { pcm.as_ptr() },
            pcm.len() as u32,
        ))?;
        let stream = Object::create(&CLSID_SpStream, &IID_ISpStream)?;
        hr(method!(stream, 15, (Ptr, *const GUID, *const WaveFormat))(
            stream.0,
            memory.0,
            &SPDFID_WaveFormatEx,
            &format,
        ))?;
        Ok((memory, stream))
    }
}

#[derive(Default)]
#[repr(C)]
struct Event {
    id: u16,
    kind: u16,
    number: u32,
    offset: u64,
    word: usize,
    param: isize,
}
impl Drop for Event {
    fn drop(&mut self) {
        if self.param == 0 {
            return;
        }
        match self.kind {
            1 | 2 => drop(Object(self.param as Ptr)),
            3 | 4 => unsafe { CoTaskMemFree(self.param as Ptr) },
            _ => {}
        }
    }
}

fn check(deadline: Instant, cancel: &AtomicBool) -> Outcome<()> {
    if cancel.load(Ordering::Acquire) {
        return Err("cancelled");
    }
    if Instant::now() >= deadline {
        return Err(TIMEOUT);
    }
    Ok(())
}

fn collect(
    context: &Object,
    deadline: Instant,
    compact: bool,
    cancel: &AtomicBool,
) -> Outcome<String> {
    let mut text = String::new();
    loop {
        check(deadline, cancel)?;
        let mut event = Event::default();
        let mut count = 0;
        unsafe {
            hr(method!(context, 11, (u32, *mut Event, *mut u32))(
                context.0, 1, &mut event, &mut count,
            ))?;
            if count == 0 {
                hr(method!(context, 8, (u32))(context.0, 200))?;
                continue;
            }
            match event.id {
                34 => {
                    hr(event.param as i32)?;
                    return if text.is_empty() {
                        Err("no_speech")
                    } else {
                        Ok(text)
                    };
                }
                38 if event.kind == 2 && event.param != 0 => {
                    let result = std::mem::ManuallyDrop::new(Object(event.param as Ptr));
                    let phrase = string_result(|out| {
                        method!(result, 5, (u32, u32, i32, *mut *mut u16, *mut u8))(
                            result.0,
                            0,
                            u32::MAX,
                            1,
                            out,
                            null_mut(),
                        )
                    })?;
                    if !text.is_empty() && !compact {
                        text.push(' ')
                    }
                    text.push_str(phrase.trim());
                }
                _ => {}
            }
        }
    }
}

pub(super) fn recognize(
    pcm: &[u8],
    language: &str,
    deadline: Instant,
    cancel: &AtomicBool,
) -> Outcome<String> {
    check(deadline, cancel)?;
    let engines = tokens(RECOGNIZERS).map_err(|_| UNSUPPORTED)?;
    let tag = super::match_language(&language_list(&engines), language).ok_or(UNSUPPORTED)?;
    let (_, token) = engines
        .iter()
        .find(|(lang, _)| lang == &tag)
        .ok_or(UNSUPPORTED)?;
    let (_memory, source) = stream(pcm)?;
    unsafe {
        let engine = Object::create(&CLSID_SpInprocRecognizer, &IID_ISpRecognizer)?;
        check(deadline, cancel)?;
        hr(method!(engine, 7, (Ptr))(engine.0, token.0))?;
        hr(method!(engine, 17, (i32))(engine.0, 0))?;
        hr(method!(engine, 9, (Ptr, i32))(engine.0, source.0, 1))?;
        let context = Object::output(|out| method!(engine, 12, (*mut Ptr))(engine.0, out))?;
        hr(method!(context, 7, ())(context.0))?;
        let mask = (1u64 << 30) | (1u64 << 33) | (1u64 << 34) | (1u64 << 38);
        hr(method!(context, 10, (u64, u64))(context.0, mask, mask))?;
        let grammar =
            Object::output(|out| method!(context, 14, (u64, *mut Ptr))(context.0, 1, out))?;
        hr(method!(grammar, 20, (*const u16, i32))(
            grammar.0,
            null(),
            0,
        ))?;
        hr(method!(grammar, 22, (i32))(grammar.0, 1))?;
        check(deadline, cancel)?;
        hr(method!(engine, 17, (i32))(engine.0, 2))?;
        let result = collect(
            &context,
            deadline,
            tag.starts_with("zh") || tag.starts_with("ja"),
            cancel,
        );
        method!(engine, 17, (i32))(engine.0, 3);
        result
    }
}

#[cfg(test)]
pub(super) fn sample() -> Outcome<Vec<u8>> {
    let voices = tokens(r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Speech\Voices")?;
    let (_, token) = voices
        .iter()
        .find(|(lang, _)| lang == "zh-CN")
        .ok_or(UNSUPPORTED)?;
    let (memory, output) = stream(&[])?;
    unsafe {
        let voice = Object::create(&CLSID_SpVoice, &IID_ISpVoice)?;
        hr(method!(voice, 13, (Ptr, i32))(voice.0, output.0, 0))?;
        hr(method!(voice, 18, (Ptr))(voice.0, token.0))?;
        hr(method!(voice, 20, (*const u16, u32, *mut u32))(
            voice.0,
            wide("打开文件").as_ptr(),
            16,
            null_mut(),
        ))?;
        drop(voice);
        hr(method!(memory, 5, (i64, u32, *mut u64))(
            memory.0,
            0,
            0,
            null_mut(),
        ))?;
        let mut data = vec![0u8; 160000];
        let mut count = 0;
        hr(method!(memory, 3, (*mut u8, u32, *mut u32))(
            memory.0,
            data.as_mut_ptr(),
            data.len() as u32,
            &mut count,
        ))?;
        data.truncate(count as usize);
        Ok(data)
    }
}
