//! Pure-Rust real-time stereo DSP processor for Sonora / Linxi.
//!
//! Runs exclusively on the decoder thread BEFORE samples enter the lock-free
//! ring buffer, so the `cpal` real-time callback remains strictly wait-free.
//! Supports:
//! - True bit-exact passthrough when disabled
//! - 10-band graphic EQ (RBJ biquads)
//! - Arbitrary imported Equalizer APO / AutoEQ / Peace EQ parametric filters
//! - Bass boost (low-shelf) & vocal/air clarity (high-shelf)
//! - Mid/Side stereo widener + subtle Haas micro-delay for Dolby-style spatial presets
//! - Soft-knee `tanh` peak limiter so boosted bands never hard-clip

use sonora_core::{DspSettings, ParametricFilter};
use std::f64::consts::PI;

pub const GRAPHIC_BAND_FREQS: [f32; 10] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1_l: f64,
    z2_l: f64,
    z1_r: f64,
    z2_r: f64,
}

impl Biquad {
    fn peaking(freq_hz: f64, sample_rate: f64, q: f64, gain_db: f64) -> Self {
        let freq = freq_hz.clamp(10.0, sample_rate * 0.48);
        let q = q.clamp(0.1, 20.0);
        let a = 10.0f64.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * freq / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);
        let b0 = 1.0 + alpha * a;
        let b1 = -2.0 * cos_w0;
        let b2 = 1.0 - alpha * a;
        let a0 = 1.0 + alpha / a;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha / a;
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            ..Self::default()
        }
    }

    fn low_shelf(freq_hz: f64, sample_rate: f64, q: f64, gain_db: f64) -> Self {
        let freq = freq_hz.clamp(10.0, sample_rate * 0.48);
        let q = q.clamp(0.1, 10.0);
        let a = 10.0f64.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * freq / sample_rate;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / (2.0 * q);
        let sqrt_a2_alpha = 2.0 * a.sqrt() * alpha;
        let b0 = a * ((a + 1.0) - (a - 1.0) * cos_w0 + sqrt_a2_alpha);
        let b1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0);
        let b2 = a * ((a + 1.0) - (a - 1.0) * cos_w0 - sqrt_a2_alpha);
        let a0 = (a + 1.0) + (a - 1.0) * cos_w0 + sqrt_a2_alpha;
        let a1 = -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0);
        let a2 = (a + 1.0) + (a - 1.0) * cos_w0 - sqrt_a2_alpha;
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            ..Self::default()
        }
    }

    fn high_shelf(freq_hz: f64, sample_rate: f64, q: f64, gain_db: f64) -> Self {
        let freq = freq_hz.clamp(10.0, sample_rate * 0.48);
        let q = q.clamp(0.1, 10.0);
        let a = 10.0f64.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * freq / sample_rate;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / (2.0 * q);
        let sqrt_a2_alpha = 2.0 * a.sqrt() * alpha;
        let b0 = a * ((a + 1.0) + (a - 1.0) * cos_w0 + sqrt_a2_alpha);
        let b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0);
        let b2 = a * ((a + 1.0) + (a - 1.0) * cos_w0 - sqrt_a2_alpha);
        let a0 = (a + 1.0) - (a - 1.0) * cos_w0 + sqrt_a2_alpha;
        let a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cos_w0);
        let a2 = (a + 1.0) - (a - 1.0) * cos_w0 - sqrt_a2_alpha;
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            ..Self::default()
        }
    }

    #[inline]
    fn process_stereo(&mut self, l: f64, r: f64) -> (f64, f64) {
        let out_l = self.b0 * l + self.z1_l;
        self.z1_l = self.b1 * l - self.a1 * out_l + self.z2_l;
        self.z2_l = self.b2 * l - self.a2 * out_l;

        let out_r = self.b0 * r + self.z1_r;
        self.z1_r = self.b1 * r - self.a1 * out_r + self.z2_r;
        self.z2_r = self.b2 * r - self.a2 * out_r;
        (out_l, out_r)
    }
}

pub struct DspProcessor {
    sample_rate: u32,
    channels: usize,
    version: u64,
    enabled: bool,
    preamp_lin: f64,
    spatial_width: f64,
    filters: Vec<Biquad>,
    // Short ring delay (~1.5 ms max) on Side channel for subtle Dolby-like spatial ambience.
    haas_buf: Vec<f64>,
    haas_idx: usize,
    haas_delay: usize,
    haas_mix: f64,
    // Accumulator when processing single interleaved samples pushed from `drain_pending`.
    pending_l: Option<f32>,
}

impl DspProcessor {
    pub fn new(sample_rate: u32, channels: usize) -> Self {
        let max_delay = ((sample_rate as f64) * 0.002).ceil() as usize + 4;
        Self {
            sample_rate: sample_rate.max(8_000),
            channels: channels.max(1),
            version: u64::MAX,
            enabled: false,
            preamp_lin: 1.0,
            spatial_width: 1.0,
            filters: Vec::new(),
            haas_buf: vec![0.0; max_delay],
            haas_idx: 0,
            haas_delay: 0,
            haas_mix: 0.0,
            pending_l: None,
        }
    }

    pub fn sync(&mut self, settings: &DspSettings, version: u64) {
        if self.version == version {
            return;
        }
        self.version = version;
        self.enabled = settings.enabled;
        self.filters.clear();
        self.pending_l = None;
        self.haas_buf.fill(0.0);
        self.haas_idx = 0;

        if !settings.enabled {
            self.preamp_lin = 1.0;
            self.spatial_width = 1.0;
            self.haas_delay = 0;
            self.haas_mix = 0.0;
            return;
        }

        let sr = self.sample_rate as f64;
        self.preamp_lin = 10.0f64.powf(settings.preamp_db.clamp(-18.0, 12.0) as f64 / 20.0);
        self.spatial_width = settings.spatial_width.clamp(0.5, 1.8) as f64;

        let extra_width = (self.spatial_width - 1.0).max(0.0);
        if extra_width > 0.05 {
            let ms = (0.35 + extra_width * 0.95).clamp(0.35, 1.4);
            self.haas_delay = ((sr * ms / 1000.0) as usize).clamp(1, self.haas_buf.len().saturating_sub(1));
            self.haas_mix = (extra_width * 0.22).clamp(0.0, 0.22);
        } else {
            self.haas_delay = 0;
            self.haas_mix = 0.0;
        }

        if settings.bass_boost.abs() > 0.05 {
            self.filters
                .push(Biquad::low_shelf(90.0, sr, 0.707, settings.bass_boost.clamp(-6.0, 12.0) as f64));
        }
        if settings.clarity.abs() > 0.05 {
            self.filters
                .push(Biquad::high_shelf(6500.0, sr, 0.707, settings.clarity.clamp(-6.0, 10.0) as f64));
        }
        for (idx, &gain_db) in settings.bands_db.iter().enumerate() {
            if gain_db.abs() > 0.05 {
                let freq = GRAPHIC_BAND_FREQS[idx] as f64;
                if freq < sr * 0.48 {
                    self.filters
                        .push(Biquad::peaking(freq, sr, 1.41, gain_db.clamp(-15.0, 15.0) as f64));
                }
            }
        }
        for pf in &settings.imported_filters {
            if pf.gain_db.abs() <= 0.01 || pf.freq_hz <= 0.0 {
                continue;
            }
            let freq = pf.freq_hz as f64;
            if freq >= sr * 0.48 {
                continue;
            }
            let gain = pf.gain_db.clamp(-24.0, 24.0) as f64;
            let q = pf.q.clamp(0.1, 20.0) as f64;
            let bq = match pf.kind.as_str() {
                "lsc" | "ls" | "low_shelf" => Biquad::low_shelf(freq, sr, q, gain),
                "hsc" | "hs" | "high_shelf" => Biquad::high_shelf(freq, sr, q, gain),
                _ => Biquad::peaking(freq, sr, q, gain),
            };
            self.filters.push(bq);
        }
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        self.enabled
    }

    /// Process one stereo frame `(l, r)` in-place. Returns bit-exact input when disabled.
    #[inline]
    pub fn process_stereo_frame(&mut self, l_in: f32, r_in: f32) -> (f32, f32) {
        if !self.enabled {
            return (l_in, r_in);
        }
        let mut l = l_in as f64 * self.preamp_lin;
        let mut r = r_in as f64 * self.preamp_lin;
        for f in &mut self.filters {
            let (nl, nr) = f.process_stereo(l, r);
            l = nl;
            r = nr;
        }
        if (self.spatial_width - 1.0).abs() > 0.01 {
            let mid = 0.5 * (l + r);
            let mut side = 0.5 * (l - r) * self.spatial_width;
            if self.haas_delay > 0 && self.haas_mix > 0.0 && !self.haas_buf.is_empty() {
                let len = self.haas_buf.len();
                let read_idx = (self.haas_idx + len - self.haas_delay) % len;
                let delayed = self.haas_buf[read_idx];
                self.haas_buf[self.haas_idx] = side;
                self.haas_idx = (self.haas_idx + 1) % len;
                side += delayed * self.haas_mix;
            }
            l = mid + side;
            r = mid - side;
        }
        // Soft-knee peak limiter preventing hard digital clipping above 0.995.
        (soft_limit(l) as f32, soft_limit(r) as f32)
    }

    /// Process one mono sample through preamp, active EQ/shelf/APO filters, and soft limiter.
    #[inline]
    pub fn process_mono_sample(&mut self, s_in: f32) -> f32 {
        if !self.enabled {
            return s_in;
        }
        let mut x = s_in as f64 * self.preamp_lin;
        for f in &mut self.filters {
            x = f.process_stereo(x, x).0;
        }
        soft_limit(x) as f32
    }

    /// Process an interleaved PCM buffer in-place (supports mono, stereo, and multichannel).
    pub fn process_interleaved(&mut self, samples: &mut [f32]) {
        if !self.enabled {
            return;
        }
        if self.channels == 2 {
            let mut i = 0;
            if let Some(prev_l) = self.pending_l.take() {
                if let Some(r_slot) = samples.first_mut() {
                    let (_ol, or) = self.process_stereo_frame(prev_l, *r_slot);
                    // Preserve stereo separation: output the processed right channel
                    // sample paired with `prev_l` instead of collapsing to mono.
                    *r_slot = or;
                    i = 1;
                }
            }
            while i + 1 < samples.len() {
                let (ol, or) = self.process_stereo_frame(samples[i], samples[i + 1]);
                samples[i] = ol;
                samples[i + 1] = or;
                i += 2;
            }
            if i < samples.len() {
                self.pending_l = Some(samples[i]);
            }
        } else if self.channels == 1 {
            for s in samples.iter_mut() {
                *s = self.process_mono_sample(*s);
            }
        } else {
            for frame in samples.chunks_exact_mut(self.channels) {
                let (ol, or) = self.process_stereo_frame(frame[0], frame[1]);
                frame[0] = ol;
                frame[1] = or;
                for ch in &mut frame[2..] {
                    *ch = soft_limit(*ch as f64 * self.preamp_lin) as f32;
                }
            }
        }
    }
}

#[inline]
fn soft_limit(x: f64) -> f64 {
    const KNEE: f64 = 0.85;
    const CEIL: f64 = 0.995;
    let abs = x.abs();
    if abs <= KNEE {
        x
    } else {
        let sign = x.signum();
        let over = (abs - KNEE) / (CEIL - KNEE);
        sign * (KNEE + (CEIL - KNEE) * over.tanh())
    }
}

/// Built-in tuning preset factory (including Dolby-style spatial cinema/concert profiles).
pub fn preset_settings(preset_id: &str) -> DspSettings {
    match preset_id {
        "dolby_cinema" => DspSettings {
            enabled: true,
            preset: "dolby_cinema".into(),
            preamp_db: -2.0,
            bands_db: [3.5, 4.0, 2.5, 0.5, -0.5, 0.0, 1.5, 2.5, 3.0, 2.5],
            spatial_width: 1.48,
            bass_boost: 3.5,
            clarity: 2.0,
            imported_name: None,
            imported_filters: Vec::new(),
        },
        "dolby_concert" => DspSettings {
            enabled: true,
            preset: "dolby_concert".into(),
            preamp_db: -1.8,
            bands_db: [2.0, 2.5, 1.5, 0.0, 0.0, 1.0, 2.0, 3.0, 3.5, 3.0],
            spatial_width: 1.60,
            bass_boost: 2.0,
            clarity: 2.5,
            imported_name: None,
            imported_filters: Vec::new(),
        },
        "vinyl_warm" => DspSettings {
            enabled: true,
            preset: "vinyl_warm".into(),
            preamp_db: -1.5,
            bands_db: [2.5, 3.0, 2.5, 1.5, 0.5, 0.0, -0.5, -1.0, -1.5, -2.5],
            spatial_width: 1.08,
            bass_boost: 2.0,
            clarity: 0.0,
            imported_name: None,
            imported_filters: Vec::new(),
        },
        "vocal_clarity" => DspSettings {
            enabled: true,
            preset: "vocal_clarity".into(),
            preamp_db: -1.5,
            bands_db: [-1.5, -1.0, 0.0, 1.0, 2.5, 3.5, 3.0, 2.0, 1.0, 0.5],
            spatial_width: 1.05,
            bass_boost: 0.0,
            clarity: 3.0,
            imported_name: None,
            imported_filters: Vec::new(),
        },
        "deep_bass" => DspSettings {
            enabled: true,
            preset: "deep_bass".into(),
            preamp_db: -3.0,
            bands_db: [6.0, 5.5, 4.0, 1.5, 0.0, -0.5, 0.0, 1.0, 1.5, 1.0],
            spatial_width: 1.15,
            bass_boost: 4.5,
            clarity: 0.5,
            imported_name: None,
            imported_filters: Vec::new(),
        },
        "studio" => DspSettings {
            enabled: true,
            preset: "studio".into(),
            preamp_db: 0.0,
            bands_db: [0.0; 10],
            spatial_width: 1.0,
            bass_boost: 0.0,
            clarity: 0.5,
            imported_name: None,
            imported_filters: Vec::new(),
        },
        _ => DspSettings::default(),
    }
}

/// Parse a 3rd-party EQ profile from Equalizer APO / AutoEQ / Peace EQ (`.txt`) or JSON (`.json`).
pub fn parse_third_party_profile(name: &str, content: &str) -> Result<DspSettings, String> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err("文件内容为空".into());
    }
    if trimmed.starts_with('{') {
        let mut parsed: DspSettings = serde_json::from_str(trimmed)
            .map_err(|e| format!("JSON 调音文件格式错误：{e}"))?;
        let finite_or = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        parsed.preamp_db = finite_or(parsed.preamp_db, 0.0).clamp(-18.0, 12.0);
        for band in &mut parsed.bands_db {
            *band = finite_or(*band, 0.0).clamp(-15.0, 15.0);
        }
        parsed.spatial_width = finite_or(parsed.spatial_width, 1.0).clamp(0.5, 1.8);
        parsed.bass_boost = finite_or(parsed.bass_boost, 0.0).clamp(-6.0, 12.0);
        parsed.clarity = finite_or(parsed.clarity, 0.0).clamp(-6.0, 10.0);
        parsed.imported_filters.retain_mut(|f| {
            if !f.freq_hz.is_finite() || f.freq_hz <= 0.0 || !f.gain_db.is_finite() || !f.q.is_finite() {
                return false;
            }
            f.freq_hz = f.freq_hz.clamp(10.0, 22_000.0);
            f.gain_db = f.gain_db.clamp(-24.0, 24.0);
            f.q = f.q.clamp(0.1, 20.0);
            true
        });
        parsed.enabled = true;
        parsed.preset = "imported".into();
        if parsed.imported_name.is_none() {
            parsed.imported_name = Some(name.to_string());
        }
        return Ok(parsed);
    }

    let mut preamp_db = 0.0f32;
    let mut filters = Vec::new();
    let mut bands = [0.0f32; 10];
    let mut has_graphic = false;

    for raw_line in trimmed.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("preamp:") {
            if let Some(num) = extract_first_number(&line[7..]) {
                preamp_db = num.clamp(-18.0, 12.0);
            }
            continue;
        }
        if lower.starts_with("graphiceq:") {
            let body = &line[10..];
            let mut pairs = Vec::new();
            for chunk in body.split(';') {
                let mut parts = chunk.split_whitespace();
                if let (Some(f_str), Some(g_str)) = (parts.next(), parts.next()) {
                    if let (Ok(freq), Ok(gain)) = (f_str.parse::<f32>(), g_str.parse::<f32>()) {
                        if freq.is_finite() && freq > 0.0 && gain.is_finite() {
                            pairs.push((freq, gain));
                        }
                    }
                }
            }
            if !pairs.is_empty() {
                has_graphic = true;
                for (i, &target_f) in GRAPHIC_BAND_FREQS.iter().enumerate() {
                    if let Some(&(_, g)) = pairs
                        .iter()
                        .min_by(|a, b| (a.0.ln() - target_f.ln()).abs().total_cmp(&(b.0.ln() - target_f.ln()).abs()))
                    {
                        bands[i] = g.clamp(-15.0, 15.0);
                    }
                }
            }
            continue;
        }
        if lower.starts_with("filter") {
            let tokens: Vec<&str> = line.split_whitespace().collect();
            let mut enabled = true;
            let mut kind = "pk";
            let mut freq = None;
            let mut gain = None;
            let mut q = 1.41f32;
            let mut i = 0;
            while i < tokens.len() {
                let t = tokens[i].to_ascii_uppercase();
                match t.as_str() {
                    "OFF" => enabled = false,
                    "PK" | "PEQ" => kind = "pk",
                    "LSC" | "LS" | "LSQ" => kind = "lsc",
                    "HSC" | "HS" | "HSQ" => kind = "hsc",
                    "FC" => {
                        if let Some(v) = tokens.get(i + 1).and_then(|s| extract_first_number(s)) {
                            freq = Some(v);
                            i += 1;
                        }
                    }
                    "GAIN" => {
                        if let Some(v) = tokens.get(i + 1).and_then(|s| extract_first_number(s)) {
                            gain = Some(v);
                            i += 1;
                        }
                    }
                    "Q" => {
                        if let Some(v) = tokens.get(i + 1).and_then(|s| extract_first_number(s)) {
                            q = v;
                            i += 1;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            if enabled {
                if let (Some(f), Some(g)) = (freq, gain) {
                    filters.push(ParametricFilter {
                        freq_hz: f.clamp(10.0, 22_000.0),
                        gain_db: g.clamp(-24.0, 24.0),
                        q: q.clamp(0.1, 20.0),
                        kind: kind.into(),
                    });
                }
            }
        }
    }

    if filters.is_empty() && !has_graphic && preamp_db == 0.0 {
        return Err("未在文件中识别到 Equalizer APO / AutoEQ 滤波器或 GraphicEQ 参数".into());
    }

    Ok(DspSettings {
        enabled: true,
        preset: "imported".into(),
        preamp_db,
        bands_db: bands,
        spatial_width: 1.0,
        bass_boost: 0.0,
        clarity: 0.0,
        imported_name: Some(name.to_string()),
        imported_filters: filters,
    })
}

fn extract_first_number(s: &str) -> Option<f32> {
    s.split_whitespace().find_map(|tok| {
        tok.trim_end_matches(|c: char| !c.is_ascii_digit() && c != '.' && c != '-' && c != '+')
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_dsp_is_bit_exact_passthrough() {
        let mut dsp = DspProcessor::new(48_000, 2);
        dsp.sync(&DspSettings::default(), 1);
        let input = (0.123456f32, -0.654321f32);
        assert_eq!(dsp.process_stereo_frame(input.0, input.1), input);
    }

    #[test]
    fn limiter_clamps_extreme_boost_below_unity() {
        let mut s = preset_settings("deep_bass");
        s.preamp_db = 12.0;
        let mut dsp = DspProcessor::new(48_000, 2);
        dsp.sync(&s, 2);
        for _ in 0..200 {
            let (l, r) = dsp.process_stereo_frame(0.99, -0.99);
            assert!(l.abs() <= 1.0 && r.abs() <= 1.0, "output clipped: {l}, {r}");
        }
    }

    #[test]
    fn parses_autoeq_equalizer_apo_profile() {
        let sample = "\
Preamp: -4.2 dB
Filter 1: ON LSC Fc 105 Hz Gain 3.5 dB Q 0.70
Filter 2: ON PK Fc 1000 Hz Gain -2.1 dB Q 1.41
Filter 3: OFF PK Fc 2000 Hz Gain 5.0 dB Q 2.00
Filter 4: ON HSC Fc 10000 Hz Gain 1.8 dB Q 0.70
";
        let out = parse_third_party_profile("Sony-WH1000XM5.txt", sample).unwrap();
        assert!(out.enabled);
        assert_eq!(out.preset, "imported");
        assert!((out.preamp_db - (-4.2)).abs() < 1e-4);
        assert_eq!(out.imported_filters.len(), 3);
        assert_eq!(out.imported_filters[0].kind, "lsc");
        assert_eq!(out.imported_filters[1].kind, "pk");
        assert_eq!(out.imported_filters[2].kind, "hsc");
    }

    #[test]
    fn parses_graphic_eq_profile() {
        let sample = "GraphicEQ: 25 -2.0; 63 3.5; 1000 1.2; 16000 -1.5";
        let out = parse_third_party_profile("graphic.txt", sample).unwrap();
        assert!(out.enabled);
        assert!((out.bands_db[1] - 3.5).abs() < 1e-4);
        assert!((out.bands_db[5] - 1.2).abs() < 1e-4);
        assert!((out.bands_db[9] - (-1.5)).abs() < 1e-4);
    }

    #[test]
    fn odd_chunk_split_preserves_stereo_separation() {
        let s = DspSettings {
            enabled: true,
            preset: "flat".into(),
            spatial_width: 1.0,
            ..Default::default()
        };

        let mut full = DspProcessor::new(48_000, 2);
        full.sync(&s, 1);
        let mut split = DspProcessor::new(48_000, 2);
        split.sync(&s, 1);

        // Distinct L/R polarity so any mono averaging at the odd split boundary is immediately obvious.
        let src = vec![0.4f32, -0.4, 0.25, -0.35, 0.5, -0.1, 0.3, -0.45];
        let mut buf_full = src.clone();
        full.process_interleaved(&mut buf_full);

        let mut buf_split = src.clone();
        // Split at odd index 3 so sample 2 (L) is carried in `pending_l` into the second call.
        split.process_interleaved(&mut buf_split[..3]);
        split.process_interleaved(&mut buf_split[3..]);

        // Index 3 is the right sample paired with `pending_l`; must match the unsplit output exactly.
        assert!(
            (buf_split[3] - buf_full[3]).abs() < 1e-6,
            "expected right sample {} at odd boundary, got {}",
            buf_full[3],
            buf_split[3]
        );
        for (idx, (a, b)) in buf_full.iter().zip(buf_split.iter()).enumerate() {
            if idx != 2 {
                assert!(
                    (a - b).abs() < 1e-6,
                    "sample mismatch at {idx}: full={a}, split={b}"
                );
            }
        }
    }

    #[test]
    fn mono_dsp_applies_filters_instead_of_bypassing() {
        let s = DspSettings {
            enabled: true,
            preset: "custom".into(),
            bass_boost: 9.0,
            ..Default::default()
        };
        let mut dsp = DspProcessor::new(48_000, 1);
        dsp.sync(&s, 1);
        let original: Vec<f32> = (0..256)
            .map(|i| (i as f32 * 100.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.2)
            .collect();
        let mut processed = original.clone();
        dsp.process_interleaved(&mut processed);
        let max_diff = original
            .iter()
            .zip(processed.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(
            max_diff > 0.05,
            "expected mono DSP filter chain to alter 100Hz sine wave, max_diff={max_diff}"
        );
    }

    #[test]
    fn parses_attached_units_and_signed_gains_in_apo_profile() {
        let sample = "\
Preamp: -3.5dB
Filter 1: ON PK Fc 105Hz Gain +3.5dB Q 0.70
Filter 2: ON HSC Fc 8000Hz Gain -2.0dB Q 1.2
";
        let out = parse_third_party_profile("attached.txt", sample).unwrap();
        assert!((out.preamp_db - (-3.5)).abs() < 1e-4);
        assert_eq!(out.imported_filters.len(), 2);
        assert!((out.imported_filters[0].freq_hz - 105.0).abs() < 1e-4);
        assert!((out.imported_filters[0].gain_db - 3.5).abs() < 1e-4);
        assert!((out.imported_filters[1].freq_hz - 8000.0).abs() < 1e-4);
        assert!((out.imported_filters[1].gain_db - (-2.0)).abs() < 1e-4);
    }

    #[test]
    fn ignores_non_positive_graphic_eq_frequencies_and_clamps_json_profile() {
        let g = parse_third_party_profile("g.txt", "GraphicEQ: 0 5.0; -10 2.0; 1000 3.0").unwrap();
        assert!(g.bands_db.iter().all(|v| v.is_finite()));
        assert!((g.bands_db[5] - 3.0).abs() < 1e-4);

        let j = parse_third_party_profile(
            "extreme.json",
            r#"{"enabled":false,"preset":"custom","preamp_db":99.0,"bands_db":[40,-40,0,0,0,0,0,0,0,0],"spatial_width":9.0,"bass_boost":50.0,"clarity":-20.0,"imported_filters":[{"freq_hz":-5,"gain_db":3,"q":1,"kind":"pk"},{"freq_hz":500,"gain_db":40,"q":0.01,"kind":"pk"}]}"#,
        )
        .unwrap();
        assert!(j.enabled);
        assert_eq!(j.preset, "imported");
        assert!((j.preamp_db - 12.0).abs() < 1e-4);
        assert!((j.bands_db[0] - 15.0).abs() < 1e-4);
        assert!((j.bands_db[1] - (-15.0)).abs() < 1e-4);
        assert!((j.spatial_width - 1.8).abs() < 1e-4);
        assert!((j.bass_boost - 12.0).abs() < 1e-4);
        assert!((j.clarity - (-6.0)).abs() < 1e-4);
        assert_eq!(j.imported_filters.len(), 1);
        assert!((j.imported_filters[0].gain_db - 24.0).abs() < 1e-4);
        assert!((j.imported_filters[0].q - 0.1).abs() < 1e-4);
    }
}
