//! Audio output backend (cpal hardware stream + virtual test sink) and the
//! lock-free real-time sample consumer callback.

use crate::{EngineError, Frame, Shared};
use ringbuf::traits::Consumer;
use ringbuf::HeapCons;
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum OutputBackendKind {
    Cpal,
    Virtual,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutputInfo {
    pub backend: OutputBackendKind,
    pub device_name: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub sample_format: String,
    pub bit_depth: u32,
    pub estimated_latency_ms: f64,
}

pub(crate) fn consume_into<T: cpal::Sample + cpal::FromSample<f32>>(
    data: &mut [T],
    cons: &mut HeapCons<Frame>,
    shared: &Shared,
) {
    let epoch = shared.epoch.load(Ordering::Acquire);
    let target_gain = if shared.muted.load(Ordering::Relaxed) {
        0.0
    } else {
        f32::from_bits(shared.volume_bits.load(Ordering::Relaxed))
    };
    if shared.paused.load(Ordering::Relaxed) {
        // Reset smoothed gain to 0 so resuming ramps up click-free (~5 ms).
        shared.gain_smooth_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
        for s in data.iter_mut() {
            *s = T::from_sample(0.0f32);
        }
        return;
    }
    let mut cur_gain = f32::from_bits(shared.gain_smooth_bits.load(Ordering::Relaxed));
    let ramp_samples = (shared.output.sample_rate.max(8_000) as f32)
        * (shared.output.channels.max(1) as f32)
        * 0.005;
    let step = 1.0 / ramp_samples.max(1.0);
    let mut consumed_count = 0u64;
    let mut underrun_count = 0u64;
    for out in data.iter_mut() {
        loop {
            match cons.try_pop() {
                Some(frame) if frame.epoch != epoch => continue,
                Some(frame) => {
                    let diff = target_gain - cur_gain;
                    if diff.abs() <= step {
                        cur_gain = target_gain;
                    } else {
                        cur_gain += diff.signum() * step;
                    }
                    *out = T::from_sample(frame.sample * cur_gain);
                    consumed_count += 1;
                    break;
                }
                None => {
                    *out = T::from_sample(0.0f32);
                    underrun_count += 1;
                    break;
                }
            }
        }
    }
    shared.gain_smooth_bits.store(cur_gain.to_bits(), Ordering::Relaxed);
    // Single batched atomic update per callback instead of 1 RMW per sample.
    if consumed_count > 0 {
        shared.consumed.fetch_add(consumed_count, Ordering::Relaxed);
        shared.active_consumed.fetch_add(consumed_count, Ordering::Release);
    }
    if underrun_count > 0 {
        shared.underruns.fetch_add(underrun_count, Ordering::Relaxed);
        shared.underrun_pending.store(true, Ordering::Relaxed);
    }
}

/// Enumerate available audio output device names from the default cpal host.
pub fn list_output_devices() -> Vec<String> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = cpal::default_host();
    let Ok(devices) = host.output_devices() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for dev in devices {
        if let Ok(name) = dev.name() {
            let trimmed = name.trim();
            if !trimmed.is_empty() && !out.iter().any(|existing: &String| existing == trimmed) {
                out.push(trimmed.to_string());
            }
        }
    }
    out
}

pub(crate) fn resolve_output_device(preferred: Option<&str>) -> Result<cpal::Device, EngineError> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = cpal::default_host();
    if let Some(target) = preferred.map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(devices) = host.output_devices() {
            for dev in devices {
                if dev.name().ok().is_some_and(|n| n.trim() == target) {
                    return Ok(dev);
                }
            }
        }
    }
    host.default_output_device()
        .ok_or_else(|| EngineError::Output("no output device".into()))
}

pub(crate) fn negotiate_output_config(
    device: &cpal::Device,
) -> Result<cpal::SupportedStreamConfig, EngineError> {
    use cpal::traits::DeviceTrait;
    let mut supported = device
        .default_output_config()
        .map_err(|e| EngineError::Output(e.to_string()))?;
    // If the device's default sample format is unsupported (e.g. I24/F64), try
    // finding a compatible supported output config before failing.
    if !matches!(
        supported.sample_format(),
        cpal::SampleFormat::F32
            | cpal::SampleFormat::F64
            | cpal::SampleFormat::I16
            | cpal::SampleFormat::U16
            | cpal::SampleFormat::I32
            | cpal::SampleFormat::U32
    ) {
        if let Ok(configs) = device.supported_output_configs() {
            if let Some(alt) = configs
                .filter(|c| {
                    matches!(
                        c.sample_format(),
                        cpal::SampleFormat::F32 | cpal::SampleFormat::I16 | cpal::SampleFormat::I32
                    )
                })
                .map(|c| c.with_max_sample_rate())
                .next()
            {
                supported = alt;
            }
        }
    }
    Ok(supported)
}

pub(crate) fn output_info_from_config(
    device: &cpal::Device,
    supported: &cpal::SupportedStreamConfig,
) -> OutputInfo {
    use cpal::traits::DeviceTrait;
    let sample_format = supported.sample_format();
    let config: cpal::StreamConfig = supported.clone().into();
    let bit_depth = match sample_format {
        cpal::SampleFormat::F32 | cpal::SampleFormat::I32 | cpal::SampleFormat::U32 => 32,
        cpal::SampleFormat::F64 => 64,
        cpal::SampleFormat::I16 | cpal::SampleFormat::U16 => 16,
        _ => 16,
    };
    OutputInfo {
        backend: OutputBackendKind::Cpal,
        device_name: device.name().unwrap_or_else(|_| "系统默认输出".into()),
        sample_rate: config.sample_rate.0,
        channels: config.channels,
        sample_format: format!("{sample_format:?}"),
        bit_depth,
        // Device latency is not promoted to an exact hardware guarantee.
        estimated_latency_ms: (config.channels as f64 * 512.0 / config.sample_rate.0 as f64
            * 1000.0)
            .max(5.0),
    }
}

pub(crate) fn build_cpal_stream(
    shared: Arc<Shared>,
    cons: HeapCons<Frame>,
    preferred_device: Option<String>,
) -> Result<(cpal::Stream, OutputInfo), EngineError> {
    use cpal::traits::{DeviceTrait, StreamTrait};
    let device = resolve_output_device(preferred_device.as_deref())?;
    let supported = negotiate_output_config(&device)?;
    let sample_format = supported.sample_format();
    let config: cpal::StreamConfig = supported.clone().into();
    let err_shared = shared.clone();
    let err_fn = move |e| {
        err_shared.stream_lost.store(true, Ordering::Release);
        eprintln!("linxi audio stream lost: {e}");
    };
    let mut cons = Some(cons);
    macro_rules! build {
        ($t:ty) => {{
            let mut c = cons.take().unwrap();
            let sh = shared.clone();
            device.build_output_stream(
                &config,
                move |data: &mut [$t], _| consume_into(data, &mut c, &sh),
                err_fn,
                None,
            )
        }};
    }
    let stream = match sample_format {
        cpal::SampleFormat::F32 => build!(f32),
        cpal::SampleFormat::F64 => build!(f64),
        cpal::SampleFormat::I16 => build!(i16),
        cpal::SampleFormat::U16 => build!(u16),
        cpal::SampleFormat::I32 => build!(i32),
        cpal::SampleFormat::U32 => build!(u32),
        other => {
            return Err(EngineError::Output(format!(
                "unsupported device sample format: {other:?}"
            )))
        }
    }
    .map_err(|e| EngineError::Output(e.to_string()))?;
    stream.play().map_err(|e| EngineError::Output(e.to_string()))?;
    let info = output_info_from_config(&device, &supported);
    Ok((stream, info))
}

pub struct VirtualConsumer {
    pub(crate) inner: Mutex<HeapCons<Frame>>,
}

#[derive(Clone)]
pub struct VirtualSink {
    pub(crate) inner: Arc<VirtualConsumer>,
    pub(crate) shared: Arc<Shared>,
}

impl VirtualSink {
    pub fn render_frames(&self, frames: usize) -> Vec<f32> {
        let ch = self.shared.output.channels.max(1) as usize;
        let mut out = vec![0.0f32; frames.saturating_mul(ch)];
        if let Ok(mut cons) = self.inner.inner.lock() {
            consume_into(&mut out, &mut cons, &self.shared);
        }
        out
    }

    pub fn render_into(&self, out: &mut [f32]) {
        if let Ok(mut cons) = self.inner.inner.lock() {
            consume_into(out, &mut cons, &self.shared);
        }
    }

    pub fn advance_ms(&self, ms: u64) -> Vec<f32> {
        let ch = self.shared.output.channels.max(1) as u64;
        let frames = ((ms * self.shared.output.sample_rate as u64 * ch) / 1000) / ch;
        self.render_frames(frames as usize)
    }

    pub fn underruns(&self) -> u64 {
        self.shared.underruns.load(Ordering::Relaxed)
    }
}
