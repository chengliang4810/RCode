use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Handle as TokioHandle;
use tokio::sync::{mpsc, watch};

use crate::os::app_data_dir;

const PREFS_FILE_NAME: &str = "remote-desktop.json";
const FRAME_TYPE_JSON: u8 = 0x01;
const FRAME_TYPE_JPEG: u8 = 0x02;
const MAX_JSON_FRAME_BYTES: usize = 96 * 1024;
const MAX_JPEG_FRAME_BYTES: usize = 512 * 1024;
const TICKET_BYTES: usize = 32;
pub(crate) const FRAME_DEADLINE: Duration = Duration::from_secs(30);
const TICKET_TTL: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct RemoteDesktopPrefs {
    #[serde(default)]
    enabled: bool,
}

#[derive(Debug, Clone)]
pub struct RemoteDesktopTicket {
    pub port: u16,
    pub ticket: String,
}

#[derive(Debug, Clone)]
pub struct RemoteDesktopStatus {
    pub supported: bool,
    pub enabled: bool,
    pub screen_recording: &'static str,
    pub accessibility: bool,
    pub helper_available: bool,
    pub ready: bool,
}

impl RemoteDesktopStatus {
    pub fn to_json(&self) -> Value {
        json!({
            "supported": self.supported,
            "enabled": self.enabled,
            "screenRecording": self.screen_recording,
            "accessibility": self.accessibility,
            "helperAvailable": self.helper_available,
            "ready": self.ready,
        })
    }
}

struct PendingTicket {
    secret: [u8; TICKET_BYTES],
    expires_at: Instant,
}

struct ActiveSessionSlot {
    cancel: watch::Sender<bool>,
}

struct HostState {
    enabled: bool,
    blocked: bool,
    pending_ticket: Option<PendingTicket>,
    active: Option<ActiveSessionSlot>,
    port: u16,
    state_listener: Option<Arc<dyn Fn(bool, bool) + Send + Sync + 'static>>,
}

pub struct RemoteDesktopHost {
    prefs_path: PathBuf,
    state: Arc<Mutex<HostState>>,
}

fn read_prefs(path: &PathBuf) -> RemoteDesktopPrefs {
    let Ok(raw) = fs::read_to_string(path) else {
        return RemoteDesktopPrefs::default();
    };
    serde_json::from_str::<RemoteDesktopPrefs>(&raw).unwrap_or_default()
}

fn write_prefs_atomic(path: &PathBuf, prefs: &RemoteDesktopPrefs) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("prefs_dir_failed: {e}"))?;
    }
    let body = serde_json::to_string_pretty(prefs).map_err(|e| format!("prefs_encode_failed: {e}"))?;
    let tmp = path.with_extension(format!("json.tmp-{}", std::process::id()));
    fs::write(&tmp, body).map_err(|e| format!("prefs_write_failed: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, path).map_err(|e| format!("prefs_rename_failed: {e}"))
}

fn generate_ticket_bytes() -> Result<[u8; TICKET_BYTES], String> {
    let rng = SystemRandom::new();
    let mut buf = [0u8; TICKET_BYTES];
    rng.fill(&mut buf).map_err(|_| "random_failed".to_owned())?;
    Ok(buf)
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(windows)]
use platform_rd::navigation_key_code;
#[cfg(not(windows))]
fn navigation_key_code(name: &str) -> Option<u16> {
    match name {
        "Enter" => Some(36),
        "Tab" => Some(48),
        "Backspace" => Some(51),
        "Escape" => Some(53),
        "ArrowLeft" => Some(123),
        "ArrowRight" => Some(124),
        "ArrowDown" => Some(125),
        "ArrowUp" => Some(126),
        "Delete" => Some(117),
        "Home" => Some(115),
        "End" => Some(119),
        "PageUp" => Some(116),
        "PageDown" => Some(121),
        _ => None,
    }
}

fn pointer_action_code(action: &str) -> Option<u32> {
    match action {
        "move" => Some(0),
        "down" => Some(1),
        "up" => Some(2),
        "click" => Some(3),
        "right" => Some(4),
        _ => None,
    }
}

// ---- Platform Backend Abstraction ----

#[cfg(target_os = "macos")]
mod platform_rd {
    use std::ffi::{CStr, c_char, c_void};
    use std::slice;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tokio::sync::mpsc;

    pub enum NativeEvent {
        Ready { width: u32, height: u32 },
        Frame(Vec<u8>),
        Ended(String),
    }

    unsafe extern "C" {
        fn gcode_rd_check_permissions(out_screen: *mut u8, out_accessibility: *mut u8);
        fn gcode_rd_request_permission(kind: u32);
        fn gcode_rd_session_start(
            zoomed: u8,
            ready_cb: extern "C" fn(*mut c_void, u32, u32),
            frame_cb: extern "C" fn(*mut c_void, *const u8, usize),
            ended_cb: extern "C" fn(*mut c_void, *const c_char),
            user_data: *mut c_void,
        ) -> *mut c_void;
        fn gcode_rd_session_begin_streaming(handle: *mut c_void);
        fn gcode_rd_session_set_zoomed(handle: *mut c_void, zoomed: u8);
        fn gcode_rd_session_ack(handle: *mut c_void, rtt_ms: f64);
        fn gcode_rd_session_inject_pointer(handle: *mut c_void, action: u32, x: f64, y: f64);
        fn gcode_rd_session_inject_scroll(handle: *mut c_void, dx: f64, dy: f64);
        fn gcode_rd_session_inject_key(handle: *mut c_void, key_code: u16);
        fn gcode_rd_session_inject_text(handle: *mut c_void, utf16: *const u16, len: usize);
        fn gcode_rd_session_inject_release(handle: *mut c_void);
        fn gcode_rd_session_cancel_input(handle: *mut c_void);
        fn gcode_rd_session_stop(handle: *mut c_void);
    }

    pub const SUPPORTED: bool = true;

    pub fn check_permissions() -> (bool, bool) {
        let mut screen = 0u8;
        let mut acc = 0u8;
        unsafe {
            gcode_rd_check_permissions(&mut screen, &mut acc);
        }
        (screen != 0, acc != 0)
    }

    pub fn request_permission(kind: &str) -> Result<(), &'static str> {
        match kind {
            "screen" => {
                unsafe { gcode_rd_request_permission(0) };
                Ok(())
            }
            "accessibility" => {
                unsafe { gcode_rd_request_permission(1) };
                Ok(())
            }
            _ => Err("invalid_permission"),
        }
    }

    struct CallbackContext {
        _lease: Arc<dyn Send + Sync>,
        tx: mpsc::UnboundedSender<NativeEvent>,
        closed: AtomicBool,
    }

    struct SessionCleanup {
        handle: *mut c_void,
        ctx_ptr: *mut CallbackContext,
    }

    // The closed session transfers exclusive ownership of both pointers to the blocking worker.
    unsafe impl Send for SessionCleanup {}

    impl Drop for SessionCleanup {
        fn drop(&mut self) {
            unsafe {
                // stop detaches all callbacks and releases the mouse before the lease can expire.
                gcode_rd_session_stop(self.handle);
                drop(Box::from_raw(self.ctx_ptr));
            }
        }
    }

    extern "C" fn on_ready(user_data: *mut c_void, width: u32, height: u32) {
        if user_data.is_null() {
            return;
        }
        let ctx = unsafe { &*(user_data as *const CallbackContext) };
        if ctx.closed.load(Ordering::Acquire) {
            return;
        }
        let _ = ctx.tx.send(NativeEvent::Ready { width, height });
    }

    extern "C" fn on_frame(user_data: *mut c_void, bytes: *const u8, len: usize) {
        if user_data.is_null() || bytes.is_null() || len == 0 || len > super::MAX_JPEG_FRAME_BYTES {
            return;
        }
        let ctx = unsafe { &*(user_data as *const CallbackContext) };
        if ctx.closed.load(Ordering::Acquire) {
            return;
        }
        let frame = unsafe { slice::from_raw_parts(bytes, len) }.to_vec();
        let _ = ctx.tx.send(NativeEvent::Frame(frame));
    }

    extern "C" fn on_ended(user_data: *mut c_void, code: *const c_char) {
        if user_data.is_null() {
            return;
        }
        let ctx = unsafe { &*(user_data as *const CallbackContext) };
        if ctx.closed.load(Ordering::Acquire) {
            return;
        }
        let reason = if code.is_null() {
            "desktop_ended".to_owned()
        } else {
            unsafe { CStr::from_ptr(code) }
                .to_string_lossy()
                .into_owned()
        };
        let _ = ctx.tx.send(NativeEvent::Ended(reason));
    }

    pub struct NativeCaptureSession {
        handle: *mut c_void,
        ctx_ptr: *mut CallbackContext,
        closed: Arc<AtomicBool>,
    }

    // SAFETY: Objective-C session synchronizes all internal state with NSLock and serial GCD queues.
    unsafe impl Send for NativeCaptureSession {}
    unsafe impl Sync for NativeCaptureSession {}

    impl NativeCaptureSession {
        pub fn start(zoomed: bool, lease: Arc<dyn Send + Sync>) -> Result<(Self, mpsc::UnboundedReceiver<NativeEvent>), &'static str> {
            let (tx, rx) = mpsc::unbounded_channel();
            let ctx = Box::new(CallbackContext {
                _lease: lease,
                tx,
                closed: AtomicBool::new(false),
            });
            let ctx_ptr = Box::into_raw(ctx);
            let handle = unsafe {
                gcode_rd_session_start(
                    u8::from(zoomed),
                    on_ready,
                    on_frame,
                    on_ended,
                    ctx_ptr as *mut c_void,
                )
            };
            if handle.is_null() {
                unsafe {
                    drop(Box::from_raw(ctx_ptr));
                }
                return Err("capture_failed");
            }
            Ok((
                Self {
                    handle,
                    ctx_ptr,
                    closed: Arc::new(AtomicBool::new(false)),
                },
                rx,
            ))
        }

        pub fn begin_streaming(&self) {
            if !self.closed.load(Ordering::Acquire) {
                unsafe { gcode_rd_session_begin_streaming(self.handle) };
            }
        }

        pub fn set_zoomed(&self, zoomed: bool) {
            if !self.closed.load(Ordering::Acquire) {
                unsafe { gcode_rd_session_set_zoomed(self.handle, u8::from(zoomed)) };
            }
        }

        pub fn ack(&self, rtt_ms: f64) {
            if !self.closed.load(Ordering::Acquire) {
                unsafe { gcode_rd_session_ack(self.handle, rtt_ms) };
            }
        }

        pub fn inject_pointer(&self, action: u32, x: f64, y: f64) {
            if !self.closed.load(Ordering::Acquire) {
                unsafe { gcode_rd_session_inject_pointer(self.handle, action, x, y) };
            }
        }

        pub fn inject_scroll(&self, dx: f64, dy: f64) {
            if !self.closed.load(Ordering::Acquire) {
                unsafe { gcode_rd_session_inject_scroll(self.handle, dx, dy) };
            }
        }

        pub fn inject_key(&self, key_code: u16) {
            if !self.closed.load(Ordering::Acquire) {
                unsafe { gcode_rd_session_inject_key(self.handle, key_code) };
            }
        }

        pub fn inject_text(&self, text: &str) {
            if self.closed.load(Ordering::Acquire) {
                return;
            }
            let utf16: Vec<u16> = text.encode_utf16().collect();
            if utf16.is_empty() || utf16.len() > 1024 {
                return;
            }
            unsafe { gcode_rd_session_inject_text(self.handle, utf16.as_ptr(), utf16.len()) };
        }

        pub fn inject_release(&self) {
            if !self.closed.load(Ordering::Acquire) {
                unsafe { gcode_rd_session_inject_release(self.handle) };
            }
        }

        pub async fn stop_and_wait(&mut self, events: &mut mpsc::UnboundedReceiver<NativeEvent>) {
            self.stop();
            while events.recv().await.is_some() {}
        }

        fn stop(&mut self) {
            if self.closed.swap(true, Ordering::AcqRel) {
                return;
            }
            unsafe {
                (*self.ctx_ptr).closed.store(true, Ordering::Release);
                gcode_rd_session_cancel_input(self.handle);
            }
            let cleanup = SessionCleanup {
                handle: std::mem::replace(&mut self.handle, std::ptr::null_mut()),
                ctx_ptr: std::mem::replace(&mut self.ctx_ptr, std::ptr::null_mut()),
            };
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                drop(runtime.spawn_blocking(move || drop(cleanup)));
            }
        }
    }

    impl Drop for NativeCaptureSession {
        fn drop(&mut self) {
            self.stop();
        }
    }
}

#[cfg(windows)]
#[path = "remote_desktop_windows.rs"]
mod platform_rd;

#[cfg(not(any(target_os = "macos",windows)))]
mod platform_rd {
    use tokio::sync::mpsc;

    pub enum NativeEvent {
        Ready { width: u32, height: u32 },
        Frame(Vec<u8>),
        Ended(String),
    }

    pub const SUPPORTED: bool = false;

    pub fn check_permissions() -> (bool, bool) {
        (false, false)
    }

    pub fn request_permission(_kind: &str) -> Result<(), &'static str> {
        Err("unsupported")
    }

    pub struct NativeCaptureSession;

    impl NativeCaptureSession {
        pub fn start(_zoomed: bool) -> Result<(Self, mpsc::UnboundedReceiver<NativeEvent>), &'static str> {
            Err("unsupported")
        }
        pub fn begin_streaming(&self) {}
        pub fn set_zoomed(&self, _zoomed: bool) {}
        pub fn ack(&self, _rtt_ms: f64) {}
        pub fn inject_pointer(&self, _action: u32, _x: f64, _y: f64) {}
        pub fn inject_scroll(&self, _dx: f64, _dy: f64) {}
        pub fn inject_key(&self, _key_code: u16) {}
        pub fn inject_text(&self, _text: &str) {}
        pub fn inject_release(&self) {}
        pub fn stop(&mut self) {}
    }
}

// ---- Binary Loopback Framing ----

async fn write_frame<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    kind: u8,
    payload: &[u8],
) -> std::io::Result<()> {
    let mut header = [0u8; 5];
    header[0] = kind;
    header[1..5].copy_from_slice(&(payload.len() as u32).to_be_bytes());
    writer.write_all(&header).await?;
    writer.write_all(payload).await?;
    writer.flush().await
}

async fn write_json_frame<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    value: &Value,
) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(value)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    write_frame(writer, FRAME_TYPE_JSON, &bytes).await
}

async fn read_frame<R: AsyncReadExt + Unpin>(reader: &mut R) -> std::io::Result<Option<(u8, Vec<u8>)>> {
    let mut header = [0u8; 5];
    match reader.read_exact(&mut header).await {
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(err) => return Err(err),
    }
    let kind = header[0];
    let len = u32::from_be_bytes([header[1], header[2], header[3], header[4]]) as usize;
    let max = if kind == FRAME_TYPE_JPEG {
        MAX_JPEG_FRAME_BYTES
    } else {
        MAX_JSON_FRAME_BYTES
    };
    if len > max {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "frame_too_large",
        ));
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload).await?;
    Ok(Some((kind, payload)))
}

// ---- RemoteDesktopHost Implementation ----

impl RemoteDesktopHost {
    pub fn new(rt: TokioHandle) -> Arc<Self> {
        Self::new_with_prefs_path(rt, app_data_dir().join(PREFS_FILE_NAME))
    }

    fn new_with_prefs_path(rt: TokioHandle, prefs_path: PathBuf) -> Arc<Self> {
        let prefs = read_prefs(&prefs_path);
        let initial_enabled = platform_rd::SUPPORTED && prefs.enabled;
        let state = Arc::new(Mutex::new(HostState {
            enabled: initial_enabled,
            blocked: !initial_enabled,
            pending_ticket: None,
            active: None,
            port: 0,
            state_listener: None,
        }));

        let host = Arc::new(Self {
            prefs_path,
            state: Arc::clone(&state),
        });

        // Bind a loopback-only binary stream listener on an ephemeral port.
        let host_for_server = Arc::clone(&host);
        let bound_port = rt.block_on(async {
            match TcpListener::bind(("127.0.0.1", 0)).await {
                Ok(listener) => {
                    let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
                    tokio::spawn(async move {
                        accept_loop(host_for_server, listener).await;
                    });
                    port
                }
                Err(err) => {
                    log::warn!("[remote-desktop] failed to bind loopback frame server: {err}");
                    0
                }
            }
        });
        if bound_port > 0 {
            let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
            guard.port = bound_port;
        }

        host
    }

    pub fn set_state_listener(&self, listener: Arc<dyn Fn(bool, bool) + Send + Sync + 'static>) {
        let (supported, enabled) = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.state_listener = Some(listener.clone());
            (platform_rd::SUPPORTED, platform_rd::SUPPORTED && guard.enabled && !guard.blocked)
        };
        listener(supported, enabled);
    }

    pub fn status(&self) -> RemoteDesktopStatus {
        let supported = platform_rd::SUPPORTED;
        let (screen, accessibility) = if supported {
            platform_rd::check_permissions()
        } else {
            (false, false)
        };
        let screen_recording = if !supported {
            "unknown"
        } else if screen {
            "granted"
        } else {
            "denied"
        };
        let enabled = {
            let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            supported && guard.enabled && !guard.blocked
        };
        let helper_available = supported;
        let ready = supported && helper_available && screen && accessibility;
        RemoteDesktopStatus {
            supported,
            enabled,
            screen_recording,
            accessibility,
            helper_available,
            ready,
        }
    }

    pub fn set_enabled(&self, value: bool) -> Result<RemoteDesktopStatus, String> {
        if !platform_rd::SUPPORTED {
            return Err("unsupported".to_owned());
        }
        if value {
            let current = self.status();
            if !current.ready {
                return Err("permission_required".to_owned());
            }
        } else {
            // Immediately block and tear down any active session even before disk write completes.
            self.stop_active_session_and_block();
        }

        write_prefs_atomic(&self.prefs_path, &RemoteDesktopPrefs { enabled: value })
            .map_err(|_| "persist_failed".to_owned())?;

        let listener = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.enabled = value;
            guard.blocked = !value;
            guard.state_listener.clone()
        };
        if let Some(cb) = listener {
            cb(platform_rd::SUPPORTED, value);
        }
        Ok(self.status())
    }

    pub fn request_permission(&self, permission: &str) -> Result<RemoteDesktopStatus, String> {
        if !platform_rd::SUPPORTED {
            return Err("unsupported".to_owned());
        }
        platform_rd::request_permission(permission).map_err(str::to_owned)?;
        Ok(self.status())
    }

    pub fn stop_active_session(&self) {
        let cancel = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.pending_ticket = None;
            guard.active.as_ref().map(|slot| slot.cancel.clone())
        };
        if let Some(tx) = cancel {
            let _ = tx.send(true);
        }
    }

    fn stop_active_session_and_block(&self) {
        let (cancel, listener) = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.blocked = true;
            guard.pending_ticket = None;
            let cancel = guard.active.as_ref().map(|slot| slot.cancel.clone());
            (cancel, guard.state_listener.clone())
        };
        if let Some(tx) = cancel {
            let _ = tx.send(true);
        }
        if let Some(cb) = listener {
            cb(platform_rd::SUPPORTED, false);
        }
    }

    pub fn issue_session_ticket(&self) -> Result<RemoteDesktopTicket, (String, u16)> {
        if !platform_rd::SUPPORTED {
            return Err(("unsupported".to_owned(), 501));
        }
        let status = self.status();
        if !status.enabled {
            return Err(("disabled".to_owned(), 403));
        }
        if !status.ready {
            return Err(("permission_required".to_owned(), 403));
        }
        let secret = generate_ticket_bytes().map_err(|e| (e, 500))?;
        let port = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if !guard.enabled || guard.blocked {
                return Err(("disabled".to_owned(), 403));
            }
            if guard.port == 0 {
                return Err(("desktop_failed".to_owned(), 503));
            }
            if guard.active.is_some() {
                return Err(("occupied".to_owned(), 409));
            }
            guard.pending_ticket = Some(PendingTicket {
                secret,
                expires_at: Instant::now() + TICKET_TTL,
            });
            guard.port
        };
        Ok(RemoteDesktopTicket {
            port,
            ticket: encode_hex(&secret),
        })
    }
}

async fn accept_loop(host: Arc<RemoteDesktopHost>, listener: TcpListener) {
    while let Ok((stream, _peer)) = listener.accept().await {
        let host_clone = Arc::clone(&host);
        tokio::spawn(async move {
            handle_stream_connection(host_clone, stream).await;
        });
    }
}

async fn handle_stream_connection(host: Arc<RemoteDesktopHost>, mut stream: TcpStream) {
    let _ = stream.set_nodelay(true);

    // 1) Authenticate one-time 32-byte binary ticket within 3 seconds.
    let mut ticket_buf = [0u8; TICKET_BYTES];
    let auth_read = tokio::time::timeout(Duration::from_secs(3), stream.read_exact(&mut ticket_buf)).await;
    if !matches!(auth_read, Ok(Ok(_))) {
        return;
    }

    let (cancel_tx, mut cancel_rx) = watch::channel(false);
    let admitted = {
        let mut guard = host.state.lock().unwrap_or_else(|e| e.into_inner());
        let valid = guard.pending_ticket.as_ref().is_some_and(|pending| {
            Instant::now() <= pending.expires_at && constant_time_eq(&pending.secret, &ticket_buf)
        });
        if valid && guard.enabled && !guard.blocked && guard.active.is_none() {
            guard.pending_ticket = None;
            guard.active = Some(ActiveSessionSlot { cancel: cancel_tx });
            true
        } else {
            false
        }
    };
    if !admitted {
        let _ = write_json_frame(&mut stream, &json!({ "type": "error", "code": "authentication_required" })).await;
        return;
    }

    struct ActiveGuard {
        state: Arc<Mutex<HostState>>,
    }
    impl Drop for ActiveGuard {
        fn drop(&mut self) {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.active = None;
        }
    }
    let _active_guard = ActiveGuard {
        state: Arc::clone(&host.state),
    };

    #[cfg(any(windows, target_os = "macos"))]
    let active = Arc::new(_active_guard);
    #[cfg(any(windows, target_os = "macos"))]
    let started = platform_rd::NativeCaptureSession::start(false, active.clone());
    #[cfg(not(any(windows, target_os = "macos")))]
    let started = platform_rd::NativeCaptureSession::start(false);
    let (mut native_session, mut native_rx) = match started {
        Ok(pair) => pair,
        Err(code) => {
            let _ = write_json_frame(&mut stream, &json!({ "type": "error", "code": code })).await;
            return;
        }
    };

    let (mut reader, mut writer) = stream.into_split();
    let (out_tx, mut out_rx) = mpsc::channel::<(u8, Vec<u8>)>(4);
    let mut writer_task = tokio::spawn(async move {
        while let Some((kind, payload)) = out_rx.recv().await {
            let write = write_frame(&mut writer, kind, &payload);
            if !matches!(tokio::time::timeout(Duration::from_secs(3), write).await, Ok(Ok(()))) {
                break;
            }
        }
    });

    let send_json = |val: &Value| {
        serde_json::to_vec(val).is_ok_and(|bytes| out_tx.try_send((FRAME_TYPE_JSON, bytes)).is_ok())
    };

    let mut streaming = false;
    let mut deadline = tokio::time::Instant::now() + FRAME_DEADLINE;
    let mut last_frame_sent_at: Option<Instant> = None;
    let mut incoming_frame=Box::pin(read_frame(&mut reader));

    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => break,
            _ = out_tx.closed() => break,
            changed = cancel_rx.changed() => {
                if changed.is_err() || *cancel_rx.borrow() {
                    send_json(&json!({ "type": "error", "code": "disabled" }));
                    break;
                }
            }
            ev = native_rx.recv() => {
                match ev {
                    Some(platform_rd::NativeEvent::Ready { width, height }) => {
                        if !send_json(&json!({
                            "type": "ready",
                            "width": width,
                            "height": height,
                            "zoomQuality": true,
                        })) { break; }
                        // Signal Web clients to switch immediately to the low-latency binary JPEG stream
                        // without waiting for a WebRTC timeout. iOS/Android NSH ignore rtc-failed idempotently.
                        if !send_json(&json!({ "type": "rtc-failed" })) { break; }
                    }
                    Some(platform_rd::NativeEvent::Frame(jpeg_bytes)) => {
                        if last_frame_sent_at.is_some() || jpeg_bytes.len() > MAX_JPEG_FRAME_BYTES {
                            break;
                        }
                        last_frame_sent_at = Some(Instant::now());
                        deadline = tokio::time::Instant::now() + FRAME_DEADLINE;
                        if out_tx.try_send((FRAME_TYPE_JPEG, jpeg_bytes)).is_err() {
                            break;
                        }
                    }
                    Some(platform_rd::NativeEvent::Ended(code)) => {
                        send_json(&json!({ "type": "error", "code": code }));
                        break;
                    }
                    None => break,
                }
            }
            incoming = &mut incoming_frame => {
                drop(incoming_frame);
                incoming_frame=Box::pin(read_frame(&mut reader));
                match incoming {
                    Ok(Some((FRAME_TYPE_JSON, payload))) => {
                        let Ok(val) = serde_json::from_slice::<Value>(&payload) else {
                            continue;
                        };
                        let Some(msg_type) = val.get("type").and_then(Value::as_str) else {
                            continue;
                        };
                        match msg_type {
                            "fallback" if !streaming => {
                                if !send_json(&json!({ "type": "transport", "transport": "tunnel" })) { break; }
                                streaming = true;
                                native_session.begin_streaming();
                            }
                            "ack" => {
                                if let Some(sent) = last_frame_sent_at.take() {
                                    deadline = tokio::time::Instant::now() + FRAME_DEADLINE;
                                    native_session.ack(sent.elapsed().as_secs_f64() * 1000.0);
                                }
                            }
                            "view" => {
                                if let Some(zoomed) = val.get("zoomed").and_then(Value::as_bool) {
                                    native_session.set_zoomed(zoomed);
                                }
                            }
                            "pointer" => {
                                if let (Some(action), Some(x), Some(y)) = (
                                    val.get("action").and_then(Value::as_str).and_then(pointer_action_code),
                                    val.get("x").and_then(Value::as_f64),
                                    val.get("y").and_then(Value::as_f64),
                                ) {
                                    native_session.inject_pointer(action, x, y);
                                }
                            }
                            "scroll" => {
                                if let (Some(dx), Some(dy)) = (
                                    val.get("dx").and_then(Value::as_f64),
                                    val.get("dy").and_then(Value::as_f64),
                                ) {
                                    native_session.inject_scroll(dx, dy);
                                }
                            }
                            "key" => {
                                if let Some(code) = val.get("key").and_then(Value::as_str).and_then(navigation_key_code) {
                                    native_session.inject_key(code);
                                }
                            }
                            "text" => {
                                if let Some(text) = val.get("text").and_then(Value::as_str) {
                                    native_session.inject_text(text);
                                }
                            }
                            "release" => {
                                native_session.inject_release();
                            }
                            _ => {}
                        }
                    }
                    Ok(Some(_)) => {
                        // Unexpected binary upstream frame from gateway; close cleanly.
                        break;
                    }
                    Ok(None) | Err(_) => break,
                }
            }
        }
    }

    #[cfg(any(windows, target_os = "macos"))]
    native_session.stop_and_wait(&mut native_rx).await;
    #[cfg(not(any(windows, target_os = "macos")))]
    native_session.stop();
    drop(out_tx);
    if tokio::time::timeout(Duration::from_millis(250), &mut writer_task).await.is_err() {
        writer_task.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_navigation_keys_and_pointer_actions() {
        assert_eq!(navigation_key_code("Enter"), Some(if cfg!(windows){13}else{36}));
        assert_eq!(navigation_key_code("ArrowUp"), Some(if cfg!(windows){38}else{126}));
        assert_eq!(navigation_key_code("Escape"), Some(if cfg!(windows){27}else{53}));
        assert_eq!(navigation_key_code("F12"), None);

        assert_eq!(pointer_action_code("move"), Some(0));
        assert_eq!(pointer_action_code("click"), Some(3));
        assert_eq!(pointer_action_code("right"), Some(4));
        assert_eq!(pointer_action_code("middle"), None);
    }

    #[test]
    fn round_trips_binary_framing_and_enforces_size_bounds() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let (mut client, mut server) = tokio::io::duplex(64 * 1024);
            let sample_json = json!({ "type": "ready", "width": 1440, "height": 900, "zoomQuality": true });
            let sample_jpeg = vec![0xffu8, 0xd8, 0x01, 0x02, 0xff, 0xd9];

            write_json_frame(&mut client, &sample_json).await.unwrap();
            write_frame(&mut client, FRAME_TYPE_JPEG, &sample_jpeg).await.unwrap();
            drop(client);

            let (k1, p1) = read_frame(&mut server).await.unwrap().unwrap();
            assert_eq!(k1, FRAME_TYPE_JSON);
            assert_eq!(serde_json::from_slice::<Value>(&p1).unwrap(), sample_json);

            let (k2, p2) = read_frame(&mut server).await.unwrap().unwrap();
            assert_eq!(k2, FRAME_TYPE_JPEG);
            assert_eq!(p2, sample_jpeg);

            assert!(read_frame(&mut server).await.unwrap().is_none());
        });
    }

    #[test]
    fn persists_preferences_atomically_and_rejects_disabled_tickets() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("gcode-rd-test-{}", std::process::id()));
        let prefs_path = dir.join(PREFS_FILE_NAME);
        let _ = fs::remove_dir_all(&dir);

        let host = RemoteDesktopHost::new_with_prefs_path(rt.handle().clone(), prefs_path.clone());
        let st = host.status();
        assert!(!st.enabled);
        // Issuing a ticket while disabled must fail closed.
        let err = host.issue_session_ticket().unwrap_err();
        if platform_rd::SUPPORTED {
            assert_eq!(err.0, "disabled");
        } else {
            assert_eq!(err.0, "unsupported");
        }

        #[cfg(windows)]
        if st.ready {
            host.set_enabled(true).unwrap();
            let ticket = host.issue_session_ticket().unwrap();
            assert_eq!(ticket.ticket.len(), 64);
            host.set_enabled(false).unwrap();
            assert!(host.state.lock().unwrap().pending_ticket.is_none());
            assert!(!read_prefs(&prefs_path).enabled);
            assert_eq!(host.issue_session_ticket().unwrap_err().0,"disabled");
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
