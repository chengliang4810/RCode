use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self as channel, Receiver, SyncSender},
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc;
use windows_sys::{
    Win32::{
        Graphics::{
            Gdi::*,
            GdiPlus::{
                EncoderParameter, EncoderParameterValueTypeLong, EncoderParameters, EncoderQuality,
                GdipCreateBitmapFromScan0, GdipDisposeImage, GdipSaveImageToStream,
                GdiplusShutdown, GdiplusStartup, GdiplusStartupInput,
            },
        },
        System::{
            StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_IO},
            Threading::GetCurrentThreadId,
        },
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
            Input::KeyboardAndMouse::*,
            Shell::{
                IStream_Read, IStream_Reset, IStream_Size, IUnknown_AtomicRelease,
                SHCreateMemStream,
            },
            WindowsAndMessaging::*,
        },
    },
    core::GUID,
};
const JPEG: GUID = GUID::from_u128(0x557cf401_1a04_11d3_9a73_0000f81ef32e);
const RGB32: i32 = 0x22009;
const FAILED: &str = "desktop_failed";
const DENIED: &str = "permission_required";
type Result<T> = std::result::Result<T, &'static str>;

pub const SUPPORTED: bool = true;
pub enum NativeEvent {
    Ready { width: u32, height: u32 },
    Frame(Vec<u8>),
    Ended(String),
}

fn active_desktop() -> bool {
    let mut active = 0i32;
    unsafe {
        let desktop = GetThreadDesktop(GetCurrentThreadId());
        !desktop.is_null()
            && GetUserObjectInformationW(
                desktop,
                UOI_IO,
                (&raw mut active).cast(),
                size_of::<i32>() as u32,
                null_mut(),
            ) != 0
            && active != 0
    }
}
pub fn check_permissions() -> (bool, bool) {
    let available = active_desktop();
    (available, available)
}
pub fn request_permission(kind: &str) -> Result<()> {
    if matches!(kind, "screen" | "accessibility") && active_desktop() {
        Ok(())
    } else {
        Err(DENIED)
    }
}
pub(super) fn navigation_key_code(name: &str) -> Option<u16> {
    Some(match name {
        "Enter" => VK_RETURN,
        "Tab" => VK_TAB,
        "Escape" => VK_ESCAPE,
        "Backspace" => VK_BACK,
        "ArrowUp" => VK_UP,
        "ArrowDown" => VK_DOWN,
        "ArrowLeft" => VK_LEFT,
        "ArrowRight" => VK_RIGHT,
        "Delete" => VK_DELETE,
        "Home" => VK_HOME,
        "End" => VK_END,
        "PageUp" => VK_PRIOR,
        "PageDown" => VK_NEXT,
        _ => return None,
    })
}
fn mouse(flags: u32, x: i32, y: i32, data: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: x,
                dy: y,
                dwFlags: flags,
                mouseData: data as u32,
                ..Default::default()
            },
        },
    }
}
fn keyboard(vk: u16, scan: u16, flags: u32) -> [INPUT; 2] {
    [flags, flags | KEYEVENTF_KEYUP].map(|flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                ..Default::default()
            },
        },
    })
}
fn interrupted_pair(inputs: &[INPUT], sent: usize) -> Option<&INPUT> {
    let down = inputs.get(sent.checked_sub(1)?)?;
    let up = inputs.get(sent)?;
    if down.r#type != up.r#type {
        return None;
    }
    let paired = unsafe {
        match down.r#type {
            INPUT_KEYBOARD => {
                let (a, b) = (down.Anonymous.ki, up.Anonymous.ki);
                a.wVk == b.wVk
                    && a.wScan == b.wScan
                    && a.dwFlags & KEYEVENTF_KEYUP == 0
                    && b.dwFlags == (a.dwFlags | KEYEVENTF_KEYUP)
            }
            INPUT_MOUSE => matches!(
                (down.Anonymous.mi.dwFlags, up.Anonymous.mi.dwFlags),
                (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)
                    | (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)
            ),
            _ => false,
        }
    };
    paired.then_some(up)
}

#[derive(Default)]
struct InputState {
    held: bool,
    pending_up: Option<INPUT>,
    desktop_lost: bool,
}
impl InputState {
    fn check_desktop(&mut self) -> Result<()> {
        if self.desktop_lost || !active_desktop() {
            self.desktop_lost = true;
            return Err(DENIED);
        }
        Ok(())
    }

    fn submit(&mut self, inputs: &[INPUT]) -> Result<usize> {
        self.check_desktop()?;
        Ok(unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                size_of::<INPUT>() as i32,
            )
        } as usize)
    }

    fn send(&mut self, inputs: &[INPUT]) -> Result<()> {
        let sent = self.submit(inputs)?;
        if sent == inputs.len() {
            return Ok(());
        }
        self.pending_up = interrupted_pair(inputs, sent).copied();
        self.finish_pair()?;
        Err(DENIED)
    }

    fn finish_pair(&mut self) -> Result<()> {
        if let Some(up) = self.pending_up {
            if self.submit(&[up])? != 1 {
                return Err(DENIED);
            }
            self.pending_up = None;
        }
        Ok(())
    }

    fn update(&mut self, action: u32, x: f64, y: f64) -> Result<()> {
        if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
            return Err(FAILED);
        }
        let movement = mouse(
            MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_MOVE,
            (x * 65535.).round() as i32,
            (y * 65535.).round() as i32,
            0,
        );
        let down = mouse(MOUSEEVENTF_LEFTDOWN, 0, 0, 0);
        let up = mouse(MOUSEEVENTF_LEFTUP, 0, 0, 0);
        match action {
            2 if !self.held => Ok(()),
            1 | 3 | 4 if self.held => Ok(()),
            0 => self.send(&[movement]),
            1 => {
                self.send(&[movement, down])?;
                self.held = true;
                Ok(())
            }
            2 => {
                self.send(&[movement, up])?;
                self.held = false;
                Ok(())
            }
            3 => self.send(&[movement, down, up]),
            4 => self.send(&[
                movement,
                mouse(MOUSEEVENTF_RIGHTDOWN, 0, 0, 0),
                mouse(MOUSEEVENTF_RIGHTUP, 0, 0, 0),
            ]),
            _ => Err(FAILED),
        }
    }
    fn release(&mut self) -> Result<()> {
        if self.held {
            if self.submit(&[mouse(MOUSEEVENTF_LEFTUP, 0, 0, 0)])? != 1 {
                return Err(DENIED);
            }
            self.held = false;
        }
        Ok(())
    }
}
impl Drop for InputState {
    fn drop(&mut self) {
        if self.finish_pair().is_err() {
            log::warn!("远程桌面未能完成输入配对释放");
        }
        if self.release().is_err() {
            log::warn!("远程桌面未能松开鼠标左键");
        }
    }
}

struct Graphics(usize);
impl Graphics {
    fn open() -> Result<Self> {
        let options = GdiplusStartupInput {
            GdiplusVersion: 1,
            SuppressExternalCodecs: 1,
            ..Default::default()
        };
        let mut token = 0;
        if unsafe { GdiplusStartup(&mut token, &options, null_mut()) } != 0 {
            return Err(FAILED);
        }
        Ok(Self(token))
    }
    fn encode(&self, pixels: &[u8], width: i32, height: i32, quality: u32) -> Result<Vec<u8>> {
        if !(1..=2560).contains(&width)
            || !(1..=1440).contains(&height)
            || pixels.len() != (width * height * 4) as usize
        {
            return Err(FAILED);
        }
        let mut bitmap = null_mut();
        unsafe {
            if GdipCreateBitmapFromScan0(
                width,
                height,
                width * 4,
                RGB32,
                pixels.as_ptr(),
                &mut bitmap,
            ) != 0
            {
                return Err(FAILED);
            }
            let result = (|| {
                for mut q in [quality, quality * 2 / 3, quality / 3, 10] {
                    let mut stream = SHCreateMemStream(null(), 0);
                    if stream.is_null() {
                        return Err(FAILED);
                    }
                    let parameters = EncoderParameters {
                        Count: 1,
                        Parameter: [EncoderParameter {
                            Guid: EncoderQuality,
                            NumberOfValues: 1,
                            Type: EncoderParameterValueTypeLong as u32,
                            Value: (&raw mut q).cast(),
                        }],
                    };
                    let mut len = 0;
                    let saved = GdipSaveImageToStream(bitmap.cast(), stream, &JPEG, &parameters)
                        == 0
                        && IStream_Size(stream, &mut len) >= 0;
                    let mut data = vec![];
                    let read = saved
                        && len > 0
                        && len <= super::MAX_JPEG_FRAME_BYTES as u64
                        && IStream_Reset(stream) >= 0
                        && {
                            data.resize(len as usize, 0u8);
                            IStream_Read(stream, data.as_mut_ptr().cast(), len as u32) >= 0
                        };
                    IUnknown_AtomicRelease(&mut stream);
                    if read {
                        return Ok(data);
                    }
                    if !saved {
                        return Err(FAILED);
                    }
                }
                Err(FAILED)
            })();
            GdipDisposeImage(bitmap.cast());
            result
        }
    }
}
impl Drop for Graphics {
    fn drop(&mut self) {
        unsafe { GdiplusShutdown(self.0) }
    }
}

struct CursorShape {
    handle: HCURSOR,
    width: i32,
    height: i32,
    hot_x: u32,
    hot_y: u32,
}

impl CursorShape {
    fn read(handle: HCURSOR) -> Option<Self> {
        let mut info = ICONINFO::default();
        let mut bitmap = BITMAP::default();
        let size = size_of::<BITMAP>() as i32;
        unsafe {
            if GetIconInfo(handle, &mut info) == 0 {
                return None;
            }
            let mono = info.hbmColor.is_null();
            let image = if mono { info.hbmMask } else { info.hbmColor };
            let read = GetObjectW(image, size, (&raw mut bitmap).cast());
            for owned in [info.hbmColor, info.hbmMask] {
                if !owned.is_null() {
                    DeleteObject(owned);
                }
            }
            if read != size {
                return None;
            }
            // A monochrome cursor stores AND and XOR planes vertically in one mask.
            if mono {
                bitmap.bmHeight /= 2;
            }
        }
        (bitmap.bmWidth > 0 && bitmap.bmHeight > 0).then_some(Self {
            handle,
            width: bitmap.bmWidth,
            height: bitmap.bmHeight,
            hot_x: info.xHotspot,
            hot_y: info.yHotspot,
        })
    }
}

struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    pixels: *mut c_void,
    width: i32,
    height: i32,
    cursor: Option<CursorShape>,
}
fn dimensions() -> (i32, i32) {
    unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
}
fn target((width, height): (i32, i32), zoom: bool) -> (i32, i32) {
    let (mw, mh) = if zoom { (2560., 1440.) } else { (1440., 900.) };
    let ratio = (mw / width as f64).min(mh / height as f64).min(1.);
    (
        ((width as f64 * ratio).round() as i32).max(1),
        ((height as f64 * ratio).round() as i32).max(1),
    )
}
impl Surface {
    fn new((width, height): (i32, i32)) -> Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = null_mut();
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return Err(FAILED);
            }
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
            let previous = if bitmap.is_null() {
                null_mut()
            } else {
                SelectObject(dc, bitmap)
            };
            if previous.is_null() || pixels.is_null() {
                DeleteDC(dc);
                if !bitmap.is_null() {
                    DeleteObject(bitmap);
                }
                return Err(FAILED);
            }
            SetStretchBltMode(dc, HALFTONE);
            SetBrushOrgEx(dc, 0, 0, null_mut());
            Ok(Self {
                dc,
                bitmap,
                previous,
                pixels,
                width,
                height,
                cursor: None,
            })
        }
    }
    fn draw_cursor(&mut self, cursor: &CURSORINFO, (width, height): (i32, i32)) {
        if self
            .cursor
            .as_ref()
            .is_none_or(|s| s.handle != cursor.hCursor)
        {
            self.cursor = CursorShape::read(cursor.hCursor);
        }
        let Some(shape) = &self.cursor else { return };
        let scale_x = self.width as f64 / width as f64;
        let scale_y = self.height as f64 / height as f64;
        let w = ((shape.width as f64 * scale_x).round() as i32).max(1);
        let h = ((shape.height as f64 * scale_y).round() as i32).max(1);
        let x = (cursor.ptScreenPos.x as f64 * scale_x).round()
            - (shape.hot_x as f64 * w as f64 / shape.width as f64).round();
        let y = (cursor.ptScreenPos.y as f64 * scale_y).round()
            - (shape.hot_y as f64 * h as f64 / shape.height as f64).round();
        unsafe {
            DrawIconEx(
                self.dc,
                x as i32,
                y as i32,
                cursor.hCursor,
                w,
                h,
                0,
                null_mut(),
                DI_NORMAL,
            );
        }
    }
    fn copy_from(&mut self, source: HDC, (width, height): (i32, i32)) -> Result<()> {
        unsafe {
            let copied = StretchBlt(
                self.dc,
                0,
                0,
                self.width,
                self.height,
                source,
                0,
                0,
                width,
                height,
                SRCCOPY | CAPTUREBLT,
            );
            if copied == 0 {
                return Err(FAILED);
            }
        }
        Ok(())
    }
    fn capture(&mut self, input: &mut InputState, source: (i32, i32)) -> Result<&[u8]> {
        input.check_desktop()?;
        unsafe {
            let screen = GetDC(null_mut());
            if screen.is_null() {
                return Err(FAILED);
            }
            let copied = self.copy_from(screen, source);
            ReleaseDC(null_mut(), screen);
            copied?;
            let mut cursor = CURSORINFO {
                cbSize: size_of::<CURSORINFO>() as u32,
                ..Default::default()
            };
            if GetCursorInfo(&mut cursor) != 0 && cursor.flags == CURSOR_SHOWING {
                self.draw_cursor(&cursor, source);
            }
        }
        self.pixels()
    }
    fn pixels(&self) -> Result<&[u8]> {
        unsafe {
            if GdiFlush() == 0 {
                return Err(FAILED);
            }
            Ok(std::slice::from_raw_parts(
                self.pixels.cast(),
                (self.width * self.height * 4) as usize,
            ))
        }
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

enum Command {
    Stream,
    Zoom(bool),
    Ack(f64),
    Pointer(u32, f64, f64),
    Scroll(f64, f64),
    Key(u16),
    Text(String),
    Release,
    Stop,
}
pub struct NativeCaptureSession {
    input: SyncSender<Command>,
    stopped: Arc<AtomicBool>,
}
impl NativeCaptureSession {
    pub fn start(
        zoomed: bool,
        lease: impl Send + 'static,
    ) -> Result<(Self, mpsc::UnboundedReceiver<NativeEvent>)> {
        if !active_desktop() {
            return Err(DENIED);
        }
        Self::spawn(zoomed, lease)
    }
    fn spawn(
        zoomed: bool,
        lease: impl Send + 'static,
    ) -> Result<(Self, mpsc::UnboundedReceiver<NativeEvent>)> {
        let (input, rx) = channel::sync_channel(128);
        let (tx, events) = mpsc::unbounded_channel();
        let stopped = Arc::new(AtomicBool::new(false));
        let cancel = stopped.clone();
        std::thread::Builder::new()
            .name("GCode Desktop".into())
            .spawn(move || {
                if let Err(reason) = run(zoomed, rx, &tx, &cancel) {
                    let _ = tx.send(NativeEvent::Ended(reason.into()));
                }
                // A cancelled network task must not admit another controller before input cleanup.
                drop(lease);
            })
            .map_err(|_| FAILED)?;
        Ok((Self { input, stopped }, events))
    }
    fn post(&self, cmd: Command) {
        if self.input.try_send(cmd).is_err() {
            self.stopped.store(true, Ordering::Release);
        }
    }
    pub fn begin_streaming(&self) {
        self.post(Command::Stream)
    }
    pub fn set_zoomed(&self, zoom: bool) {
        self.post(Command::Zoom(zoom))
    }
    pub fn ack(&self, rtt: f64) {
        self.post(Command::Ack(rtt))
    }
    pub fn inject_pointer(&self, action: u32, x: f64, y: f64) {
        self.post(Command::Pointer(action, x, y))
    }
    pub fn inject_scroll(&self, x: f64, y: f64) {
        self.post(Command::Scroll(x, y))
    }
    pub fn inject_key(&self, key: u16) {
        self.post(Command::Key(key))
    }
    pub fn inject_text(&self, text: &str) {
        if !text.is_empty() && text.encode_utf16().count() <= 1024 {
            self.post(Command::Text(text.to_owned()));
        }
    }
    pub fn inject_release(&self) {
        self.post(Command::Release)
    }
    pub async fn stop_and_wait(&mut self, events: &mut mpsc::UnboundedReceiver<NativeEvent>) {
        self.stop();
        while events.recv().await.is_some() {}
    }
    fn stop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        self.post(Command::Stop);
    }
}
impl Drop for NativeCaptureSession {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run(
    mut zoom: bool,
    rx: Receiver<Command>,
    tx: &mpsc::UnboundedSender<NativeEvent>,
    cancel: &AtomicBool,
) -> Result<()> {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let graphics = Graphics::open()?;
    let source = dimensions();
    if source.0 <= 0 || source.1 <= 0 || !active_desktop() {
        return Err(DENIED);
    }
    let mut size = target(source, zoom);
    let mut surface = Surface::new(size)?;
    let ready = |size: (i32, i32)| {
        tx.send(NativeEvent::Ready {
            width: size.0 as u32,
            height: size.1 as u32,
        })
        .map_err(|_| FAILED)
    };
    ready(size)?;
    let mut input = InputState::default();
    let mut next = Instant::now();
    let mut sent = None;
    let mut waiting = false;
    let mut streaming = false;
    let mut previous = Vec::new();
    let mut rtt = 80.;
    let mut idle = 0;
    while !cancel.load(Ordering::Acquire) && !tx.is_closed() {
        input.check_desktop()?;
        let now = Instant::now();
        if streaming && !waiting && now >= next {
            let source = dimensions();
            if source.0 <= 0 || source.1 <= 0 {
                return Err(FAILED);
            }
            let new_size = target(source, zoom);
            if size != new_size {
                size = new_size;
                surface = Surface::new(size)?;
                previous.clear();
                ready(size)?;
            }
            let pixels = surface.capture(&mut input, source)?;
            if previous != pixels
                || sent.is_none_or(|when| now.duration_since(when) >= Duration::from_secs(8))
            {
                let quality = if zoom {
                    86
                } else if rtt < 50. {
                    78
                } else if rtt < 120. {
                    68
                } else if rtt < 250. {
                    56
                } else {
                    45
                };
                let bytes = graphics.encode(pixels, size.0, size.1, quality)?;
                input.check_desktop()?;
                if cancel.load(Ordering::Acquire) {
                    break;
                }
                tx.send(NativeEvent::Frame(bytes)).map_err(|_| FAILED)?;
                previous.clear();
                previous.extend_from_slice(pixels);
                sent = Some(Instant::now());
                waiting = true;
                idle = 0;
            } else {
                idle += 1;
            }
            next = now
                + Duration::from_millis(if idle > 8 {
                    200
                } else if zoom {
                    67
                } else {
                    34
                });
        }
        if waiting && sent.is_some_and(|when| when.elapsed() > Duration::from_secs(20)) {
            return Err("connection_failed");
        }
        let delay = if streaming && !waiting {
            next.saturating_duration_since(Instant::now())
        } else {
            Duration::from_millis(250)
        };
        let cmd = match rx.recv_timeout(delay) {
            Ok(cmd) => cmd,
            Err(channel::RecvTimeoutError::Timeout) => continue,
            Err(_) => break,
        };
        if cancel.load(Ordering::Acquire) {
            break;
        }
        match cmd {
            Command::Stop => break,
            Command::Stream => {
                streaming = true;
                continue;
            }
            Command::Zoom(v) => {
                zoom = v;
                previous.clear();
            }
            Command::Ack(ms) => {
                if waiting {
                    waiting = false;
                    rtt = rtt * 0.7 + ms * 0.3;
                }
                continue;
            }
            Command::Release => input.release()?,
            _ if !streaming => continue,
            Command::Pointer(action, x, y) => input.update(action, x, y)?,
            Command::Scroll(x, y) => {
                for (value, flags) in [(-y, MOUSEEVENTF_WHEEL), (x, MOUSEEVENTF_HWHEEL)] {
                    let delta = value.clamp(-1000., 1000.).round() as i32;
                    if delta != 0 {
                        input.send(&[mouse(flags, 0, 0, delta)])?;
                    }
                }
            }
            Command::Key(key) => {
                let flags = if matches!(key, VK_RETURN | VK_BACK | VK_TAB | VK_ESCAPE) {
                    0
                } else {
                    KEYEVENTF_EXTENDEDKEY
                };
                input.send(&keyboard(key, 0, flags))?;
            }
            Command::Text(text) => {
                let inputs = text
                    .encode_utf16()
                    .flat_map(|unit| keyboard(0, unit, KEYEVENTF_UNICODE))
                    .collect::<Vec<_>>();
                input.send(&inputs)?;
            }
        }
        idle = 0;
        next = next.min(Instant::now() + Duration::from_millis(16));
    }
    input.release()
}

#[cfg(test)]
mod tests {
    #[test]
    fn interrupted_batches_only_release_the_last_injected_down() {
        let mut text = keyboard(0, 65, KEYEVENTF_UNICODE).to_vec();
        text.extend(keyboard(0, 66, KEYEVENTF_UNICODE));
        for i in 0..=4 {
            assert_eq!(interrupted_pair(&text, i).is_some(), i == 1 || i == 3);
        }
        let mismatched = [keyboard(VK_RETURN, 0, 0)[0], keyboard(VK_TAB, 0, 0)[1]];
        assert!(interrupted_pair(&mismatched, 1).is_none());
        for (down, up) in [
            (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
            (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        ] {
            let click = [
                mouse(MOUSEEVENTF_MOVE, 0, 0, 0),
                mouse(down, 0, 0, 0),
                mouse(up, 0, 0, 0),
            ];
            for i in 0..=3 {
                assert_eq!(interrupted_pair(&click, i).is_some(), i == 2);
            }
        }
        let move_up = [
            mouse(MOUSEEVENTF_MOVE, 0, 0, 0),
            mouse(MOUSEEVENTF_LEFTUP, 0, 0, 0),
        ];
        assert!(interrupted_pair(&move_up, 1).is_none());
    }

    use super::*;
    #[tokio::test(flavor = "current_thread")]
    async fn stop_waits_for_worker_cleanup_without_blocking_the_runtime() {
        struct Lease {
            retiring: Option<tokio::sync::oneshot::Sender<()>>,
            release: Receiver<()>,
        }
        impl Drop for Lease {
            fn drop(&mut self) {
                let _ = self.retiring.take().unwrap().send(());
                let _ = self.release.recv_timeout(Duration::from_secs(5));
            }
        }
        for abort in [false, true] {
            let (retiring, started) = tokio::sync::oneshot::channel();
            let (finish, release) = channel::channel();
            let lease = Arc::new(());
            let weak = Arc::downgrade(&lease);
            let (mut session, mut events) = NativeCaptureSession::spawn(
                false,
                (
                    Lease {
                        retiring: Some(retiring),
                        release,
                    },
                    lease,
                ),
            )
            .unwrap();
            let task = tokio::spawn(async move { session.stop_and_wait(&mut events).await });
            tokio::time::timeout(Duration::from_secs(5), started)
                .await
                .unwrap()
                .unwrap();
            assert!(!task.is_finished());
            if abort {
                task.abort();
                tokio::task::yield_now().await;
            }
            assert!(weak.upgrade().is_some());
            finish.send(()).unwrap();
            let result = tokio::time::timeout(Duration::from_secs(5), task)
                .await
                .unwrap();
            if abort {
                assert!(result.unwrap_err().is_cancelled());
            } else {
                result.unwrap();
                assert!(weak.upgrade().is_none());
            }
            tokio::time::timeout(Duration::from_secs(5), async {
                while weak.upgrade().is_some() {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
        }
    }

    #[test]
    fn lost_desktop_prevents_drag_and_interrupted_key_cleanup() {
        let mut input = InputState {
            held: true,
            pending_up: Some(keyboard(VK_RETURN, 0, 0)[1]),
            desktop_lost: true,
        };
        assert_eq!(input.finish_pair(), Err(DENIED));
        assert_eq!(input.release(), Err(DENIED));
        assert!(input.held && input.pending_up.is_some());
    }

    #[test]
    fn offscreen_gdi_scaling_and_jpeg_preserve_color_and_orientation() {
        use windows_sys::Win32::Graphics::GdiPlus::{
            GdipBitmapGetPixel, GdipCreateBitmapFromStream, GdipGetImageHeight, GdipGetImageWidth,
        };
        let graphics = Graphics::open().unwrap();
        let source = Surface::new((320, 192)).unwrap();
        let mut destination = Surface::new((160, 96)).unwrap();
        let colors = [0x00e01818u32, 0x0018e018, 0x001818e0, 0x00e0e018];
        unsafe {
            assert_ne!(GdiFlush(), 0);
            let pixels = std::slice::from_raw_parts_mut(source.pixels.cast::<u32>(), 320 * 192);
            for (i, pixel) in pixels.iter_mut().enumerate() {
                *pixel = colors[(i % 320) / 160 + (i / 320) / 96 * 2];
            }
        }
        destination.copy_from(source.dc, (320, 192)).unwrap();
        let bytes = graphics
            .encode(destination.pixels().unwrap(), 160, 96, 78)
            .unwrap();
        let mut decoded = [0u32; 4];
        let (mut width, mut height) = (0, 0);
        unsafe {
            let mut stream = SHCreateMemStream(bytes.as_ptr(), bytes.len() as u32);
            assert!(!stream.is_null());
            let mut image = null_mut();
            assert_eq!(GdipCreateBitmapFromStream(stream, &mut image), 0);
            assert_eq!(GdipGetImageWidth(image.cast(), &mut width), 0);
            assert_eq!(GdipGetImageHeight(image.cast(), &mut height), 0);
            for (color, (x, y)) in
                decoded
                    .iter_mut()
                    .zip([(40, 24), (120, 24), (40, 72), (120, 72)])
            {
                assert_eq!(GdipBitmapGetPixel(image, x, y, color), 0);
            }
            GdipDisposeImage(image.cast());
            IUnknown_AtomicRelease(&mut stream);
        }
        assert_eq!((width, height), (160, 96));
        for (actual, expected) in decoded.into_iter().zip(colors) {
            for shift in [0, 8, 16] {
                assert!(((actual >> shift) & 255u32).abs_diff((expected >> shift) & 255) < 8);
            }
        }
    }

    #[test]
    fn system_cursor_hotspots_align_on_scaled_offscreen_surfaces() {
        const SIDE: i32 = 192;
        let mut actual = Surface::new((SIDE, SIDE)).unwrap();
        let expected = Surface::new((SIDE, SIDE)).unwrap();
        let pixels = |surface: &Surface| unsafe {
            assert_ne!(GdiFlush(), 0);
            std::slice::from_raw_parts(surface.pixels.cast::<u32>(), (SIDE * SIDE) as usize)
                .to_vec()
        };
        for id in [IDC_CROSS, IDC_IBEAM, IDC_ARROW] {
            let handle = unsafe { LoadCursorW(null_mut(), id) };
            assert!(!handle.is_null());
            let mut info = ICONINFO::default();
            unsafe {
                assert_ne!(GetIconInfo(handle, &mut info), 0);
                for bitmap in [info.hbmMask, info.hbmColor] {
                    if !bitmap.is_null() {
                        assert_ne!(DeleteObject(bitmap), 0);
                    }
                }
            }
            for source in [SIDE, SIDE * 3 / 2, SIDE * 2] {
                let mut cursor = CURSORINFO {
                    hCursor: handle,
                    ..Default::default()
                };
                cursor.ptScreenPos.x = source / 2;
                cursor.ptScreenPos.y = source / 4;
                unsafe {
                    for dc in [actual.dc, expected.dc] {
                        assert_ne!(PatBlt(dc, 0, 0, SIDE, SIDE, WHITENESS), 0);
                    }
                }
                let blank = pixels(&actual);
                actual.draw_cursor(&cursor, (source, source));
                let shape = actual.cursor.as_ref().unwrap();
                assert_eq!(shape.handle, handle);
                let scale = |n: i32| (n * SIDE + source / 2) / source;
                let (w, h) = (scale(shape.width), scale(shape.height));
                let left = SIDE / 2 - (info.xHotspot as i32 * w + shape.width / 2) / shape.width;
                let top = SIDE / 4 - (info.yHotspot as i32 * h + shape.height / 2) / shape.height;
                let (w, h) = if source == SIDE { (0, 0) } else { (w, h) };
                unsafe {
                    assert_ne!(
                        DrawIconEx(
                            expected.dc,
                            left,
                            top,
                            handle,
                            w,
                            h,
                            0,
                            null_mut(),
                            DI_NORMAL
                        ),
                        0
                    );
                }
                let reference = pixels(&expected);
                assert!(reference != blank);
                assert!(
                    pixels(&actual) == reference,
                    "cursor mismatch at source width {source}"
                );
            }
        }
    }

    #[test]
    fn system_codec_encodes_a_generated_surface() {
        let graphics = Graphics::open().unwrap();
        for zoomed in [false, true] {
            let (width, height) = target((3840, 2160), zoomed);
            let mut data = vec![0u8; (width * height * 4) as usize];
            for (i, pixel) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                pixel.copy_from_slice(&[(i % 251) as u8, (i / 251) as u8, 127, 255]);
            }
            let jpeg = graphics.encode(&data, width, height, 78).unwrap();
            assert!(jpeg.starts_with(&[0xff, 0xd8]) && jpeg.ends_with(&[0xff, 0xd9]));
            assert!(jpeg.len() <= super::super::MAX_JPEG_FRAME_BYTES);
        }
    }
}
