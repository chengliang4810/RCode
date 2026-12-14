use std::{
    cell::UnsafeCell,
    pin::Pin,
    ptr::{addr_of, null, null_mut},
    sync::mpsc::{self, TryRecvError},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT},
    Media::Audio::{
        CALLBACK_EVENT, HWAVEIN, WAVE_FORMAT_PCM, WAVE_MAPPER, WAVEFORMATEX, WAVEHDR, WHDR_DONE,
        waveInAddBuffer, waveInClose, waveInOpen, waveInPrepareHeader, waveInReset, waveInStart,
        waveInUnprepareHeader,
    },
    System::Threading::{CreateEventW, WaitForSingleObject},
};

use crate::volcengine_voice::ASR_PCM_SAMPLE_RATE;

const BYTES: usize = ASR_PCM_SAMPLE_RATE as usize * 2 / 10;
const COUNT: usize = 4;
const HEADER_SIZE: u32 = size_of::<WAVEHDR>() as u32;

#[repr(C, align(8))]
struct Slot {
    header: WAVEHDR,
    samples: [u8; BYTES],
}

impl Slot {
    fn allocate() -> Box<UnsafeCell<Self>> {
        let mut slot = Box::new(UnsafeCell::new(Self {
            header: WAVEHDR::default(),
            samples: [0; BYTES],
        }));
        let inner = slot.get_mut();
        inner.header.lpData = inner.samples.as_mut_ptr();
        inner.header.dwBufferLength = BYTES as u32;
        slot
    }

    fn completed(slot: &UnsafeCell<Self>) -> Result<Option<Vec<u8>>, String> {
        let ptr = slot.get();
        // WinMM owns the header and PCM until WHDR_DONE. dwFlags is aligned by Slot.
        unsafe {
            if addr_of!((*ptr).header.dwFlags).read_volatile() & WHDR_DONE == 0 {
                return Ok(None);
            }
            let len = (*ptr).header.dwBytesRecorded as usize;
            if len > BYTES || !len.is_multiple_of(2) {
                return Err("invalid_audio_frame".into());
            }
            Ok(Some((&(*ptr).samples)[..len].to_vec()))
        }
    }
}

fn check(code: u32) -> Result<(), String> {
    if code == 0 {
        Ok(())
    } else {
        Err(format!("microphone_capture_failed_{code}"))
    }
}

fn format() -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 1,
        nSamplesPerSec: ASR_PCM_SAMPLE_RATE,
        nAvgBytesPerSec: ASR_PCM_SAMPLE_RATE * 2,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    }
}

struct Device {
    input: HWAVEIN,
    event: HANDLE,
    slots: Vec<Pin<Box<UnsafeCell<Slot>>>>,
    next: usize,
}

impl Device {
    fn start() -> Result<Self, String> {
        let event = unsafe { CreateEventW(null(), 0, 0, null()) };
        if event.is_null() {
            return Err("microphone_event_failed".into());
        }
        let mut device = Self {
            input: null_mut(),
            event,
            slots: Vec::with_capacity(COUNT),
            next: 0,
        };
        let mut input = null_mut();
        check(unsafe {
            waveInOpen(
                &mut input,
                WAVE_MAPPER,
                &format(),
                event as usize,
                0,
                CALLBACK_EVENT,
            )
        })?;
        device.input = input;
        for _ in 0..COUNT {
            let slot = Box::into_pin(Slot::allocate());
            let header = slot.get().cast::<WAVEHDR>();
            check(unsafe { waveInPrepareHeader(input, header, HEADER_SIZE) })?;
            device.slots.push(slot);
            check(unsafe { waveInAddBuffer(input, header, HEADER_SIZE) })?;
        }
        check(unsafe { waveInStart(input) })?;
        Ok(device)
    }

    fn drain(&mut self, tx: &UnboundedSender<Vec<u8>>, requeue: bool) -> Result<(), String> {
        for _ in 0..COUNT {
            let slot = &self.slots[self.next];
            let Some(pcm) = Slot::completed(slot)? else {
                break;
            };
            if !pcm.is_empty() {
                tx.send(pcm).map_err(|_| "recording_cancelled".to_owned())?;
            }
            if requeue {
                check(unsafe { waveInAddBuffer(self.input, slot.get().cast(), HEADER_SIZE) })?;
            }
            self.next = (self.next + 1) % COUNT;
        }
        Ok(())
    }

    fn record(
        &mut self,
        tx: UnboundedSender<Vec<u8>>,
        stop: mpsc::Receiver<bool>,
    ) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(super::MAX_ASR_SECONDS + 1);
        while Instant::now() < deadline {
            match stop.try_recv() {
                Ok(true) => {
                    check(unsafe { waveInReset(self.input) })?;
                    return self.drain(&tx, false);
                }
                Ok(false) | Err(TryRecvError::Disconnected) => return Ok(()),
                Err(TryRecvError::Empty) => (),
            }
            if tx.is_closed() {
                return Ok(());
            }
            match unsafe { WaitForSingleObject(self.event, 50) } {
                WAIT_OBJECT_0 => self.drain(&tx, true)?,
                WAIT_TIMEOUT => (),
                _ => return Err("microphone_wait_failed".into()),
            }
        }
        Err("recording_timeout".into())
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        unsafe {
            if !self.input.is_null() {
                waveInReset(self.input);
                for slot in self.slots.drain(..) {
                    if waveInUnprepareHeader(self.input, slot.get().cast(), HEADER_SIZE) != 0 {
                        // A failing driver may still own the allocation.
                        std::mem::forget(slot);
                    }
                }
                if waveInClose(self.input) != 0 {
                    return;
                }
            }
            CloseHandle(self.event);
        }
    }
}

pub(super) struct AudioCapture {
    stop: mpsc::Sender<bool>,
    worker: Option<JoinHandle<Result<(), String>>>,
}
impl AudioCapture {
    pub(super) fn start() -> Result<(Self, UnboundedReceiver<Vec<u8>>), String> {
        let (tx, rx) = unbounded_channel();
        let (stop, commands) = mpsc::channel();
        let (ready, started) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("gcode-win-audio".into())
            .spawn(move || {
                let mut device = match Device::start() {
                    Ok(device) => device,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return Ok(());
                    }
                };
                if ready.send(Ok(())).is_err() {
                    return Ok(());
                }
                device.record(tx, commands)
            })
            .map_err(|_| "microphone_thread_failed".to_owned())?;
        started
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| "microphone_start_timeout".to_owned())??;
        Ok((
            Self {
                stop,
                worker: Some(worker),
            },
            rx,
        ))
    }

    pub(super) fn stop_and_dispose(&mut self, flush: bool) -> Result<(), String> {
        let Some(worker) = self.worker.take() else {
            return Ok(());
        };
        let _ = self.stop.send(flush);
        worker
            .join()
            .map_err(|_| "microphone_thread_failed".to_owned())?
    }
}
impl Drop for AudioCapture {
    fn drop(&mut self) {
        let _ = self.stop_and_dispose(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pcm16_buffers_preserve_wave_and_reject_invalid_lengths() {
        let mut slot = Slot::allocate();
        assert!(Slot::completed(&slot).unwrap().is_none());
        let samples: Vec<u8> = (0..1600)
            .flat_map(|i| {
                let wave = (std::f64::consts::TAU * 440.0 * i as f64 / 16000.0).sin();
                ((wave * 4096.0) as i16).to_le_bytes()
            })
            .collect();
        slot.get_mut().samples.copy_from_slice(&samples);
        slot.get_mut().header.dwBytesRecorded = BYTES as u32;
        slot.get_mut().header.dwFlags = WHDR_DONE;
        let pcm = Slot::completed(&slot).unwrap().unwrap();
        assert_eq!(pcm, samples);
        let wav = crate::volcengine_voice::build_wav_pcm16le(&pcm, ASR_PCM_SAMPLE_RATE).unwrap();
        assert_eq!(&wav[44..], samples);
        assert_eq!(&wav[24..28], &ASR_PCM_SAMPLE_RATE.to_le_bytes());
        slot.get_mut().header.dwBytesRecorded = 800;
        assert_eq!(Slot::completed(&slot).unwrap().unwrap(), &samples[..800]);
        for bad in [7, BYTES as u32 + 2] {
            slot.get_mut().header.dwBytesRecorded = bad;
            assert!(Slot::completed(&slot).is_err());
        }
    }
}
