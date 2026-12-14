use std::{
    ffi::c_void,
    sync::atomic::{AtomicBool, Ordering},
};
use tokio::sync::mpsc;
type OSStatus = i32;
type AudioQueueRef = *mut c_void;

const AUDIO_FORMAT_LINEAR_PCM: u32 = u32::from_be_bytes(*b"lpcm");
const LINEAR_PCM_FLAG_SIGNED_INT: u32 = 1 << 2;
const LINEAR_PCM_FLAG_PACKED: u32 = 1 << 3;
const CAPTURE_SAMPLE_RATE: f64 = 16_000.0;
const CAPTURE_BUFFER_BYTES: u32 = 3_200; // 100ms of 16kHz mono PCM16LE
const CAPTURE_BUFFER_COUNT: usize = 3;

#[repr(C)]
struct AudioStreamBasicDescription {
    m_sample_rate: f64,
    m_format_id: u32,
    m_format_flags: u32,
    m_bytes_per_packet: u32,
    m_frames_per_packet: u32,
    m_bytes_per_frame: u32,
    m_channels_per_frame: u32,
    m_bits_per_channel: u32,
    m_reserved: u32,
}

#[repr(C)]
struct AudioQueueBuffer {
    m_audio_data_bytes_capacity: u32,
    m_audio_data: *mut c_void,
    m_audio_data_byte_size: u32,
    m_user_data: *mut c_void,
    m_packet_description_capacity: u32,
    m_packet_descriptions: *mut c_void,
    m_packet_description_count: u32,
}

type AudioQueueInputCallback = unsafe extern "C" fn(
    in_user_data: *mut c_void,
    in_aq: AudioQueueRef,
    in_buffer: *mut AudioQueueBuffer,
    in_start_time: *const c_void,
    in_number_packet_descriptions: u32,
    in_packet_descs: *const c_void,
);

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioQueueNewInput(
        in_format: *const AudioStreamBasicDescription,
        in_callback_proc: AudioQueueInputCallback,
        in_user_data: *mut c_void,
        in_callback_run_loop: *const c_void,
        in_callback_run_loop_mode: *const c_void,
        in_flags: u32,
        out_aq: *mut AudioQueueRef,
    ) -> OSStatus;
    fn AudioQueueAllocateBuffer(
        in_aq: AudioQueueRef,
        in_buffer_byte_size: u32,
        out_buffer: *mut *mut AudioQueueBuffer,
    ) -> OSStatus;
    fn AudioQueueEnqueueBuffer(
        in_aq: AudioQueueRef,
        in_buffer: *mut AudioQueueBuffer,
        in_num_packet_descs: u32,
        in_packet_descs: *const c_void,
    ) -> OSStatus;
    fn AudioQueueStart(in_aq: AudioQueueRef, in_start_time: *const c_void) -> OSStatus;
    fn AudioQueueStop(in_aq: AudioQueueRef, in_immediate: u8) -> OSStatus;
    fn AudioQueueDispose(in_aq: AudioQueueRef, in_immediate: u8) -> OSStatus;
}

struct AudioCallbackContext {
    accept_audio: AtomicBool,
    re_enqueue: AtomicBool,
    pcm_tx: mpsc::UnboundedSender<Vec<u8>>,
}

unsafe extern "C" fn audio_input_callback(
    in_user_data: *mut c_void,
    in_aq: AudioQueueRef,
    in_buffer: *mut AudioQueueBuffer,
    _in_start_time: *const c_void,
    _in_number_packet_descriptions: u32,
    _in_packet_descs: *const c_void,
) {
    if in_user_data.is_null() || in_buffer.is_null() {
        return;
    }
    // SAFETY: `in_user_data` points to an `AudioCallbackContext` owned by `AudioCapture`
    // until after `AudioQueueDispose` completes synchronously.
    let ctx = unsafe { &*(in_user_data as *const AudioCallbackContext) };
    if ctx.accept_audio.load(Ordering::Acquire) {
        // SAFETY: `in_buffer` is a valid buffer provided by AudioQueue.
        let buf = unsafe { &*in_buffer };
        let byte_size = buf.m_audio_data_byte_size as usize;
        if byte_size > 0 && !buf.m_audio_data.is_null() {
            // SAFETY: `m_audio_data` contains `byte_size` valid bytes written by AudioQueue.
            let slice =
                unsafe { std::slice::from_raw_parts(buf.m_audio_data as *const u8, byte_size) };
            let _ = ctx.pcm_tx.send(slice.to_vec());
        }
    }
    if ctx.re_enqueue.load(Ordering::Acquire) {
        // SAFETY: re-enqueues the buffer owned by `in_aq`.
        unsafe {
            let _ = AudioQueueEnqueueBuffer(in_aq, in_buffer, 0, std::ptr::null());
        }
    }
}

pub(super) struct AudioCapture {
    queue: AudioQueueRef,
    ctx_ptr: *mut AudioCallbackContext,
    disposed: bool,
}

// SAFETY: `AudioQueueRef` and `ctx_ptr` are manipulated sequentially while holding ownership.
unsafe impl Send for AudioCapture {}

impl AudioCapture {
    pub(super) fn start() -> Result<(Self, mpsc::UnboundedReceiver<Vec<u8>>), String> {
        let (pcm_tx, pcm_rx) = mpsc::unbounded_channel();
        let ctx = Box::new(AudioCallbackContext {
            accept_audio: AtomicBool::new(true),
            re_enqueue: AtomicBool::new(true),
            pcm_tx,
        });
        let ctx_ptr = Box::into_raw(ctx);

        let format = AudioStreamBasicDescription {
            m_sample_rate: CAPTURE_SAMPLE_RATE,
            m_format_id: AUDIO_FORMAT_LINEAR_PCM,
            m_format_flags: LINEAR_PCM_FLAG_SIGNED_INT | LINEAR_PCM_FLAG_PACKED,
            m_bytes_per_packet: 2,
            m_frames_per_packet: 1,
            m_bytes_per_frame: 2,
            m_channels_per_frame: 1,
            m_bits_per_channel: 16,
            m_reserved: 0,
        };

        let mut queue: AudioQueueRef = std::ptr::null_mut();
        // SAFETY: `format` is valid for call duration; `ctx_ptr` outlives `queue`.
        let status = unsafe {
            AudioQueueNewInput(
                &format,
                audio_input_callback,
                ctx_ptr as *mut c_void,
                std::ptr::null(),
                std::ptr::null(),
                0,
                &mut queue,
            )
        };
        if status != 0 || queue.is_null() {
            unsafe {
                drop(Box::from_raw(ctx_ptr));
            }
            return Err(format!("audio_queue_new_input_failed:{status}"));
        }

        let mut capture = Self {
            queue,
            ctx_ptr,
            disposed: false,
        };

        for _ in 0..CAPTURE_BUFFER_COUNT {
            let mut buf: *mut AudioQueueBuffer = std::ptr::null_mut();
            let alloc_status =
                unsafe { AudioQueueAllocateBuffer(capture.queue, CAPTURE_BUFFER_BYTES, &mut buf) };
            if alloc_status != 0 || buf.is_null() {
                let _ = capture.stop_and_dispose(false);
                return Err(format!("audio_queue_alloc_failed:{alloc_status}"));
            }
            let enqueue_status =
                unsafe { AudioQueueEnqueueBuffer(capture.queue, buf, 0, std::ptr::null()) };
            if enqueue_status != 0 {
                let _ = capture.stop_and_dispose(false);
                return Err(format!("audio_queue_enqueue_failed:{enqueue_status}"));
            }
        }

        let start_status = unsafe { AudioQueueStart(capture.queue, std::ptr::null()) };
        if start_status != 0 {
            let _ = capture.stop_and_dispose(false);
            return Err(format!("audio_queue_start_failed:{start_status}"));
        }

        Ok((capture, pcm_rx))
    }

    pub(super) fn stop_and_dispose(&mut self, keep_flushed_audio: bool) -> Result<(), String> {
        if self.disposed {
            return Ok(());
        }
        self.disposed = true;
        let ctx = unsafe { &*self.ctx_ptr };
        ctx.re_enqueue.store(false, Ordering::Release);
        if !keep_flushed_audio {
            ctx.accept_audio.store(false, Ordering::Release);
        }
        unsafe {
            let _ = AudioQueueStop(self.queue, 1);
            let _ = AudioQueueDispose(self.queue, 1);
        }
        ctx.accept_audio.store(false, Ordering::Release);
        unsafe {
            drop(Box::from_raw(self.ctx_ptr));
        }
        self.queue = std::ptr::null_mut();
        self.ctx_ptr = std::ptr::null_mut();
        Ok(())
    }
}

impl Drop for AudioCapture {
    fn drop(&mut self) {
        let _ = self.stop_and_dispose(false);
    }
}
