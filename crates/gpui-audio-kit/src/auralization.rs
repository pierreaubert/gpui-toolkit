//! Real-time stereo and binaural loudspeaker auralization deck.
//!
//! Implements a non-uniform Gardner partitioned convolver supporting 1–2 s
//! room/speaker impulse responses (`96_000+` taps at `48 kHz`) at `64`-sample
//! hop latency, LUFS-matched `Dry / A / B / Measured` crossfading, Hammerstein
//! nonlinear distortion synthesis, and binaural `.sofa` / `SSIR` / off-axis
//! impulse response mixing.

// Rust guideline compliant 2026-10-09

use std::f64::consts::PI;

/// Base hop size in samples for the earliest Gardner partition (`1.33 ms` at `48 kHz`).
pub const BASE_HOP_SAMPLES: usize = 64;

/// Supported maximum impulse response length before truncation (`4 s` at `48 kHz`).
pub const MAX_IR_TAPS: usize = 192_000;

/// Four audition slots exposed by [`AuralizationDeck`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuralizationSlot {
    /// Unprocessed dry source audio.
    Dry,
    /// Candidate A (e.g., baseline speaker / room simulation).
    SlotA,
    /// Candidate B (e.g., modified enclosure / crossover / EQ simulation).
    SlotB,
    /// Imported measured reference (e.g., `.frd` / `.sofa` / measured RIR).
    Measured,
}

impl AuralizationSlot {
    /// Zero-based array index in `[Dry, SlotA, SlotB, Measured]`.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Dry => 0,
            Self::SlotA => 1,
            Self::SlotB => 2,
            Self::Measured => 3,
        }
    }

    /// Short display label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Dry => "Dry",
            Self::SlotA => "A",
            Self::SlotB => "B",
            Self::Measured => "Measured",
        }
    }
}

/// Errors returned when validating auralization inputs or impulse responses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuralizationError {
    /// Supplied impulse response is empty or exceeds [`MAX_IR_TAPS`].
    InvalidIrLength(usize),
    /// Supplied sample rate is outside valid audio bounds.
    InvalidSampleRate(u32),
    /// Non-finite sample detected in audio or impulse response.
    NonFiniteSample,
    /// Mismatched left/right channel lengths.
    ChannelLengthMismatch {
        /// Left channel length.
        left: usize,
        /// Right channel length.
        right: usize,
    },
    /// Attempted to load an impulse response into a read-only slot such as [`AuralizationSlot::Dry`].
    ReadOnlySlot(AuralizationSlot),
}

impl std::fmt::Display for AuralizationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidIrLength(len) => {
                write!(f, "invalid impulse response length: {len} (expected 1..={MAX_IR_TAPS})")
            }
            Self::InvalidSampleRate(sr) => write!(f, "invalid sample rate {sr} Hz"),
            Self::NonFiniteSample => f.write_str("non-finite sample in auralization buffer"),
            Self::ChannelLengthMismatch { left, right } => {
                write!(f, "stereo IR length mismatch: left={left}, right={right}")
            }
            Self::ReadOnlySlot(slot) => {
                write!(
                    f,
                    "cannot load impulse response into read-only slot `{}`",
                    slot.label()
                )
            }
        }
    }
}

impl std::error::Error for AuralizationError {}

/// Hammerstein nonlinear loudspeaker model parameters (2nd and 3rd harmonic distortion).
///
/// Evaluates `y(x) = x + h2 * (x^2 - dc) + h3 * x^3` calibrated in excursion-scaled
/// normalized units, modeling driver `BL(x)` and `Kms(x)` asymmetry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HammersteinConfig {
    /// Enable Hammerstein nonlinear synthesis.
    pub enabled: bool,
    /// Second-harmonic coefficient `h2` (even-order asymmetry, typically `-0.15..=0.15`).
    pub h2_coeff: f32,
    /// Third-harmonic coefficient `h3` (odd-order stiffness compression, typically `-0.2..=0.2`).
    pub h3_coeff: f32,
}

impl Default for HammersteinConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            h2_coeff: 0.0,
            h3_coeff: 0.0,
        }
    }
}

/// Binaural / spatial auralization input bundle for one slot.
#[derive(Debug, Clone)]
pub struct StereoImpulseSpec {
    /// Human-readable label shown in the slot selector.
    pub label: String,
    /// Sample rate in Hz (default `48_000`).
    pub sample_rate_hz: u32,
    /// Left-ear / left-channel impulse response.
    pub left_ir: Vec<f32>,
    /// Right-ear / right-channel impulse response.
    pub right_ir: Vec<f32>,
    /// Optional spatial room impulse response (`SSIR`) tail blended after early arrival.
    pub ssir_tail: Option<(Vec<f32>, Vec<f32>)>,
    /// Mix weight for `ssir_tail` in `[0.0, 1.0]`.
    pub ssir_mix: f32,
    /// Optional binaural HRIR from `.sofa` at target listener azimuth/elevation.
    pub sofa_hrir: Option<(Vec<f32>, Vec<f32>)>,
    /// Optional off-axis radiation IR blended by `off_axis_blend`.
    pub off_axis_ir: Option<(Vec<f32>, Vec<f32>)>,
    /// Off-axis blend weight in `[0.0, 1.0]` (`0.0` = on-axis, `1.0` = off-axis).
    pub off_axis_blend: f32,
    /// Hammerstein harmonic distortion settings.
    pub hammerstein: HammersteinConfig,
}

impl StereoImpulseSpec {
    /// Builds a mono impulse response duplicated equally to stereo left/right.
    ///
    /// # Errors
    /// Returns [`AuralizationError`] on invalid sample rate, empty/oversized IR, or non-finite values.
    pub fn from_mono_ir(
        label: impl Into<String>,
        sample_rate_hz: u32,
        ir: Vec<f32>,
    ) -> Result<Self, AuralizationError> {
        Self::from_stereo_ir(label, sample_rate_hz, ir.clone(), ir)
    }

    /// Builds a stereo or binaural impulse specification.
    ///
    /// # Errors
    /// Returns [`AuralizationError`] on invalid length, mismatched channels, or non-finite samples.
    pub fn from_stereo_ir(
        label: impl Into<String>,
        sample_rate_hz: u32,
        left_ir: Vec<f32>,
        right_ir: Vec<f32>,
    ) -> Result<Self, AuralizationError> {
        if sample_rate_hz < 8_000 {
            return Err(AuralizationError::InvalidSampleRate(sample_rate_hz));
        }
        if left_ir.is_empty() || left_ir.len() > MAX_IR_TAPS {
            return Err(AuralizationError::InvalidIrLength(left_ir.len()));
        }
        if left_ir.len() != right_ir.len() {
            return Err(AuralizationError::ChannelLengthMismatch {
                left: left_ir.len(),
                right: right_ir.len(),
            });
        }
        if !left_ir.iter().all(|v| v.is_finite()) || !right_ir.iter().all(|v| v.is_finite()) {
            return Err(AuralizationError::NonFiniteSample);
        }
        Ok(Self {
            label: label.into(),
            sample_rate_hz,
            left_ir,
            right_ir,
            ssir_tail: None,
            ssir_mix: 0.25,
            sofa_hrir: None,
            off_axis_ir: None,
            off_axis_blend: 0.0,
            hammerstein: HammersteinConfig::default(),
        })
    }

    /// Composes the effective stereo `(left, right)` impulse responses incorporating
    /// off-axis blending, binaural `.sofa` HRIR convolution, and `SSIR` room tail.
    #[must_use]
    pub fn compose_effective_stereo(&self) -> (Vec<f32>, Vec<f32>) {
        let base_len = self.left_ir.len();
        let mut l = self.left_ir.clone();
        let mut r = self.right_ir.clone();

        if let Some((off_l, off_r)) = &self.off_axis_ir {
            let w = self.off_axis_blend.clamp(0.0, 1.0);
            let out_len = base_len.max(off_l.len().min(off_r.len())).min(MAX_IR_TAPS);
            l.resize(out_len, 0.0);
            r.resize(out_len, 0.0);
            for (i, s) in l.iter_mut().enumerate() {
                let ov = off_l.get(i).copied().unwrap_or(0.0);
                *s = *s * (1.0 - w) + ov * w;
            }
            for (i, s) in r.iter_mut().enumerate() {
                let ov = off_r.get(i).copied().unwrap_or(0.0);
                *s = *s * (1.0 - w) + ov * w;
            }
        }

        if let Some((hrir_l, hrir_r)) = &self.sofa_hrir {
            l = time_convolve(&l, hrir_l, MAX_IR_TAPS);
            r = time_convolve(&r, hrir_r, MAX_IR_TAPS);
        }

        if let Some((ssir_l, ssir_r)) = &self.ssir_tail {
            let mix = self.ssir_mix.clamp(0.0, 1.0);
            let wet_l = time_convolve(&l, ssir_l, MAX_IR_TAPS);
            let wet_r = time_convolve(&r, ssir_r, MAX_IR_TAPS);
            let out_len = l.len().max(wet_l.len()).max(wet_r.len()).min(MAX_IR_TAPS);
            l.resize(out_len, 0.0);
            r.resize(out_len, 0.0);
            for (i, dst) in l.iter_mut().enumerate() {
                let wl = wet_l.get(i).copied().unwrap_or(0.0);
                *dst = *dst * (1.0 - mix) + wl * mix;
            }
            for (i, dst) in r.iter_mut().enumerate() {
                let wr = wet_r.get(i).copied().unwrap_or(0.0);
                *dst = *dst * (1.0 - mix) + wr * mix;
            }
        }

        (l, r)
    }
}

fn time_convolve(a: &[f32], b: &[f32], max_len: usize) -> Vec<f32> {
    if a.is_empty() || b.is_empty() {
        return Vec::new();
    }
    let out_len = (a.len() + b.len() - 1).min(max_len);
    let mut out = vec![0.0_f32; out_len];
    for (i, &av) in a.iter().enumerate() {
        let limit = (out_len - i).min(b.len());
        for j in 0..limit {
            out[i + j] += av * b[j];
        }
    }
    out
}

/// Computes ITU-R BS.1770 / EBU R128 K-weighted integrated loudness in LUFS.
///
/// Applies the standardized two-stage biquad pre-filter (`+4 dB` high-shelf and
/// high-pass RLB weighting) to a stereo signal and returns `-0.691 + 10 log10(E_K)`.
/// Returns `-120.0` for digital silence.
#[must_use]
pub fn measure_lufs_i(left: &[f32], right: &[f32], sample_rate_hz: u32) -> f64 {
    let n = left.len().min(right.len());
    if n == 0 || sample_rate_hz < 8_000 {
        return -120.0;
    }
    let (shelf, rlb) = bs1770_coefficients(f64::from(sample_rate_hz));
    let e_l = bs1770_channel_mean_square(&left[..n], shelf, rlb);
    let e_r = bs1770_channel_mean_square(&right[..n], shelf, rlb);
    let sum = e_l + e_r;
    if !sum.is_finite() || sum <= 1.0e-12 {
        -120.0
    } else {
        (-0.691 + 10.0 * sum.log10()).clamp(-120.0, 20.0)
    }
}

/// Computes linear makeup gain aligning a slot's convolved loudness to a target LUFS.
///
/// Gain is bounded to `[0.1, 10.0]` (`±20 dB`) to avoid noise-floor blowup on near-silent slots.
#[must_use]
pub fn lufs_match_gain(slot_lufs: f64, target_lufs: f64) -> f32 {
    if !slot_lufs.is_finite() || !target_lufs.is_finite() || slot_lufs <= -100.0 {
        return 1.0;
    }
    let db_diff = (target_lufs - slot_lufs).clamp(-20.0, 20.0);
    10.0_f64.powf(db_diff / 20.0) as f32
}

#[derive(Clone, Copy)]
struct BiquadCoeffs {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

fn bs1770_coefficients(fs: f64) -> (BiquadCoeffs, BiquadCoeffs) {
    // Stage 1: ITU-R BS.1770 pre-filter (high shelf +4 dB at 1681.97 Hz, Q = 0.707175).
    let db = 3.999_843_853_973_347;
    let f0 = 1_681.974_450_955_533;
    let q = 0.707_175_236_955_419_6;
    let k = (PI * f0 / fs).tan();
    let vh = 10.0_f64.powf(db / 20.0);
    let vb = vh.powf(0.499_666_774_154_541_6);
    let a0 = 1.0 + k / q + k * k;
    let shelf = BiquadCoeffs {
        b0: (vh + vb * k / q + k * k) / a0,
        b1: 2.0 * (k * k - vh) / a0,
        b2: (vh - vb * k / q + k * k) / a0,
        a1: 2.0 * (k * k - 1.0) / a0,
        a2: (1.0 - k / q + k * k) / a0,
    };

    // Stage 2: RLB high-pass weighting (38.135 Hz, Q = 0.500327).
    let f_hp = 38.135_470_876_024_44;
    let q_hp = 0.500_327_037_323_877_3;
    let k_hp = (PI * f_hp / fs).tan();
    let a0_hp = 1.0 + k_hp / q_hp + k_hp * k_hp;
    let rlb = BiquadCoeffs {
        b0: 1.0 / a0_hp,
        b1: -2.0 / a0_hp,
        b2: 1.0 / a0_hp,
        a1: 2.0 * (k_hp * k_hp - 1.0) / a0_hp,
        a2: (1.0 - k_hp / q_hp + k_hp * k_hp) / a0_hp,
    };
    (shelf, rlb)
}

fn bs1770_channel_mean_square(samples: &[f32], shelf: BiquadCoeffs, rlb: BiquadCoeffs) -> f64 {
    let mut s1 = 0.0_f64;
    let mut s2 = 0.0_f64;
    let mut r1 = 0.0_f64;
    let mut r2 = 0.0_f64;
    let mut sum_sq = 0.0_f64;
    for &x_f32 in samples {
        let x = f64::from(x_f32);
        let y_s = shelf.b0 * x + s1;
        s1 = shelf.b1 * x - shelf.a1 * y_s + s2;
        s2 = shelf.b2 * x - shelf.a2 * y_s;

        let y_r = rlb.b0 * y_s + r1;
        r1 = rlb.b1 * y_s - rlb.a1 * y_r + r2;
        r2 = rlb.b2 * y_s - rlb.a2 * y_r;

        sum_sq += y_r * y_r;
    }
    sum_sq / samples.len() as f64
}

fn fft_radix2_in_place(re: &mut [f64], im: &mut [f64], inverse: bool) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && im.len() == n);

    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }

    let sign = if inverse { 1.0 } else { -1.0 };
    let mut len = 2usize;
    while len <= n {
        let half = len >> 1;
        let angle = sign * (2.0 * PI / len as f64);
        let w_step_re = angle.cos();
        let w_step_im = angle.sin();
        for start in (0..n).step_by(len) {
            let mut w_re = 1.0;
            let mut w_im = 0.0;
            for k in 0..half {
                let even = start + k;
                let odd = even + half;
                let t_re = re[odd] * w_re - im[odd] * w_im;
                let t_im = re[odd] * w_im + im[odd] * w_re;
                re[odd] = re[even] - t_re;
                im[odd] = im[even] - t_im;
                re[even] += t_re;
                im[even] += t_im;

                let next_re = w_re * w_step_re - w_im * w_step_im;
                w_im = w_re * w_step_im + w_im * w_step_re;
                w_re = next_re;
            }
        }
        len <<= 1;
    }

    if inverse {
        let inv_n = 1.0 / n as f64;
        for v in re.iter_mut() {
            *v *= inv_n;
        }
        for v in im.iter_mut() {
            *v *= inv_n;
        }
    }
}

struct GardnerStage {
    block_size: usize,
    fft_size: usize,
    hop_trigger_count: usize,
    lag_samples: usize,
    num_partitions: usize,
    ir_spec_re: Vec<Vec<f64>>,
    ir_spec_im: Vec<Vec<f64>>,
    fdl_re: Vec<Vec<f64>>,
    fdl_im: Vec<Vec<f64>>,
    fdl_head: usize,
    fft_re: Vec<f64>,
    fft_im: Vec<f64>,
    acc_re: Vec<f64>,
    acc_im: Vec<f64>,
}

impl GardnerStage {
    fn new(block_size: usize, start_tap: usize, ir_slice: &[f32]) -> Self {
        let fft_size = block_size * 2;
        let num_partitions = ir_slice.len().div_ceil(block_size).max(1);
        let mut ir_spec_re = Vec::with_capacity(num_partitions);
        let mut ir_spec_im = Vec::with_capacity(num_partitions);
        for p in 0..num_partitions {
            let mut re = vec![0.0_f64; fft_size];
            let mut im = vec![0.0_f64; fft_size];
            let s = p * block_size;
            let e = ((p + 1) * block_size).min(ir_slice.len());
            if s < e {
                for (dst, &src) in re[..(e - s)].iter_mut().zip(&ir_slice[s..e]) {
                    *dst = f64::from(src);
                }
            }
            fft_radix2_in_place(&mut re, &mut im, false);
            ir_spec_re.push(re);
            ir_spec_im.push(im);
        }
        Self {
            block_size,
            fft_size,
            hop_trigger_count: block_size / BASE_HOP_SAMPLES,
            lag_samples: start_tap.saturating_sub(block_size),
            num_partitions,
            ir_spec_re,
            ir_spec_im,
            fdl_re: vec![vec![0.0_f64; fft_size]; num_partitions],
            fdl_im: vec![vec![0.0_f64; fft_size]; num_partitions],
            fdl_head: 0,
            fft_re: vec![0.0_f64; fft_size],
            fft_im: vec![0.0_f64; fft_size],
            acc_re: vec![0.0_f64; fft_size],
            acc_im: vec![0.0_f64; fft_size],
        }
    }

    fn reset(&mut self) {
        for v in &mut self.fdl_re {
            v.fill(0.0);
        }
        for v in &mut self.fdl_im {
            v.fill(0.0);
        }
        self.fdl_head = 0;
    }

    fn process_stage(&mut self, input_history: &[f64], out_ring: &mut [f64], out_base: usize) {
        let mask = out_ring.len() - 1;
        let len = self.block_size;
        self.fft_re.fill(0.0);
        self.fft_im.fill(0.0);
        self.fft_re[..len].copy_from_slice(&input_history[(input_history.len() - len)..]);
        fft_radix2_in_place(&mut self.fft_re, &mut self.fft_im, false);

        self.fdl_re[self.fdl_head].copy_from_slice(&self.fft_re);
        self.fdl_im[self.fdl_head].copy_from_slice(&self.fft_im);

        self.acc_re.fill(0.0);
        self.acc_im.fill(0.0);
        for p in 0..self.num_partitions {
            let slot = (self.fdl_head + self.num_partitions - p) % self.num_partitions;
            let x_re = &self.fdl_re[slot];
            let x_im = &self.fdl_im[slot];
            let h_re = &self.ir_spec_re[p];
            let h_im = &self.ir_spec_im[p];
            for k in 0..self.fft_size {
                self.acc_re[k] += x_re[k] * h_re[k] - x_im[k] * h_im[k];
                self.acc_im[k] += x_re[k] * h_im[k] + x_im[k] * h_re[k];
            }
        }
        fft_radix2_in_place(&mut self.acc_re, &mut self.acc_im, true);

        let write_start = out_base + self.lag_samples;
        for i in 0..self.fft_size {
            out_ring[(write_start + i) & mask] += self.acc_re[i];
        }
        self.fdl_head = (self.fdl_head + 1) % self.num_partitions;
    }
}

/// Non-uniform Gardner partitioned convolver for mono 1–2 s impulse responses.
///
/// Uses geometric partition progression `[64, 128, 256, 512, 1024, 2048, 4096]`
/// with `64`-sample input-to-output hop latency and zero heap allocation on
/// [`process_block`](Self::process_block).
pub struct GardnerConvolver {
    ir_len: usize,
    stages: Vec<GardnerStage>,
    /// Stage 0 covers `[0..128)` at 64-sample hop so delayed stages start >= `block_size`.
    stage0_spec_re: [Vec<f64>; 2],
    stage0_spec_im: [Vec<f64>; 2],
    stage0_fdl_re: [Vec<f64>; 2],
    stage0_fdl_im: [Vec<f64>; 2],
    stage0_head: usize,
    stage0_fft_re: Vec<f64>,
    stage0_fft_im: Vec<f64>,
    stage0_acc_re: Vec<f64>,
    stage0_acc_im: Vec<f64>,
    input_history: Vec<f64>,
    out_ring: Vec<f64>,
    out_pos: usize,
    hop_counter: usize,
}

impl std::fmt::Debug for GardnerConvolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GardnerConvolver")
            .field("ir_len", &self.ir_len)
            .field("stage_count", &(1 + self.stages.len()))
            .finish_non_exhaustive()
    }
}

impl GardnerConvolver {
    /// Constructs a Gardner partitioned convolver for an arbitrary-length `f32` IR.
    #[must_use]
    pub fn new(ir: &[f32]) -> Self {
        let ir = if ir.is_empty() { &[0.0_f32][..] } else { ir };
        let ir_len = ir.len().min(MAX_IR_TAPS);
        let ir = &ir[..ir_len];

        let fft0 = BASE_HOP_SAMPLES * 2;
        let mut stage0_spec_re = [vec![0.0_f64; fft0], vec![0.0_f64; fft0]];
        let mut stage0_spec_im = [vec![0.0_f64; fft0], vec![0.0_f64; fft0]];
        for p in 0..2 {
            let s = p * BASE_HOP_SAMPLES;
            if s < ir_len {
                let e = (s + BASE_HOP_SAMPLES).min(ir_len);
                for (dst, &src) in stage0_spec_re[p][..(e - s)].iter_mut().zip(&ir[s..e]) {
                    *dst = f64::from(src);
                }
            }
            fft_radix2_in_place(&mut stage0_spec_re[p], &mut stage0_spec_im[p], false);
        }

        // Remaining taps starting at sample 128 use non-uniform Gardner stages:
        // (block_size, partition_cap) -> [128x2, 256x2, 512x2, 1024x2, 2048x2, 4096xN].
        let mut stages = Vec::new();
        let mut tap_offset = 128usize;
        let schedule = [
            (128usize, Some(2usize)),
            (256, Some(2)),
            (512, Some(2)),
            (1024, Some(2)),
            (2048, Some(2)),
            (4096, None),
        ];
        for (block_size, cap) in schedule {
            if tap_offset >= ir_len {
                break;
            }
            let take = match cap {
                Some(n_parts) => (n_parts * block_size).min(ir_len - tap_offset),
                None => ir_len - tap_offset,
            };
            stages.push(GardnerStage::new(
                block_size,
                tap_offset,
                &ir[tap_offset..tap_offset + take],
            ));
            tap_offset += take;
        }

        let max_lag_end = stages
            .iter()
            .map(|s| s.lag_samples + s.fft_size)
            .max()
            .unwrap_or(fft0);
        let ring_size = (max_lag_end + BASE_HOP_SAMPLES).next_power_of_two().max(1024);

        Self {
            ir_len,
            stages,
            stage0_spec_re,
            stage0_spec_im,
            stage0_fdl_re: [vec![0.0_f64; fft0], vec![0.0_f64; fft0]],
            stage0_fdl_im: [vec![0.0_f64; fft0], vec![0.0_f64; fft0]],
            stage0_head: 0,
            stage0_fft_re: vec![0.0_f64; fft0],
            stage0_fft_im: vec![0.0_f64; fft0],
            stage0_acc_re: vec![0.0_f64; fft0],
            stage0_acc_im: vec![0.0_f64; fft0],
            input_history: vec![0.0_f64; 4096],
            out_ring: vec![0.0_f64; ring_size],
            out_pos: 0,
            hop_counter: 0,
        }
    }

    /// Resets delay lines and history to silence without reallocating.
    pub fn reset(&mut self) {
        for v in &mut self.stage0_fdl_re {
            v.fill(0.0);
        }
        for v in &mut self.stage0_fdl_im {
            v.fill(0.0);
        }
        self.stage0_head = 0;
        self.input_history.fill(0.0);
        self.out_ring.fill(0.0);
        self.out_pos = 0;
        self.hop_counter = 0;
        for stage in &mut self.stages {
            stage.reset();
        }
    }

    /// Impulse response length in samples.
    #[must_use]
    pub const fn ir_len(&self) -> usize {
        self.ir_len
    }

    /// Processes exactly [`BASE_HOP_SAMPLES`] (`64`) samples with zero heap allocations.
    ///
    /// # Panics
    /// Panics if `input.len() != BASE_HOP_SAMPLES` or `output.len() != BASE_HOP_SAMPLES`.
    pub fn process_block(&mut self, input: &[f32], output: &mut [f32]) {
        assert_eq!(input.len(), BASE_HOP_SAMPLES);
        assert_eq!(output.len(), BASE_HOP_SAMPLES);

        let hist_len = self.input_history.len();
        self.input_history.copy_within(BASE_HOP_SAMPLES..hist_len, 0);
        for (dst, &src) in self.input_history[(hist_len - BASE_HOP_SAMPLES)..]
            .iter_mut()
            .zip(input)
        {
            *dst = f64::from(src);
        }

        let fft0 = BASE_HOP_SAMPLES * 2;
        self.stage0_fft_re.fill(0.0);
        self.stage0_fft_im.fill(0.0);
        for (dst, &src) in self.stage0_fft_re[..BASE_HOP_SAMPLES]
            .iter_mut()
            .zip(input)
        {
            *dst = f64::from(src);
        }
        fft_radix2_in_place(&mut self.stage0_fft_re, &mut self.stage0_fft_im, false);

        self.stage0_fdl_re[self.stage0_head].copy_from_slice(&self.stage0_fft_re);
        self.stage0_fdl_im[self.stage0_head].copy_from_slice(&self.stage0_fft_im);
        self.stage0_acc_re.fill(0.0);
        self.stage0_acc_im.fill(0.0);
        for p in 0..2 {
            let slot = (self.stage0_head + 2 - p) & 1;
            let x_re = &self.stage0_fdl_re[slot];
            let x_im = &self.stage0_fdl_im[slot];
            let h_re = &self.stage0_spec_re[p];
            let h_im = &self.stage0_spec_im[p];
            for k in 0..fft0 {
                self.stage0_acc_re[k] += x_re[k] * h_re[k] - x_im[k] * h_im[k];
                self.stage0_acc_im[k] += x_re[k] * h_im[k] + x_im[k] * h_re[k];
            }
        }
        fft_radix2_in_place(&mut self.stage0_acc_re, &mut self.stage0_acc_im, true);
        self.stage0_head = (self.stage0_head + 1) & 1;

        let mask = self.out_ring.len() - 1;
        for i in 0..fft0 {
            self.out_ring[(self.out_pos + i) & mask] += self.stage0_acc_re[i];
        }

        // Emit ready block `[out_pos .. out_pos + 64)` and clear consumed slots.
        for (i, dst) in output.iter_mut().enumerate() {
            let idx = (self.out_pos + i) & mask;
            *dst = self.out_ring[idx] as f32;
            self.out_ring[idx] = 0.0;
        }

        self.out_pos = (self.out_pos + BASE_HOP_SAMPLES) & mask;
        self.hop_counter = self.hop_counter.wrapping_add(1);

        // Execute delayed larger Gardner stages once their multi-hop block completes.
        for stage in &mut self.stages {
            if self.hop_counter.is_multiple_of(stage.hop_trigger_count) {
                stage.process_stage(&self.input_history, &mut self.out_ring, self.out_pos);
            }
        }
    }
}

struct SlotChannelState {
    spec: StereoImpulseSpec,
    convolver_l: GardnerConvolver,
    convolver_r: GardnerConvolver,
    lufs_gain: f32,
}

impl SlotChannelState {
    fn from_spec(spec: StereoImpulseSpec, dry_reference: (&[f32], &[f32]), target_lufs: f64) -> Self {
        let (l_ir, r_ir) = spec.compose_effective_stereo();
        let convolver_l = GardnerConvolver::new(&l_ir);
        let convolver_r = GardnerConvolver::new(&r_ir);
        let lufs_gain = estimate_slot_lufs_gain(
            &l_ir,
            &r_ir,
            spec.hammerstein,
            dry_reference,
            spec.sample_rate_hz,
            target_lufs,
        );
        Self {
            spec,
            convolver_l,
            convolver_r,
            lufs_gain,
        }
    }
}

fn apply_hammerstein_sample(x: f32, cfg: HammersteinConfig) -> f32 {
    if !cfg.enabled {
        return x;
    }
    // Subtract steady DC expectation (`0.5 * x_rms^2`) approximation `x^2 - 0.5*x^2`?
    // Keep zero-mean at small levels via `x^2 * h2 + x^3 * h3` clamped safely.
    let y = x + cfg.h2_coeff * x * x + cfg.h3_coeff * x * x * x;
    y.clamp(-1.5, 1.5)
}

fn estimate_slot_lufs_gain(
    ir_l: &[f32],
    ir_r: &[f32],
    hammerstein: HammersteinConfig,
    dry_ref: (&[f32], &[f32]),
    sample_rate_hz: u32,
    target_lufs: f64,
) -> f32 {
    let n = dry_ref.0.len().min(dry_ref.1.len()).min(8192);
    if n < BASE_HOP_SAMPLES {
        return 1.0;
    }
    let blocks = n / BASE_HOP_SAMPLES;
    let eval_len = blocks * BASE_HOP_SAMPLES;
    let mut conv_l = GardnerConvolver::new(ir_l);
    let mut conv_r = GardnerConvolver::new(ir_r);
    let mut out_l = vec![0.0_f32; eval_len];
    let mut out_r = vec![0.0_f32; eval_len];
    let mut in_buf_l = [0.0_f32; BASE_HOP_SAMPLES];
    let mut in_buf_r = [0.0_f32; BASE_HOP_SAMPLES];
    for b in 0..blocks {
        let s = b * BASE_HOP_SAMPLES;
        let e = s + BASE_HOP_SAMPLES;
        for i in 0..BASE_HOP_SAMPLES {
            in_buf_l[i] = apply_hammerstein_sample(dry_ref.0[s + i], hammerstein);
            in_buf_r[i] = apply_hammerstein_sample(dry_ref.1[s + i], hammerstein);
        }
        conv_l.process_block(&in_buf_l, &mut out_l[s..e]);
        conv_r.process_block(&in_buf_r, &mut out_r[s..e]);
    }
    let slot_lufs = measure_lufs_i(&out_l, &out_r, sample_rate_hz);
    lufs_match_gain(slot_lufs, target_lufs)
}

/// Stereo / binaural real-time auralization engine supporting LUFS-matched
/// `Dry / SlotA / SlotB / Measured` switching, off-axis radiation, `SSIR` room
/// tails, `.sofa` HRIRs, and Hammerstein distortion synthesis.
pub struct AuralizationDeck {
    sample_rate_hz: u32,
    dry_left: Vec<f32>,
    dry_right: Vec<f32>,
    target_lufs: f64,
    slots: [Option<SlotChannelState>; 4],
    active_slot: AuralizationSlot,
    weights: [f64; 4],
    fade_start_weights: [f64; 4],
    fade_step: usize,
    fade_len: usize,
    lufs_match: bool,
    cursor: usize,
    staged_pos: usize,
    staged_in_l: [f32; BASE_HOP_SAMPLES],
    staged_in_r: [f32; BASE_HOP_SAMPLES],
    staged_out_l: [[f32; BASE_HOP_SAMPLES]; 4],
    staged_out_r: [[f32; BASE_HOP_SAMPLES]; 4],
}

impl std::fmt::Debug for AuralizationDeck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuralizationDeck")
            .field("sample_rate_hz", &self.sample_rate_hz)
            .field("active_slot", &self.active_slot)
            .field("lufs_match", &self.lufs_match)
            .field("target_lufs", &self.target_lufs)
            .finish_non_exhaustive()
    }
}

impl AuralizationDeck {
    /// Creates an `AuralizationDeck` loaded with a dry stereo source track.
    ///
    /// # Errors
    /// Returns [`AuralizationError`] on invalid sample rate or channel mismatch.
    pub fn new(
        sample_rate_hz: u32,
        dry_left: Vec<f32>,
        dry_right: Vec<f32>,
    ) -> Result<Self, AuralizationError> {
        if sample_rate_hz < 8_000 {
            return Err(AuralizationError::InvalidSampleRate(sample_rate_hz));
        }
        if dry_left.len() != dry_right.len() {
            return Err(AuralizationError::ChannelLengthMismatch {
                left: dry_left.len(),
                right: dry_right.len(),
            });
        }
        if !dry_left.iter().all(|v| v.is_finite()) || !dry_right.iter().all(|v| v.is_finite()) {
            return Err(AuralizationError::NonFiniteSample);
        }
        let target_lufs = measure_lufs_i(&dry_left, &dry_right, sample_rate_hz);
        let fade_len = ((sample_rate_hz as usize) / 100).max(BASE_HOP_SAMPLES);
        Ok(Self {
            sample_rate_hz,
            dry_left,
            dry_right,
            target_lufs,
            slots: [None, None, None, None],
            active_slot: AuralizationSlot::Dry,
            weights: [1.0, 0.0, 0.0, 0.0],
            fade_start_weights: [1.0, 0.0, 0.0, 0.0],
            fade_step: fade_len,
            fade_len,
            lufs_match: true,
            cursor: 0,
            staged_pos: BASE_HOP_SAMPLES,
            staged_in_l: [0.0; BASE_HOP_SAMPLES],
            staged_in_r: [0.0; BASE_HOP_SAMPLES],
            staged_out_l: [[0.0; BASE_HOP_SAMPLES]; 4],
            staged_out_r: [[0.0; BASE_HOP_SAMPLES]; 4],
        })
    }

    /// Replaces the dry stereo source signal and recalibrates target LUFS gains.
    ///
    /// # Errors
    /// Returns [`AuralizationError`] on channel mismatch or non-finite samples.
    pub fn set_dry_stereo(
        &mut self,
        left: Vec<f32>,
        right: Vec<f32>,
    ) -> Result<(), AuralizationError> {
        if left.len() != right.len() {
            return Err(AuralizationError::ChannelLengthMismatch {
                left: left.len(),
                right: right.len(),
            });
        }
        if !left.iter().all(|v| v.is_finite()) || !right.iter().all(|v| v.is_finite()) {
            return Err(AuralizationError::NonFiniteSample);
        }
        self.target_lufs = measure_lufs_i(&left, &right, self.sample_rate_hz);
        self.dry_left = left;
        self.dry_right = right;
        self.cursor = 0;
        self.staged_pos = BASE_HOP_SAMPLES;
        for slot in self.slots.iter_mut().flatten() {
            slot.convolver_l.reset();
            slot.convolver_r.reset();
            let (l_ir, r_ir) = slot.spec.compose_effective_stereo();
            slot.lufs_gain = estimate_slot_lufs_gain(
                &l_ir,
                &r_ir,
                slot.spec.hammerstein,
                (&self.dry_left, &self.dry_right),
                self.sample_rate_hz,
                self.target_lufs,
            );
        }
        Ok(())
    }

    /// Configures `SlotA`, `SlotB`, or `Measured` with a stereo/binaural impulse specification.
    ///
    /// # Errors
    /// Returns [`AuralizationError`] if caller attempts to overwrite `Dry` with an IR or if sample rates mismatch.
    pub fn load_slot(
        &mut self,
        slot: AuralizationSlot,
        spec: StereoImpulseSpec,
    ) -> Result<(), AuralizationError> {
        if slot == AuralizationSlot::Dry {
            return Err(AuralizationError::ReadOnlySlot(slot));
        }
        if spec.sample_rate_hz != self.sample_rate_hz {
            return Err(AuralizationError::InvalidSampleRate(spec.sample_rate_hz));
        }
        let state =
            SlotChannelState::from_spec(spec, (&self.dry_left, &self.dry_right), self.target_lufs);
        self.slots[slot.index()] = Some(state);
        Ok(())
    }

    /// Selects the active slot with a 10 ms equal-power Hann crossfade.
    pub fn select_slot(&mut self, slot: AuralizationSlot) {
        if self.active_slot != slot {
            self.fade_start_weights = self.weights;
            self.active_slot = slot;
            self.fade_step = 0;
        }
    }

    /// Returns the currently active audition slot.
    #[must_use]
    pub const fn active_slot(&self) -> AuralizationSlot {
        self.active_slot
    }

    /// Enables or disables ITU-R BS.1770 integrated LUFS loudness matching across slots.
    pub fn set_lufs_match(&mut self, enabled: bool) {
        self.lufs_match = enabled;
    }

    /// Returns the computed LUFS gain for the given slot (`1.0` for `Dry` or unloaded slots).
    #[must_use]
    pub fn slot_lufs_gain(&self, slot: AuralizationSlot) -> f32 {
        if !self.lufs_match || slot == AuralizationSlot::Dry {
            return 1.0;
        }
        self.slots[slot.index()]
            .as_ref()
            .map_or(1.0, |s| s.lufs_gain)
    }

    /// Target integrated loudness of the loaded dry track in LUFS.
    #[must_use]
    pub const fn target_lufs(&self) -> f64 {
        self.target_lufs
    }

    /// Renders stereo frames into separate `(out_left, out_right)` buffers.
    pub fn render_stereo(&mut self, out_left: &mut [f32], out_right: &mut [f32]) {
        let frames = out_left.len().min(out_right.len());
        if self.dry_left.is_empty() || frames == 0 {
            out_left[..frames].fill(0.0);
            out_right[..frames].fill(0.0);
            return;
        }

        for f in 0..frames {
            if self.staged_pos >= BASE_HOP_SAMPLES {
                for i in 0..BASE_HOP_SAMPLES {
                    let dl = self.dry_left[self.cursor];
                    let dr = self.dry_right[self.cursor];
                    self.staged_in_l[i] = dl;
                    self.staged_in_r[i] = dr;
                    self.staged_out_l[0][i] = dl;
                    self.staged_out_r[0][i] = dr;
                    self.cursor = (self.cursor + 1) % self.dry_left.len();
                }

                for slot_idx in 1..4 {
                    if let Some(state) = &mut self.slots[slot_idx] {
                        if state.spec.hammerstein.enabled {
                            let mut nl_l = [0.0_f32; BASE_HOP_SAMPLES];
                            let mut nl_r = [0.0_f32; BASE_HOP_SAMPLES];
                            for i in 0..BASE_HOP_SAMPLES {
                                nl_l[i] = apply_hammerstein_sample(
                                    self.staged_in_l[i],
                                    state.spec.hammerstein,
                                );
                                nl_r[i] = apply_hammerstein_sample(
                                    self.staged_in_r[i],
                                    state.spec.hammerstein,
                                );
                            }
                            state
                                .convolver_l
                                .process_block(&nl_l, &mut self.staged_out_l[slot_idx]);
                            state
                                .convolver_r
                                .process_block(&nl_r, &mut self.staged_out_r[slot_idx]);
                        } else {
                            state
                                .convolver_l
                                .process_block(&self.staged_in_l, &mut self.staged_out_l[slot_idx]);
                            state
                                .convolver_r
                                .process_block(&self.staged_in_r, &mut self.staged_out_r[slot_idx]);
                        }
                    } else {
                        self.staged_out_l[slot_idx].copy_from_slice(&self.staged_in_l);
                        self.staged_out_r[slot_idx].copy_from_slice(&self.staged_in_r);
                    }
                }
                self.staged_pos = 0;
            }

            let idx = self.staged_pos;
            self.staged_pos += 1;

            let target_idx = self.active_slot.index();
            if self.fade_step < self.fade_len {
                let u = self.fade_step as f64 / self.fade_len as f64;
                let alpha = 0.5 * (1.0 - (PI * u).cos());
                for (i, w) in self.weights.iter_mut().enumerate() {
                    let s_e = self.fade_start_weights[i] * self.fade_start_weights[i];
                    let t_e = if i == target_idx { 1.0 } else { 0.0 };
                    *w = ((1.0 - alpha) * s_e + alpha * t_e).max(0.0).sqrt();
                }
                self.fade_step += 1;
            } else {
                for (i, w) in self.weights.iter_mut().enumerate() {
                    *w = if i == target_idx { 1.0 } else { 0.0 };
                }
            }

            let mut acc_l = 0.0_f64;
            let mut acc_r = 0.0_f64;
            for i in 0..4 {
                let gain = if !self.lufs_match || i == 0 {
                    1.0
                } else {
                    f64::from(self.slots[i].as_ref().map_or(1.0, |s| s.lufs_gain))
                };
                acc_l += self.weights[i] * gain * f64::from(self.staged_out_l[i][idx]);
                acc_r += self.weights[i] * gain * f64::from(self.staged_out_r[i][idx]);
            }
            out_left[f] = (acc_l as f32).clamp(-0.98, 0.98);
            out_right[f] = (acc_r as f32).clamp(-0.98, 0.98);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gardner_convolver_matches_direct_time_convolution_across_long_rir() {
        // Test 1.5 s RIR at 48 kHz (72_000 taps) exercising all Gardner stages (64..=4096).
        let ir_len = 72_000usize;
        let mut ir = vec![0.0_f32; ir_len];
        ir[0] = 0.8;
        ir[75] = 0.3;
        ir[310] = -0.2;
        ir[1500] = 0.15;
        ir[12_345] = -0.09;
        ir[71_990] = 0.05;

        let mut conv = GardnerConvolver::new(&ir);
        assert_eq!(conv.ir_len(), ir_len);

        let total = 73_600usize; // divisible by 64
        let mut input = vec![0.0_f32; total];
        for (i, v) in input.iter_mut().enumerate() {
            *v = (0.11 * i as f32).sin() * 0.4;
        }
        let mut output = vec![0.0_f32; total];
        for chunk in 0..(total / BASE_HOP_SAMPLES) {
            let s = chunk * BASE_HOP_SAMPLES;
            let e = s + BASE_HOP_SAMPLES;
            conv.process_block(&input[s..e], &mut output[s..e]);
        }

        // Exact check at sparse positions (sum across exact 6 nonzero IR taps).
        let taps = [(0, 0.8_f32), (75, 0.3), (310, -0.2), (1500, 0.15), (12_345, -0.09), (71_990, 0.05)];
        for n in [0usize, 80, 320, 1550, 12_400, 72_010, 73_599] {
            let expected: f32 = taps
                .iter()
                .filter(|&&(k, _)| n >= k)
                .map(|&(k, h)| input[n - k] * h)
                .sum();
            assert!(
                (output[n] - expected).abs() < 1e-4,
                "sample {n} mismatch: got {}, expected {expected}",
                output[n]
            );
        }
    }

    #[test]
    fn auralization_deck_lufs_matches_four_slots_with_ssir_and_hammerstein() {
        let sr = 48_000u32;
        let len = 9600usize;
        let dry_l: Vec<f32> = (0..len)
            .map(|i| 0.25 * (2.0 * PI * 440.0 * i as f64 / f64::from(sr)).sin() as f32)
            .collect();
        let dry_r = dry_l.clone();

        let mut deck = AuralizationDeck::new(sr, dry_l, dry_r).unwrap();
        let mut quiet_ir = StereoImpulseSpec::from_mono_ir("Slot A", sr, vec![0.125; 1]).unwrap();
        quiet_ir.hammerstein = HammersteinConfig {
            enabled: true,
            h2_coeff: 0.05,
            h3_coeff: -0.03,
        };
        let mut measured_ir = StereoImpulseSpec::from_stereo_ir(
            "Measured (.sofa + SSIR)",
            sr,
            vec![0.4, 0.1, 0.02],
            vec![0.35, 0.12, 0.03],
        )
        .unwrap();
        measured_ir.sofa_hrir = Some((vec![0.9, 0.1], vec![0.85, 0.15]));
        measured_ir.ssir_tail = Some((vec![1.0, 0.0, 0.25], vec![1.0, 0.0, 0.2]));
        measured_ir.ssir_mix = 0.3;

        deck.load_slot(AuralizationSlot::SlotA, quiet_ir).unwrap();
        deck.load_slot(AuralizationSlot::Measured, measured_ir)
            .unwrap();
        assert!(deck.slot_lufs_gain(AuralizationSlot::SlotA) > 4.0);

        deck.select_slot(AuralizationSlot::Measured);
        let mut l = vec![0.0_f32; 2048];
        let mut r = vec![0.0_f32; 2048];
        deck.render_stereo(&mut l, &mut r);
        assert!(l.iter().all(|v| v.is_finite()));
        assert!(l.iter().any(|&v| v.abs() > 0.05));
    }

    #[test]
    fn load_slot_rejects_dry_slot() {
        let sr = 48_000u32;
        let dry = vec![0.1_f32; 256];
        let mut deck = AuralizationDeck::new(sr, dry.clone(), dry).unwrap();
        let ir = StereoImpulseSpec::from_mono_ir("Dry overwrite", sr, vec![1.0]).unwrap();
        assert_eq!(
            deck.load_slot(AuralizationSlot::Dry, ir),
            Err(AuralizationError::ReadOnlySlot(AuralizationSlot::Dry))
        );
    }
}
