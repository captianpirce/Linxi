//! Dedicated Symphonia/Opus decode worker feeding normalised f32 frames into
//! the lock-free ring buffer.

use crate::dsp::DspProcessor;
use crate::resampler::StereoResampler;
use crate::{EngineError, EngineEvent, EngineTrack, Frame, Shared};
use ringbuf::traits::Producer;
use ringbuf::HeapProd;
use sonora_core::{AudioSourceReader, PlaybackStatus, PlayableTrack, AUDIO_CORE_LABEL};
use std::collections::VecDeque;
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

struct ReaderSource(Mutex<Box<dyn AudioSourceReader>>);

impl Read for ReaderSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .map_err(|_| std::io::Error::other("reader poisoned"))?
            .read(buf)
    }
}

impl Seek for ReaderSource {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.0
            .lock()
            .map_err(|_| std::io::Error::other("reader poisoned"))?
            .seek(pos)
    }
}

impl MediaSource for ReaderSource {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.0.lock().ok()?.byte_len())
    }
}

struct DecoderState {
    format: Box<dyn FormatReader>,
    decoder: Option<Box<dyn Decoder>>,
    /// `opus-rs` supplies the pure-Rust Opus decoder missing from the pinned
    /// Symphonia release. Symphonia still handles Ogg/Opus demuxing.
    opus_decoder: Option<opus_rs::OpusDecoder>,
    opus_buf: Vec<f32>,
    pre_skip: u64,
    track_id: u32,
    src_rate: u32,
    src_channels: usize,
    time_base: Option<symphonia::core::units::TimeBase>,
    resampler: StereoResampler,
    sample_buf: Option<SampleBuffer<f32>>,
    dsp: DspProcessor,
    dsp_scratch: Vec<f32>,
    info: PlayableTrack,
    initial_pos_ms: u64,
    discard_src_frames: u64,
    finished: bool,
    failure: Option<String>,
}

pub(crate) fn compute_seek_discard_frames(
    pos_ms: u64,
    pre_skip: u64,
    seeked: &symphonia::core::formats::SeekedTo,
    time_base: Option<symphonia::core::units::TimeBase>,
    src_rate: u32,
) -> u64 {
    if pos_ms == 0 {
        return pre_skip;
    }
    let delta_ts = seeked.required_ts.saturating_sub(seeked.actual_ts);
    if delta_ts == 0 {
        return 0;
    }
    let frames = match time_base {
        Some(tb) if tb.denom > 0 => {
            (u128::from(delta_ts) * u128::from(tb.numer) * u128::from(src_rate.max(1)))
                / u128::from(tb.denom)
        }
        _ => u128::from(delta_ts),
    };
    let max_discard = u128::from(src_rate.max(1)) * 15;
    frames.min(max_discard) as u64
}

impl DecoderState {
    fn open(
        track: EngineTrack,
        out_rate: u32,
        out_channels: u16,
        seek_ms: Option<i64>,
    ) -> Result<Self, EngineError> {
        let mut info = track.info;
        let mut hint = Hint::new();
        if let Some(codec) = info.codec.as_deref() {
            let lower = codec.to_ascii_lowercase();
            let ext = if lower.contains("flac") {
                Some("flac")
            } else if lower.contains("mp3") || lower.contains("mpeg") {
                Some("mp3")
            } else if lower.contains("aiff") || lower.contains("aif") {
                Some("aiff")
            } else if lower.contains("alac")
                || lower.contains("mp4")
                || lower.contains("m4a")
                || lower.contains("m4b")
            {
                Some("m4a")
            } else if lower.contains("aac") {
                Some("aac")
            } else if lower.contains("opus") || lower.contains("vorbis") || lower.contains("ogg") {
                Some("ogg")
            } else if lower.contains("wav") || lower.contains("pcm") {
                Some("wav")
            } else {
                None
            };
            if let Some(ext) = ext {
                hint.with_extension(ext);
            }
        }
        let mss = MediaSourceStream::new(
            Box::new(ReaderSource(Mutex::new(track.reader))),
            MediaSourceStreamOptions::default(),
        );
        let probed = symphonia::default::get_probe()
            .format(
                &hint,
                mss,
                &FormatOptions::default(),
                &MetadataOptions::default(),
            )
            .map_err(|e| EngineError::Decode(e.to_string()))?;
        let mut format = probed.format;
        let st = format
            .default_track()
            .ok_or_else(|| EngineError::Decode("no default audio track".into()))?;
        let params = st.codec_params.clone();
        if params.codec == symphonia::core::codecs::CODEC_TYPE_NULL {
            return Err(EngineError::UnsupportedCodec("unknown codec".into()));
        }
        let is_opus = params.codec == symphonia::core::codecs::CODEC_TYPE_OPUS;
        let src_rate = if is_opus {
            48_000
        } else {
            params
                .sample_rate
                .unwrap_or(info.sample_rate.unwrap_or(44_100))
                .max(1)
        };
        let src_channels = params
            .channels
            .map(|c| c.count())
            .unwrap_or(info.channels.unwrap_or(2) as usize)
            .max(1);
        let time_base = params.time_base;
        if info.duration_ms <= 0 {
            if let Some(n_frames) = params.n_frames {
                let dur = match time_base {
                    Some(tb) if tb.denom > 0 => {
                        (u128::from(n_frames) * u128::from(tb.numer) * 1000) / u128::from(tb.denom)
                    }
                    _ => (u128::from(n_frames) * 1000) / u128::from(src_rate.max(1)),
                };
                if dur > 0 {
                    info.duration_ms = dur.min(i64::MAX as u128) as i64;
                }
            }
        }
        info.sample_rate.get_or_insert(src_rate);
        info.channels.get_or_insert(src_channels as u32);
        if info.bit_depth.is_none() {
            info.bit_depth = params.bits_per_sample;
        }
        let (decoder, opus_decoder) = if is_opus {
            let opus = opus_rs::OpusDecoder::new(48_000, src_channels)
                .map_err(|e| EngineError::UnsupportedCodec(format!("opus decoder init: {e}")))?;
            (None, Some(opus))
        } else {
            let native = symphonia::default::get_codecs()
                .make(&params, &DecoderOptions::default())
                .map_err(|e| match e {
                    SymphoniaError::Unsupported(_) => EngineError::UnsupportedCodec(e.to_string()),
                    _ => EngineError::Decode(e.to_string()),
                })?;
            (Some(native), None)
        };
        let pre_skip = if is_opus {
            params.delay.unwrap_or(0) as u64
        } else {
            0
        };
        let track_id = st.id;
        let initial_pos_ms = seek_ms.unwrap_or(0).max(0) as u64;
        let discard_src_frames = if initial_pos_ms > 0 {
            let target = symphonia::core::units::Time::new(
                initial_pos_ms / 1000,
                ((initial_pos_ms % 1000) as f64) / 1000.0,
            );
            let seek_to = symphonia::core::formats::SeekTo::Time {
                time: target,
                track_id: Some(track_id),
            };
            match format.seek(symphonia::core::formats::SeekMode::Accurate, seek_to) {
                Ok(seeked) => compute_seek_discard_frames(
                    initial_pos_ms,
                    pre_skip,
                    &seeked,
                    time_base,
                    src_rate,
                ),
                Err(_) => {
                    let discard = initial_pos_ms as u128 * src_rate as u128 / 1000;
                    discard.min(u64::MAX as u128) as u64 + pre_skip
                }
            }
        } else {
            pre_skip
        };
        Ok(Self {
            format,
            decoder,
            opus_decoder,
            opus_buf: vec![0.0; 5760 * src_channels],
            pre_skip,
            track_id,
            src_rate,
            src_channels,
            time_base,
            resampler: StereoResampler::new(
                src_rate,
                src_channels,
                out_rate,
                out_channels as usize,
            ),
            sample_buf: None,
            dsp: DspProcessor::new(out_rate, out_channels as usize),
            dsp_scratch: Vec::with_capacity(4096),
            info,
            initial_pos_ms,
            discard_src_frames,
            finished: false,
            failure: None,
        })
    }
}

pub(crate) enum Command {
    Play(Vec<EngineTrack>, usize, u64),
    Switch(EngineTrack),
    Seek(i64),
    TruncateUpcoming,
    Stop,
}

struct Active {
    tracks: VecDeque<(EngineTrack, i64)>,
    current: Option<DecoderState>,
    queue_index: usize,
}

fn update_track_state(shared: &Shared, active: &Active, info: &PlayableTrack) {
    let rate = shared.output.sample_rate as u64;
    let start = active.current.as_ref().map(|c| c.initial_pos_ms).unwrap_or(0);
    shared.start_ms.store(start, Ordering::Relaxed);
    shared.pending_seek_ms.store(-1, Ordering::Release);
    let mut state = shared.state.lock().unwrap_or_else(|e| e.into_inner());
    state.status = if shared.paused.load(Ordering::Acquire) {
        PlaybackStatus::Paused
    } else {
        PlaybackStatus::Playing
    };
    state.track_id = Some(info.track_id.clone());
    state.source_id = Some(info.source_id.clone());
    state.title = Some(info.title.clone());
    state.artists = info.artists.clone();
    state.duration_ms = info.duration_ms;
    state.queue_index = Some(active.queue_index);
    state.error = None;
    state.position_ms = start as i64;
    state.chain.source_kind = match info.source_category {
        sonora_core::ProviderCategory::Local => "local",
        sonora_core::ProviderCategory::Nas => "nas",
        sonora_core::ProviderCategory::Cloud => "cloud",
    }
    .into();
    state.chain.source_label = info.source_label.clone();
    state.chain.source_spec = format!(
        "{} · {} Hz · {} bit · {} ch",
        info.codec.clone().unwrap_or_else(|| "PCM".into()),
        info.sample_rate.unwrap_or(rate as u32),
        info.bit_depth.unwrap_or(0),
        info.channels.unwrap_or(2)
    );
    state.chain.active_codec = info.codec.clone();
    state.chain.active_sample_rate = info.sample_rate;
    state.chain.active_bit_depth = info.bit_depth;
    state.chain.decoder = AUDIO_CORE_LABEL.into();
    state.revision = state.revision.wrapping_add(1);
}

fn push_events(shared: &Shared, ev: EngineEvent) {
    if let Ok(mut q) = shared.events.lock() {
        q.push_back(ev);
    }
}

fn gain_for(shared: &Shared, info: &PlayableTrack) -> (f32, Option<f64>) {
    if !shared.replay_gain.load(Ordering::Relaxed) {
        return (1.0, None);
    }
    let Some(db) = info.gain_db else {
        return (1.0, None);
    };
    let mut gain = 10.0f64.powf(db / 20.0);
    if let Some(peak) = info.gain_peak {
        if peak > 0.0 && gain * peak > 1.0 {
            gain = 1.0 / peak;
        }
    }
    (gain as f32, Some(20.0 * gain.log10()))
}

/// Normalise decoded interleaved PCM into output-rate frames and push them
/// into the lock-free ring without EVER dropping decoded samples. Any tail that
/// does not fit yet stays in `ds.resampler.pending` and is drained before the
/// next packet is decoded.
fn feed_pcm(
    ds: &mut DecoderState,
    samples: &[f32],
    gain: f32,
    shared: &Arc<Shared>,
    prod: &mut HeapProd<Frame>,
    epoch: u32,
) -> bool {
    let ch = ds.src_channels;
    let ver = shared.dsp_version.load(Ordering::Acquire);
    let prev_pending_len = ds.resampler.pending.len();
    let mut stack_scaled = [0.0f32; 8];
    let mut heap_scaled: Vec<f32> = Vec::new();
    for frame in samples.chunks_exact(ch) {
        if ds.discard_src_frames > 0 {
            ds.discard_src_frames -= 1;
            continue;
        }
        if (gain - 1.0).abs() <= f32::EPSILON {
            ds.resampler.push_frame(frame);
        } else if ch <= stack_scaled.len() {
            for (dst, src) in stack_scaled[..ch].iter_mut().zip(frame.iter()) {
                *dst = *src * gain;
            }
            ds.resampler.push_frame(&stack_scaled[..ch]);
        } else {
            heap_scaled.clear();
            heap_scaled.extend(frame.iter().map(|v| v * gain));
            ds.resampler.push_frame(&heap_scaled);
        }
    }
    if ver > 0 || ds.dsp.is_active() {
        if let Ok(settings) = shared.dsp.lock() {
            ds.dsp.sync(&settings, ver);
        }
        if ds.dsp.is_active() && ds.resampler.pending.len() > prev_pending_len {
            ds.dsp_scratch.clear();
            ds.dsp_scratch
                .extend(ds.resampler.pending.drain(prev_pending_len..));
            ds.dsp.process_interleaved(&mut ds.dsp_scratch);
            ds.resampler.pending.extend(ds.dsp_scratch.iter().copied());
        }
    }
    drain_pending(ds, shared, prod, epoch) > 0
}

fn drain_pending(
    ds: &mut DecoderState,
    shared: &Arc<Shared>,
    prod: &mut HeapProd<Frame>,
    epoch: u32,
) -> u64 {
    let mut pushed = 0u64;
    while let Some(s) = ds.resampler.pending.pop_front() {
        if prod.try_push(Frame { sample: s, epoch }).is_ok() {
            pushed += 1;
        } else {
            ds.resampler.pending.push_front(s);
            break;
        }
    }
    if pushed > 0 {
        shared.active_queued.fetch_add(pushed, Ordering::Release);
    }
    pushed
}

enum Flow {
    Continue,
    Stop,
    Replace(Box<Command>),
}

fn wait_for_drain(rx: &Receiver<Command>, shared: &Arc<Shared>) -> Flow {
    loop {
        match rx.try_recv() {
            Ok(Command::Stop) => {
                shared.epoch.fetch_add(1, Ordering::AcqRel);
                let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
                st.status = PlaybackStatus::Stopped;
                st.position_ms = 0;
                st.track_id = None;
                return Flow::Stop;
            }
            Ok(Command::TruncateUpcoming) => {}
            Ok(other) => return Flow::Replace(Box::new(other)),
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => return Flow::Stop,
        }
        let queued = shared.active_queued.load(Ordering::Acquire);
        let played = shared.active_consumed.load(Ordering::Acquire);
        if queued > 0 && played >= queued {
            let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            st.status = PlaybackStatus::Stopped;
            st.position_ms = st.duration_ms;
            st.revision = st.revision.wrapping_add(1);
            return Flow::Continue;
        }
        std::thread::sleep(if shared.paused.load(Ordering::Relaxed) {
            Duration::from_millis(5)
        } else {
            Duration::from_millis(1)
        });
    }
}

fn run_active(
    rx: &Receiver<Command>,
    prod: &mut HeapProd<Frame>,
    shared: &Arc<Shared>,
    active: &mut Active,
) -> Flow {
    loop {
        if active.tracks.is_empty()
            && active.current.as_ref().map(|d| d.finished).unwrap_or(false)
        {
            return wait_for_drain(rx, shared);
        }
        if active.current.is_none() {
            let Some((track, start_ms)) = active.tracks.pop_front() else {
                return wait_for_drain(rx, shared);
            };
            let info_on_error = track.info.clone();
            match DecoderState::open(
                track,
                shared.output.sample_rate,
                shared.output.channels,
                if start_ms > 0 { Some(start_ms) } else { None },
            ) {
                Ok(d) => active.current = Some(d),
                Err(e) => {
                    let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.status = PlaybackStatus::Error;
                    st.error = Some(e.to_string());
                    st.track_id = Some(info_on_error.track_id.clone());
                    st.source_id = Some(info_on_error.source_id.clone());
                    st.title = Some(info_on_error.title.clone());
                    st.artists = info_on_error.artists.clone();
                    st.duration_ms = info_on_error.duration_ms;
                    st.queue_index = Some(active.queue_index);
                    st.position_ms = start_ms;
                    st.revision = st.revision.wrapping_add(1);
                    shared.paused.store(true, Ordering::Release);
                    // Leave the active queue parked. App-core owns source
                    // selection and can recover at the same timestamp from a
                    // different online candidate through play_queue/switch_source.
                    return Flow::Continue;
                }
            }
            let info = active.current.as_ref().unwrap().info.clone();
            update_track_state(shared, active, &info);
            let (gain, applied) = gain_for(shared, &info);
            shared
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .chain
                .replay_gain_enabled = shared.replay_gain.load(Ordering::Relaxed);
            let mode = shared
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .chain
                .replay_gain_mode
                .clone();
            let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            st.chain.replay_gain_mode = mode;
            st.chain.replay_gain_db = info.gain_db;
            st.chain.replay_gain_peak = info.gain_peak;
            st.chain.replay_gain_applied_db = applied;
            drop(st);
            let _ = gain;
            push_events(
                shared,
                EngineEvent::TrackStarted {
                    track_id: info.track_id.clone(),
                },
            );
        }
        // Check control messages between packets so long tracks remain responsive.
        match rx.try_recv() {
            Ok(Command::Stop) => {
                shared.epoch.fetch_add(1, Ordering::AcqRel);
                let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
                st.status = PlaybackStatus::Stopped;
                st.position_ms = 0;
                st.track_id = None;
                return Flow::Stop;
            }
            Ok(Command::TruncateUpcoming) => {
                active.tracks.clear();
            }
            Ok(other) => return Flow::Replace(Box::new(other)),
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => return Flow::Stop,
        }
        let epoch = shared.epoch.load(Ordering::Acquire);
        let mut produced_any = false;
        let mut track_finished = false;
        {
            let Some(ds) = active.current.as_mut() else {
                continue;
            };
            let (gain, _) = gain_for(shared, &ds.info);
            // Drain any leftover samples from the previous decoded packet FIRST;
            // never decode a new packet while pending audio still waits for ring space.
            if !ds.resampler.pending.is_empty() {
                let pushed = drain_pending(ds, shared, prod, epoch);
                if pushed > 0 {
                    produced_any = true;
                }
                if !ds.resampler.pending.is_empty() {
                    if !produced_any {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    continue;
                }
            }
            match ds.format.next_packet() {
                Ok(packet) => {
                    if packet.track_id() != ds.track_id {
                        continue;
                    }
                    if ds.opus_decoder.is_some() {
                        let mut pcm = std::mem::take(&mut ds.opus_buf);
                        let max_per_channel = if ds.src_channels * 5760 <= pcm.len() {
                            5760
                        } else {
                            pcm.len() / ds.src_channels
                        };
                        let result = ds.opus_decoder.as_mut().unwrap().decode(
                            &packet.data,
                            max_per_channel,
                            &mut pcm,
                        );
                        match result {
                            Ok(frames) => {
                                if feed_pcm(
                                    ds,
                                    &pcm[..frames.saturating_mul(ds.src_channels)],
                                    gain,
                                    shared,
                                    prod,
                                    epoch,
                                ) {
                                    produced_any = true;
                                }
                            }
                            Err(e) => {
                                ds.failure = Some(format!("opus decode error: {e}"));
                                ds.finished = true;
                            }
                        }
                        ds.opus_buf = pcm;
                    } else {
                        let mut sample_buf = ds.sample_buf.take();
                        let decoded = ds.decoder.as_mut().unwrap().decode(&packet);
                        match decoded {
                            Ok(decoded) => {
                                if sample_buf
                                    .as_ref()
                                    .map(|b| b.capacity() < decoded.capacity())
                                    .unwrap_or(true)
                                {
                                    sample_buf = Some(SampleBuffer::<f32>::new(
                                        decoded.capacity() as u64,
                                        *decoded.spec(),
                                    ));
                                }
                                let buf = sample_buf.as_mut().unwrap();
                                buf.copy_interleaved_ref(decoded);
                                if feed_pcm(ds, buf.samples(), gain, shared, prod, epoch) {
                                    produced_any = true;
                                }
                            }
                            Err(SymphoniaError::DecodeError(_)) => {}
                            Err(e) => {
                                ds.failure = Some(format!("decode stream error: {e}"));
                                ds.finished = true;
                            }
                        }
                        ds.sample_buf = sample_buf;
                    }
                }
                Err(SymphoniaError::IoError(e))
                    if e.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    let prev_pending_len = ds.resampler.pending.len();
                    ds.resampler.flush();
                    if ds.dsp.is_active() && ds.resampler.pending.len() > prev_pending_len {
                        ds.dsp_scratch.clear();
                        ds.dsp_scratch
                            .extend(ds.resampler.pending.drain(prev_pending_len..));
                        ds.dsp.process_interleaved(&mut ds.dsp_scratch);
                        ds.resampler.pending.extend(ds.dsp_scratch.iter().copied());
                    }
                    while let Some(s) = ds.resampler.pending.pop_front() {
                        loop {
                            match prod.try_push(Frame { sample: s, epoch }) {
                                Ok(()) => {
                                    shared.active_queued.fetch_add(1, Ordering::Release);
                                    produced_any = true;
                                    break;
                                }
                                Err(_) => match rx.try_recv() {
                                    Ok(Command::Stop) => {
                                        shared.epoch.fetch_add(1, Ordering::AcqRel);
                                        let mut st = shared
                                            .state
                                            .lock()
                                            .unwrap_or_else(|e| e.into_inner());
                                        st.status = PlaybackStatus::Stopped;
                                        st.position_ms = 0;
                                        st.track_id = None;
                                        return Flow::Stop;
                                    }
                                    Ok(Command::TruncateUpcoming) => {
                                        active.tracks.clear();
                                    }
                                    Ok(other) => return Flow::Replace(Box::new(other)),
                                    Err(TryRecvError::Disconnected) => return Flow::Stop,
                                    Err(TryRecvError::Empty) => {
                                        std::thread::sleep(Duration::from_micros(300));
                                    }
                                },
                            }
                        }
                    }
                    track_finished = true;
                }
                Err(SymphoniaError::ResetRequired) => {
                    ds.finished = true;
                }
                Err(e) => {
                    ds.failure = Some(format!("read stream error: {e}"));
                    ds.finished = true;
                }
            }
        }
        if let Some((reason, info, position)) = active.current.as_ref().and_then(|cur| {
            cur.failure
                .as_ref()
                .map(|failure| (failure.clone(), cur.info.clone(), shared.position_ms()))
        }) {
            let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            st.status = PlaybackStatus::Error;
            st.error = Some(reason);
            st.track_id = Some(info.track_id.clone());
            st.source_id = Some(info.source_id.clone());
            st.title = Some(info.title.clone());
            st.artists = info.artists.clone();
            st.duration_ms = info.duration_ms;
            st.position_ms = position;
            st.queue_index = Some(active.queue_index);
            st.revision = st.revision.wrapping_add(1);
            shared.paused.store(true, Ordering::Release);
            // Preserve Error + identity + presented position so AppCore can
            // re-open the same timestamp on another online physical source.
            return Flow::Continue;
        }
        if track_finished
            || active
                .current
                .as_ref()
                .map(|d| d.finished && d.resampler.pending.is_empty())
                .unwrap_or(false)
        {
            if active.tracks.is_empty() {
                // Retain the finished format reader until the ring drains so
                // seeking the last buffered track still has a reader to seek.
                if let Some(cur) = active.current.as_mut() {
                    cur.finished = true;
                }
            } else {
                let old = active.current.take().unwrap();
                push_events(
                    shared,
                    EngineEvent::TrackEnded {
                        track_id: old.info.track_id.clone(),
                    },
                );
                // Snapshot exact queued sample boundary so Track N+1 reports
                // elapsed time starting at 0 ms while Track N finishes draining
                // gaplessly out of the lock-free ring buffer.
                let boundary = shared.active_queued.load(Ordering::Acquire);
                shared.track_base_consumed.store(boundary, Ordering::Release);
                active.queue_index += 1;
            }
        }
        if !produced_any {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

pub(crate) fn run_worker(rx: Receiver<Command>, mut prod: HeapProd<Frame>, shared: Arc<Shared>) {
    loop {
        match rx.recv() {
            Ok(Command::Play(tracks, start, resume_ms)) => {
                if start >= tracks.len() {
                    let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.status = PlaybackStatus::Error;
                    st.error = Some(EngineError::InvalidQueueIndex(start).to_string());
                    continue;
                }
                let v: VecDeque<(EngineTrack, i64)> = tracks
                    .into_iter()
                    .enumerate()
                    .skip(start)
                    .map(|(offset, t)| (t, if offset == start { resume_ms as i64 } else { 0 }))
                    .collect();
                shared.epoch.fetch_add(1, Ordering::AcqRel);
                shared.active_queued.store(0, Ordering::Release);
                shared.active_consumed.store(0, Ordering::Release);
                shared.track_base_consumed.store(0, Ordering::Release);
                let mut active = Active {
                    tracks: v,
                    current: None,
                    queue_index: start,
                };
                loop {
                    match run_active(&rx, &mut prod, &shared, &mut active) {
                        Flow::Continue => break,
                        Flow::Stop => break,
                        Flow::Replace(cmd) => match *cmd {
                            Command::Play(tracks, start, resume_ms) => {
                                if start >= tracks.len() {
                                    break;
                                }
                                active = Active {
                                    tracks: tracks
                                        .into_iter()
                                        .enumerate()
                                        .skip(start)
                                        .map(|(offset, t)| {
                                            (t, if offset == start { resume_ms as i64 } else { 0 })
                                        })
                                        .collect(),
                                    current: None,
                                    queue_index: start,
                                };
                                shared.epoch.fetch_add(1, Ordering::AcqRel);
                                shared.active_queued.store(0, Ordering::Release);
                                shared.active_consumed.store(0, Ordering::Release);
                                shared.track_base_consumed.store(0, Ordering::Release);
                                shared.pending_seek_ms.store(-1, Ordering::Release);
                            }
                            Command::Switch(track) => {
                                let pos = shared.position_ms();
                                let tid = track.info.track_id.clone();
                                let sid = track.info.source_id.clone();
                                match DecoderState::open(
                                    track,
                                    shared.output.sample_rate,
                                    shared.output.channels,
                                    (pos > 0).then_some(pos),
                                ) {
                                    Ok(new_ds) => {
                                        shared.epoch.fetch_add(1, Ordering::AcqRel);
                                        shared.active_queued.store(0, Ordering::Release);
                                        shared.active_consumed.store(0, Ordering::Release);
                                        shared.track_base_consumed.store(0, Ordering::Release);
                                        shared.pending_seek_ms.store(-1, Ordering::Release);
                                        let info = new_ds.info.clone();
                                        active.current = Some(new_ds);
                                        update_track_state(&shared, &active, &info);
                                        push_events(
                                            &shared,
                                            EngineEvent::SourceSwitched {
                                                track_id: tid,
                                                source_id: sid,
                                                position_ms: pos,
                                            },
                                        );
                                    }
                                    Err(e) => {
                                        if let Ok(mut st) = shared.state.lock() {
                                            st.error = Some(format!(
                                                "切换音源失败，已保留原音源: {e}"
                                            ));
                                            st.revision = st.revision.wrapping_add(1);
                                        }
                                    }
                                }
                            }
                            Command::Seek(ms) => {
                                let pos = ms.max(0);
                                if active.current.is_none() {
                                    if let Some((_, front_start)) = active.tracks.front_mut() {
                                        *front_start = pos;
                                    }
                                } else if let Some(cur) = active.current.as_mut() {
                                    let target = symphonia::core::units::Time::new(
                                        pos as u64 / 1000,
                                        ((pos as u64 % 1000) as f64) / 1000.0,
                                    );
                                    let seek_to = symphonia::core::formats::SeekTo::Time {
                                        time: target,
                                        track_id: Some(cur.track_id),
                                    };
                                    match cur.format.seek(
                                        symphonia::core::formats::SeekMode::Accurate,
                                        seek_to,
                                    ) {
                                        Ok(seeked) => {
                                            shared.epoch.fetch_add(1, Ordering::AcqRel);
                                            shared.active_queued.store(0, Ordering::Release);
                                            shared.active_consumed.store(0, Ordering::Release);
                                            shared
                                                .track_base_consumed
                                                .store(0, Ordering::Release);
                                            shared.start_ms.store(pos as u64, Ordering::Relaxed);
                                            shared.pending_seek_ms.store(-1, Ordering::Release);
                                            if let Some(decoder) = cur.decoder.as_mut() {
                                                decoder.reset();
                                            }
                                            if cur.opus_decoder.is_some() {
                                                match opus_rs::OpusDecoder::new(
                                                    48_000,
                                                    cur.src_channels,
                                                ) {
                                                    Ok(opus) => cur.opus_decoder = Some(opus),
                                                    Err(e) => {
                                                        cur.failure = Some(format!(
                                                            "opus decoder reset: {e}"
                                                        ))
                                                    }
                                                }
                                            }
                                            cur.resampler = StereoResampler::new(
                                                cur.src_rate,
                                                cur.src_channels,
                                                shared.output.sample_rate,
                                                shared.output.channels as usize,
                                            );
                                            cur.dsp = DspProcessor::new(
                                                shared.output.sample_rate,
                                                shared.output.channels as usize,
                                            );
                                            cur.discard_src_frames = compute_seek_discard_frames(
                                                pos as u64,
                                                cur.pre_skip,
                                                &seeked,
                                                cur.time_base,
                                                cur.src_rate,
                                            );
                                            cur.finished = false;
                                            if let Ok(mut st) = shared.state.lock() {
                                                st.position_ms = pos;
                                                st.revision = st.revision.wrapping_add(1);
                                            }
                                            push_events(
                                                &shared,
                                                EngineEvent::Seeked { position_ms: pos },
                                            );
                                        }
                                        Err(_) => {
                                            shared.pending_seek_ms.store(-1, Ordering::Release);
                                            if let Ok(mut st) = shared.state.lock() {
                                                st.error =
                                                    Some("this format could not seek".into());
                                                st.revision = st.revision.wrapping_add(1);
                                            }
                                        }
                                    }
                                }
                            }
                            Command::TruncateUpcoming => {
                                active.tracks.clear();
                            }
                            Command::Stop => {
                                shared.pending_seek_ms.store(-1, Ordering::Release);
                                break;
                            }
                        },
                    }
                }
            }
            Ok(Command::Stop) => {
                shared.epoch.fetch_add(1, Ordering::AcqRel);
                shared.pending_seek_ms.store(-1, Ordering::Release);
                let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
                st.status = PlaybackStatus::Stopped;
                st.position_ms = 0;
            }
            Ok(Command::Seek(_)) | Ok(Command::Switch(_)) | Ok(Command::TruncateUpcoming) => {}
            Err(_) => break,
        }
    }
}
