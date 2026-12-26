//! Sonora's pure-Rust audio core.
//!
//! Decoding is performed by Symphonia on a dedicated worker. Normalised
//! interleaved f32 frames cross a preallocated `ringbuf::HeapRb` to the cpal
//! callback. The callback performs only ring reads, arithmetic and atomics;
//! it never allocates, blocks, or performs I/O.

pub mod dsp;
mod output;
mod resampler;
mod worker;

pub use output::{list_output_devices, OutputBackendKind, OutputInfo, VirtualConsumer, VirtualSink};

use output::{build_cpal_stream, resolve_output_device};
use ringbuf::traits::Split;
use ringbuf::HeapRb;
use serde::{Deserialize, Serialize};
use sonora_core::{
    AudioSourceReader, DspSettings, PlaybackState, PlaybackStatus, PlayableTrack, SignalChain,
};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use thiserror::Error;
use worker::{run_worker, Command};

#[derive(Debug, Clone, Error)]
pub enum EngineError {
    #[error("unsupported codec: {0}")]
    UnsupportedCodec(String),
    #[error("decode error: {0}")]
    Decode(String),
    #[error("I/O error: {0}")]
    Io(String),
    #[error("invalid queue index: {0}")]
    InvalidQueueIndex(usize),
    #[error("no active source")]
    NoActiveSource,
    #[error("position beyond duration")]
    PositionBeyondDuration,
    #[error("playback state changed")]
    StateChanged,
    #[error("source switch already in progress")]
    SwitchBusy,
    #[error("audio output error: {0}")]
    Output(String),
    #[error("decoder worker stopped")]
    WorkerStopped,
}

pub struct EngineTrack {
    pub info: PlayableTrack,
    pub reader: Box<dyn AudioSourceReader>,
}

impl EngineTrack {
    pub fn new(info: PlayableTrack, reader: Box<dyn AudioSourceReader>) -> Self {
        Self { info, reader }
    }
}

impl std::fmt::Debug for EngineTrack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineTrack")
            .field("track_id", &self.info.track_id)
            .field("source_id", &self.info.source_id)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum EngineEvent {
    TrackStarted { track_id: String },
    TrackEnded { track_id: String },
    SourceSwitched { track_id: String, source_id: String, position_ms: i64 },
    Seeked { position_ms: i64 },
    Underrun,
}

#[derive(Clone, Copy)]
pub(crate) struct Frame {
    pub(crate) sample: f32,
    pub(crate) epoch: u32,
}

pub(crate) struct Shared {
    pub(crate) paused: AtomicBool,
    pub(crate) epoch: AtomicU32,
    pub(crate) consumed: AtomicU64,
    pub(crate) active_queued: AtomicU64,
    pub(crate) active_consumed: AtomicU64,
    pub(crate) track_base_consumed: AtomicU64,
    pub(crate) start_ms: AtomicU64,
    pub(crate) pending_seek_ms: AtomicI64,
    pub(crate) volume_bits: AtomicU32,
    pub(crate) gain_smooth_bits: AtomicU32,
    pub(crate) muted: AtomicBool,
    pub(crate) replay_gain: AtomicBool,
    pub(crate) stream_lost: AtomicBool,
    pub(crate) dsp: Mutex<DspSettings>,
    pub(crate) dsp_version: AtomicU64,
    /// Underruns and events are written only by the consumer (or virtual
    /// renderer) through this small mutex; never touched by the RT callback.
    pub(crate) events: Mutex<VecDeque<EngineEvent>>,
    pub(crate) underruns: AtomicU64,
    pub(crate) underrun_pending: AtomicBool,
    pub(crate) state: Mutex<PlaybackState>,
    pub(crate) output: OutputInfo,
}

impl Shared {
    fn new(output: OutputInfo) -> Self {
        let state = PlaybackState {
            chain: SignalChain {
                output_device: output.device_name.clone(),
                output_sample_rate: Some(output.sample_rate),
                output_bit_depth: Some(output.bit_depth),
                output_format: output.sample_format.clone(),
                output_channels: Some(output.channels),
                estimated_latency_ms: Some(output.estimated_latency_ms),
                ..SignalChain::default()
            },
            ..Default::default()
        };
        Self {
            paused: AtomicBool::new(true),
            epoch: AtomicU32::new(0),
            consumed: AtomicU64::new(0),
            active_queued: AtomicU64::new(0),
            active_consumed: AtomicU64::new(0),
            track_base_consumed: AtomicU64::new(0),
            start_ms: AtomicU64::new(0),
            pending_seek_ms: AtomicI64::new(-1),
            volume_bits: AtomicU32::new(0.82f32.to_bits()),
            gain_smooth_bits: AtomicU32::new(0.82f32.to_bits()),
            muted: AtomicBool::new(false),
            replay_gain: AtomicBool::new(true),
            stream_lost: AtomicBool::new(false),
            dsp: Mutex::new(DspSettings::default()),
            dsp_version: AtomicU64::new(0),
            events: Mutex::new(VecDeque::new()),
            underruns: AtomicU64::new(0),
            underrun_pending: AtomicBool::new(false),
            state: Mutex::new(state),
            output,
        }
    }

    pub(crate) fn position_ms(&self) -> i64 {
        let base = self.track_base_consumed.load(Ordering::Acquire);
        let samples = self.active_consumed.load(Ordering::Relaxed).saturating_sub(base);
        let start = self.start_ms.load(Ordering::Relaxed);
        let rate = self.output.sample_rate.max(1) as u64;
        let ch = self.output.channels.max(1) as u64;
        let frames = samples / ch;
        start.saturating_add(frames.saturating_mul(1000) / rate) as i64
    }
}

pub struct AudioEngine {
    shared: Arc<Shared>,
    tx: Sender<Command>,
    virtual_consumer: Option<Arc<VirtualConsumer>>,
    /// Kept alive until engine drop. cpal streams are not Send and stay on a
    /// dedicated keep-alive thread.
    hardware_quit: Option<Sender<()>>,
}

impl AudioEngine {
    pub fn new_virtual(sample_rate: u32, channels: u16) -> Result<Self, EngineError> {
        let info = OutputInfo {
            backend: OutputBackendKind::Virtual,
            device_name: "Sonora 虚拟声卡（测试/无声卡降级）".into(),
            sample_rate: sample_rate.max(8000),
            channels: channels.max(1),
            sample_format: "F32".into(),
            bit_depth: 32,
            estimated_latency_ms: 10.0,
        };
        let shared = Arc::new(Shared::new(info));
        let cap = (sample_rate as usize * channels as usize)
            .saturating_mul(2)
            .max(8192);
        let rb = HeapRb::<Frame>::new(cap);
        let (prod, cons) = rb.split();
        let (tx, rx) = mpsc::channel();
        let sh = shared.clone();
        std::thread::Builder::new()
            .name("sonora-decoder".into())
            .spawn(move || run_worker(rx, prod, sh))
            .map_err(|_| EngineError::WorkerStopped)?;
        Ok(Self {
            shared,
            tx,
            virtual_consumer: Some(Arc::new(VirtualConsumer {
                inner: Mutex::new(cons),
            })),
            hardware_quit: None,
        })
    }

    pub fn new() -> Result<Self, EngineError> {
        match Self::new_cpal() {
            Ok(engine) => Ok(engine),
            Err(_) => Self::new_virtual(48_000, 2),
        }
    }

    pub fn new_cpal() -> Result<Self, EngineError> {
        Self::new_cpal_device(None)
    }

    /// Create a cpal output engine targeting `preferred_device` (exact name),
    /// falling back gracefully to the system default output device.
    pub fn new_cpal_device(preferred_device: Option<&str>) -> Result<Self, EngineError> {
        let device = resolve_output_device(preferred_device)?;
        let supported = output::negotiate_output_config(&device)?;
        let cfg: cpal::StreamConfig = supported.clone().into();
        let info = output::output_info_from_config(&device, &supported);
        let shared = Arc::new(Shared::new(info));
        let rb = HeapRb::<Frame>::new(
            (cfg.sample_rate.0 as usize * cfg.channels as usize)
                .saturating_mul(6)
                .max(16_384),
        );
        let (prod, cons) = rb.split();
        let (tx, rx) = mpsc::channel();
        let sh_worker = shared.clone();
        std::thread::Builder::new()
            .name("sonora-decoder".into())
            .spawn(move || run_worker(rx, prod, sh_worker))
            .map_err(|_| EngineError::WorkerStopped)?;
        let sh_cb = shared.clone();
        let preferred_owned = preferred_device
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let (result_tx, result_rx) = mpsc::sync_channel::<Result<(), EngineError>>(1);
        let (quit_tx, quit_rx) = mpsc::channel::<()>();
        std::thread::Builder::new()
            .name("sonora-cpal-owner".into())
            .spawn(move || match build_cpal_stream(sh_cb, cons, preferred_owned) {
                Ok((_stream, _owner_info)) => {
                    let _ = result_tx.send(Ok(()));
                    let _ = quit_rx.recv();
                }
                Err(e) => {
                    eprintln!("sonora audio output init failed: {e}");
                    let _ = result_tx.send(Err(e));
                }
            })
            .map_err(|e| EngineError::Output(e.to_string()))?;
        match result_rx.recv_timeout(Duration::from_secs(8)) {
            Ok(Ok(())) => Ok(Self {
                shared,
                tx,
                virtual_consumer: None,
                hardware_quit: Some(quit_tx),
            }),
            Ok(Err(e)) => {
                let _ = quit_tx.send(());
                Err(e)
            }
            Err(_) => {
                let _ = quit_tx.send(());
                Err(EngineError::Output(
                    "audio output initialization timed out".into(),
                ))
            }
        }
    }

    pub fn virtual_sink(&self) -> Option<VirtualSink> {
        self.virtual_consumer.as_ref().map(|inner| VirtualSink {
            inner: inner.clone(),
            shared: self.shared.clone(),
        })
    }

    pub fn poll_event(&self) -> Option<EngineEvent> {
        if self.shared.underrun_pending.swap(false, Ordering::Relaxed) {
            return Some(EngineEvent::Underrun);
        }
        self.shared.events.lock().ok()?.pop_front()
    }

    pub fn drain_events(&self) -> Vec<EngineEvent> {
        let mut out = Vec::new();
        if self.shared.underrun_pending.swap(false, Ordering::Relaxed) {
            out.push(EngineEvent::Underrun);
        }
        if let Ok(mut q) = self.shared.events.lock() {
            out.extend(q.drain(..));
        }
        out
    }

    pub fn underruns(&self) -> u64 {
        self.shared.underruns.load(Ordering::Relaxed)
    }

    pub fn is_stream_lost(&self) -> bool {
        self.shared.stream_lost.load(Ordering::Acquire)
    }

    pub fn output_info(&self) -> OutputInfo {
        self.shared.output.clone()
    }

    fn send(&self, cmd: Command) -> Result<(), EngineError> {
        self.tx.send(cmd).map_err(|_| EngineError::WorkerStopped)
    }

    pub fn play_queue_from(
        &self,
        tracks: Vec<EngineTrack>,
        start_index: usize,
        resume_ms: u64,
    ) -> Result<(), EngineError> {
        if tracks.is_empty() {
            return Err(EngineError::NoActiveSource);
        }
        if start_index >= tracks.len() {
            return Err(EngineError::InvalidQueueIndex(start_index));
        }
        let target_gain = if self.shared.muted.load(Ordering::Relaxed) {
            0.0f32
        } else {
            f32::from_bits(self.shared.volume_bits.load(Ordering::Relaxed))
        };
        self.shared
            .gain_smooth_bits
            .store(target_gain.to_bits(), Ordering::Relaxed);
        self.shared.pending_seek_ms.store(-1, Ordering::Release);
        self.shared.paused.store(false, Ordering::Release);
        let starting_info = &tracks[start_index].info;
        {
            let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
            st.status = PlaybackStatus::Loading;
            st.error = None;
            st.track_id = Some(starting_info.track_id.clone());
            st.source_id = Some(starting_info.source_id.clone());
            st.title = Some(starting_info.title.clone());
            st.artists = starting_info.artists.clone();
            st.duration_ms = starting_info.duration_ms;
            st.queue_index = Some(start_index);
            st.position_ms = resume_ms.min(i64::MAX as u64) as i64;
            st.revision = st.revision.wrapping_add(1);
        }
        self.send(Command::Play(tracks, start_index, resume_ms))
    }

    pub fn truncate_upcoming(&self) -> Result<(), EngineError> {
        self.send(Command::TruncateUpcoming)
    }

    pub fn play_queue(
        &self,
        tracks: Vec<EngineTrack>,
        start_index: usize,
    ) -> Result<(), EngineError> {
        self.play_queue_from(tracks, start_index, 0)
    }

    pub fn replace_queue(
        &self,
        tracks: Vec<EngineTrack>,
        start_index: usize,
    ) -> Result<(), EngineError> {
        self.play_queue(tracks, start_index)
    }

    pub fn pause(&self) -> Result<(), EngineError> {
        self.shared.paused.store(true, Ordering::Release);
        let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.status == PlaybackStatus::Playing {
            st.status = PlaybackStatus::Paused;
            st.position_ms = self.shared.position_ms();
            st.revision = st.revision.wrapping_add(1);
        }
        Ok(())
    }

    pub fn resume(&self) -> Result<(), EngineError> {
        let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.status == PlaybackStatus::Paused
            || (st.status == PlaybackStatus::Stopped && st.track_id.is_some())
        {
            self.shared.paused.store(false, Ordering::Release);
            st.status = PlaybackStatus::Playing;
            st.revision = st.revision.wrapping_add(1);
        }
        Ok(())
    }

    pub fn toggle(&self) -> Result<bool, EngineError> {
        let paused = self.shared.paused.load(Ordering::Acquire);
        if paused {
            self.resume()?;
        } else {
            self.pause()?;
        }
        Ok(!paused)
    }

    pub fn stop(&self) {
        self.shared.pending_seek_ms.store(-1, Ordering::Release);
        let _ = self.send(Command::Stop);
        self.shared.paused.store(true, Ordering::Release);
        if let Ok(mut st) = self.shared.state.lock() {
            st.status = PlaybackStatus::Stopped;
            st.position_ms = 0;
            st.track_id = None;
            st.revision = st.revision.wrapping_add(1);
        }
    }

    pub fn seek_ms(&self, position_ms: i64) -> Result<u64, EngineError> {
        let target = position_ms.max(0);
        let mut st = self
            .shared
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if st.duration_ms > 0 && target > st.duration_ms {
            return Err(EngineError::PositionBeyondDuration);
        }
        self.shared.pending_seek_ms.store(target, Ordering::Release);
        st.position_ms = target;
        st.revision = st.revision.wrapping_add(1);
        drop(st);
        self.send(Command::Seek(target))?;
        Ok(target as u64)
    }

    pub fn next(&self) -> Result<(), EngineError> {
        Err(EngineError::InvalidQueueIndex(0))
    }

    pub fn previous(&self) -> Result<(), EngineError> {
        Err(EngineError::InvalidQueueIndex(0))
    }

    pub fn set_volume(&self, volume: f32) {
        self.shared
            .volume_bits
            .store(volume.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn set_muted(&self, muted: bool) {
        self.shared.muted.store(muted, Ordering::Relaxed);
    }

    pub fn set_replay_gain(&self, enabled: bool) {
        self.shared.replay_gain.store(enabled, Ordering::Release);
    }

    pub fn set_dsp(&self, dsp: DspSettings) {
        if let Ok(mut guard) = self.shared.dsp.lock() {
            *guard = dsp;
            self.shared.dsp_version.fetch_add(1, Ordering::Release);
        }
    }

    pub fn switch_source(&self, track: EngineTrack) -> Result<(), EngineError> {
        let st = self
            .shared
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if st.status != PlaybackStatus::Playing && st.status != PlaybackStatus::Paused {
            return Err(EngineError::NoActiveSource);
        }
        if track.info.duration_ms > 0 && st.position_ms >= track.info.duration_ms {
            return Err(EngineError::PositionBeyondDuration);
        }
        self.send(Command::Switch(track))
    }

    pub fn get_state(&self) -> PlaybackState {
        let mut st = self
            .shared
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if st.status == PlaybackStatus::Playing || st.status == PlaybackStatus::Paused {
            let pending = self.shared.pending_seek_ms.load(Ordering::Acquire);
            let raw_pos = if pending >= 0 {
                pending
            } else {
                self.shared.position_ms()
            };
            st.position_ms = if st.duration_ms > 0 {
                raw_pos.min(st.duration_ms)
            } else {
                raw_pos.max(0)
            };
        }
        st.volume = f32::from_bits(self.shared.volume_bits.load(Ordering::Relaxed));
        st.muted = self.shared.muted.load(Ordering::Relaxed);
        st.chain.replay_gain_enabled = self.shared.replay_gain.load(Ordering::Relaxed);
        st.chain.output_device = self.shared.output.device_name.clone();
        st.chain.output_sample_rate = Some(self.shared.output.sample_rate);
        st.chain.output_bit_depth = Some(self.shared.output.bit_depth);
        st.chain.output_channels = Some(self.shared.output.channels);
        st.chain.output_format = self.shared.output.sample_format.clone();
        st.chain.estimated_latency_ms = Some(self.shared.output.estimated_latency_ms);
        st
    }

    pub fn signal_chain(&self) -> SignalChain {
        self.get_state().chain
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Stop);
        self.shared.paused.store(true, Ordering::Release);
        if let Some(q) = self.hardware_quit.take() {
            let _ = q.send(());
        }
    }
}

#[cfg(test)]
mod tests;
