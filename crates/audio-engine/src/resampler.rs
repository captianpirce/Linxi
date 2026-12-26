//! Streaming 4-point Catmull-Rom Cubic Hermite resampler to the negotiated
//! device format. Keeps zero-overhead passthrough when sample rates match and
//! performs zero heap allocations per frame after initialization.

use std::collections::VecDeque;

pub(crate) struct StereoResampler {
    pub(crate) src_rate: u32,
    pub(crate) out_rate: u32,
    pub(crate) src_channels: usize,
    pub(crate) out_channels: usize,
    next_pos: f64,
    step: f64,
    p0: Vec<f32>,
    p1: Vec<f32>,
    p2: Vec<f32>,
    p3: Vec<f32>,
    current: Vec<f32>,
    input_index: u64,
    pub(crate) pending: VecDeque<f32>,
}

impl StereoResampler {
    pub(crate) fn new(
        src_rate: u32,
        src_channels: usize,
        out_rate: u32,
        out_channels: usize,
    ) -> Self {
        let sr = src_rate.max(1);
        let or = out_rate.max(1);
        let oc = out_channels.max(1);
        Self {
            src_rate: sr,
            out_rate: or,
            src_channels: src_channels.max(1),
            out_channels: oc,
            next_pos: 0.0,
            step: sr as f64 / or as f64,
            p0: vec![0.0; oc],
            p1: vec![0.0; oc],
            p2: vec![0.0; oc],
            p3: vec![0.0; oc],
            current: vec![0.0; oc],
            input_index: 0,
            pending: VecDeque::new(),
        }
    }

    fn map(&self, sample: &[f32], out_c: usize) -> f32 {
        if sample.is_empty() {
            return 0.0;
        }
        if self.out_channels == 1 && self.src_channels >= 2 {
            let count = self.src_channels.min(sample.len());
            if count == 0 {
                return 0.0;
            }
            return sample.iter().take(count).sum::<f32>() / count as f32;
        }
        if self.out_channels == 2 && self.src_channels >= 6 && sample.len() >= 6 {
            const C: f32 = std::f32::consts::FRAC_1_SQRT_2;
            let fl = sample[0];
            let fr = sample[1];
            let fc = sample[2];
            let sl = sample[4];
            let sr = sample[5];
            return if out_c == 0 {
                (fl + C * fc + C * sl) * C
            } else {
                (fr + C * fc + C * sr) * C
            };
        }
        let in_c = if self.src_channels == 1 && out_c < self.out_channels {
            0
        } else if out_c < self.src_channels {
            out_c
        } else if self.src_channels == 1 {
            0
        } else {
            return 0.0;
        };
        sample.get(in_c).copied().unwrap_or(0.0)
    }

    #[inline]
    fn catmull_rom(y0: f32, y1: f32, y2: f32, y3: f32, t: f32) -> f32 {
        let t2 = t * t;
        let t3 = t2 * t;
        let v = 0.5
            * ((2.0 * y1)
                + (-y0 + y2) * t
                + (2.0 * y0 - 5.0 * y1 + 4.0 * y2 - y3) * t2
                + (-y0 + 3.0 * y1 - 3.0 * y2 + y3) * t3);
        if v.is_finite() { v } else { y1 }
    }

    fn emit_segment(&mut self, seg_start: f64, seg_end: f64) {
        while self.next_pos < seg_end {
            let t = (self.next_pos - seg_start).clamp(0.0, 1.0) as f32;
            for c in 0..self.out_channels {
                let s = Self::catmull_rom(self.p0[c], self.p1[c], self.p2[c], self.p3[c], t);
                self.pending.push_back(s);
            }
            self.next_pos += self.step;
        }
    }

    fn shift_in_current(&mut self) {
        self.p0.copy_from_slice(&self.p1);
        self.p1.copy_from_slice(&self.p2);
        self.p2.copy_from_slice(&self.p3);
        self.p3.copy_from_slice(&self.current);
    }

    /// Consume one decoded interleaved source frame and append zero or more
    /// interleaved output frames to `pending`.
    pub(crate) fn push_frame(&mut self, sample: &[f32]) {
        // Fast passthrough when sample rate already matches output device.
        if self.src_rate == self.out_rate {
            if self.src_channels == self.out_channels && sample.len() >= self.out_channels {
                self.pending.extend(sample[..self.out_channels].iter().copied());
            } else {
                for c in 0..self.out_channels {
                    self.pending.push_back(self.map(sample, c));
                }
            }
            self.input_index += 1;
            return;
        }
        for c in 0..self.out_channels {
            self.current[c] = self.map(sample, c);
        }
        if self.input_index == 0 {
            self.p0.copy_from_slice(&self.current);
            self.p1.copy_from_slice(&self.current);
            self.p2.copy_from_slice(&self.current);
            self.p3.copy_from_slice(&self.current);
            self.input_index = 1;
            return;
        }
        self.shift_in_current();
        self.input_index += 1;
        if self.input_index >= 3 {
            let seg = (self.input_index - 3) as f64;
            self.emit_segment(seg, seg + 1.0);
        }
    }

    pub(crate) fn flush(&mut self) {
        if self.src_rate == self.out_rate || self.input_index == 0 {
            return;
        }
        if self.input_index == 1 {
            while self.next_pos < 1.0 {
                self.pending.extend(self.p3.iter().copied());
                self.next_pos += self.step;
            }
            return;
        }
        // Hold the final frame across the closing boundary so the last
        // interval `[N-2, N-1]` and trailing sub-frame `[N-1, N]` complete
        // with exact output length and no discontinuity.
        self.current.copy_from_slice(&self.p3);
        while self.input_index < 3 {
            self.shift_in_current();
            self.input_index += 1;
        }
        let target_frames = self.input_index.saturating_sub(2);
        let max_end = target_frames as f64 + 1.0;
        let seg1 = (self.input_index - 3) as f64;
        self.emit_segment(seg1, seg1 + 1.0);
        self.shift_in_current();
        self.emit_segment(seg1 + 1.0, max_end);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_to_mono_downmix_preserves_right_channel() {
        let mut rs = StereoResampler::new(48_000, 2, 48_000, 1);
        rs.push_frame(&[0.0, 0.8]);
        assert_eq!(rs.pending.len(), 1);
        assert!((rs.pending[0] - 0.4).abs() < 1e-6);
    }

    #[test]
    fn surround_5_1_to_stereo_downmix_includes_center_channel() {
        let mut rs = StereoResampler::new(48_000, 6, 48_000, 2);
        rs.push_frame(&[0.0, 0.0, 1.0, 0.0, 0.0, 0.0]);
        assert_eq!(rs.pending.len(), 2);
        assert!((rs.pending[0] - 0.5).abs() < 1e-5);
        assert!((rs.pending[1] - 0.5).abs() < 1e-5);
    }
}
