// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2026 MOSSLS

//! Pure-Rust volumetric radial ray rendering engine for `mos_射光` / `mos_shine`.
//!
//! Intentionally free of `serde_json`, `std::io`, and localization imports so it
//! can be migrated directly into native Rust effect hosts.
//!
//! Pipeline:
//! 1. Source pre-extraction (`Luminance` / `Alpha` / `RGB` / `Lightness`) with
//!    HDR-preserving soft-knee thresholding on premultiplied RGBA `f32` pixels.
//! 2. Exact multi-pass geometric radial integration (exponentially weighted zoom
//!    pyramid) toward `source_point`, with interleaved deterministic spatial
//!    jitter on the finest pass to prevent stepping bands on razor-thin edges.
//! 3. Optional seamless $2\pi$-periodic polar shimmer noise driven by `time`
//!    (`shimmer_amount`, `shimmer_speed`, `shimmer_detail`, `shimmer_phase`).
//! 4. Multi-stop colorize ramp (`None` / `1-Color` / `3-Color` / Electric / Fire /
//!    Sunset / Cyan) with HDR-preserving energy modulation.
//! 5. Transfer mode compositing (`Add` / `Screen` / `Normal`), optional `rays_only`,
//!    `shine_opacity`, and overall `mix`.

use std::f32::consts::PI;
use std::thread;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceChannel {
    Luminance,
    Alpha,
    Rgb,
    Lightness,
}

impl SourceChannel {
    pub fn from_index(idx: i32) -> Self {
        match idx {
            1 => Self::Alpha,
            2 => Self::Rgb,
            3 => Self::Lightness,
            _ => Self::Luminance,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorizeMode {
    None,
    Tint1Color,
    Ramp3Color,
    Electric,
    Fire,
    Sunset,
    Cyan,
}

impl ColorizeMode {
    pub fn from_index(idx: i32) -> Self {
        match idx {
            1 => Self::Tint1Color,
            2 => Self::Ramp3Color,
            3 => Self::Electric,
            4 => Self::Fire,
            5 => Self::Sunset,
            6 => Self::Cyan,
            _ => Self::None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferMode {
    Add,
    Screen,
    Normal,
}

impl TransferMode {
    pub fn from_index(idx: i32) -> Self {
        match idx {
            1 => Self::Screen,
            2 => Self::Normal,
            _ => Self::Add,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Params {
    /// Center of radial rays in buffer pixel coordinates (relative to the frame buffer).
    pub source_point: [f32; 2],
    /// Ray reach percentage `[0, 100]`.
    pub ray_length: f32,
    /// Volumetric intensity / boost multiplier `[0, 10]`.
    pub boost_light: f32,
    /// Opacity percentage of generated rays `[0, 100]`.
    pub shine_opacity: f32,

    pub source_channel: SourceChannel,
    /// Extraction threshold percentage `[0, 100]`.
    pub threshold: f32,
    /// Extraction soft-knee width percentage `[0, 100]`.
    pub threshold_softness: f32,

    /// Exponential attenuation exponent along the ray `[0.1, 5.0]`.
    pub ray_falloff: f32,
    /// Radial integration quality hint `[16, 128]`.
    pub samples: i32,

    /// Polar shimmer modulation strength `[0, 100]`.
    pub shimmer_amount: f32,
    /// Polar shimmer animation speed (cycles/sec).
    pub shimmer_speed: f32,
    /// Polar shimmer angular detail `[1, 100]`.
    pub shimmer_detail: f32,
    /// Polar shimmer angular offset in degrees.
    pub shimmer_phase: f32,

    pub colorize_mode: ColorizeMode,
    pub color_highlights: [f32; 3],
    pub color_midtones: [f32; 3],
    pub color_shadows: [f32; 3],
    pub color_gamma: f32,

    pub transfer_mode: TransferMode,
    pub rays_only: bool,
    /// Overall wet/dry mix percentage `[0, 100]`.
    pub mix: f32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            source_point: [0.0, 0.0],
            ray_length: 35.0,
            boost_light: 1.2,
            shine_opacity: 100.0,
            source_channel: SourceChannel::Luminance,
            threshold: 20.0,
            threshold_softness: 25.0,
            ray_falloff: 1.6,
            samples: 64,
            shimmer_amount: 0.0,
            shimmer_speed: 1.0,
            shimmer_detail: 40.0,
            shimmer_phase: 0.0,
            colorize_mode: ColorizeMode::None,
            color_highlights: [1.0, 0.96, 0.82],
            color_midtones: [1.0, 0.58, 0.16],
            color_shadows: [0.22, 0.08, 0.03],
            color_gamma: 1.0,
            transfer_mode: TransferMode::Add,
            rays_only: false,
            mix: 100.0,
        }
    }
}

/// Compute canvas expansion padding in buffer pixels for radial rays.
/// Capped at 512 px at 1x scale (and EffectCraft's 4096 px protocol limit).
pub fn padding(params: &Params, layer_size: [f64; 2], scale: f64) -> u32 {
    if params.ray_length <= 0.05
        || params.boost_light <= 1e-4
        || params.shine_opacity <= 0.05
        || params.mix <= 0.05
    {
        return 0;
    }
    let s = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let lw = if layer_size[0].is_finite() && layer_size[0] > 0.0 {
        layer_size[0]
    } else {
        0.0
    };
    let lh = if layer_size[1].is_finite() && layer_size[1] > 0.0 {
        layer_size[1]
    } else {
        0.0
    };
    let ref_dim = lw.max(lh);
    let ref_dim = if ref_dim > 0.0 { ref_dim } else { 1080.0 };
    let len_norm = (params.ray_length.clamp(0.0, 100.0) / 100.0) as f64;
    let pad_1x = (ref_dim * 0.28 * len_norm).min(512.0);
    (pad_1x * s).ceil().clamp(0.0, 4096.0) as u32
}

#[inline]
fn sanitize(v: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

#[inline]
fn soft_knee_weight(val: f32, thresh: f32, softness: f32) -> f32 {
    if val <= 0.0 {
        return 0.0;
    }
    let knee = (softness * 0.5).max(0.0);
    if knee <= 1e-5 {
        return if val >= thresh { 1.0 } else { 0.0 };
    }
    let lo = thresh - knee;
    let hi = thresh + knee;
    if val <= lo {
        0.0
    } else if val >= hi {
        1.0
    } else {
        let t = (val - lo) / (hi - lo);
        t * t * (3.0 - 2.0 * t)
    }
}

#[inline]
fn interleaved_gradient_noise(x: f32, y: f32) -> f32 {
    let f = 0.06711056 * x + 0.00583715 * y;
    let v = 52.9829189 * (f - f.floor());
    v - v.floor()
}

#[inline]
fn hash3(ix: i32, iy: i32, iz: i32) -> f32 {
    let mut n = (ix as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((iy as u32).wrapping_mul(668_265_263))
        .wrapping_add((iz as u32).wrapping_mul(2_147_483_647));
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    n ^= n >> 16;
    (n as f32) * (1.0 / 4_294_967_295.0)
}

#[inline]
fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        lerp(a[0], b[0], t),
        lerp(a[1], b[1], t),
        lerp(a[2], b[2], t),
    ]
}

fn value_noise_3d(x: f32, y: f32, z: f32) -> f32 {
    let xi = x.floor() as i32;
    let yi = y.floor() as i32;
    let zi = z.floor() as i32;
    let fx = fade(x - xi as f32);
    let fy = fade(y - yi as f32);
    let fz = fade(z - zi as f32);

    let c000 = hash3(xi, yi, zi);
    let c100 = hash3(xi + 1, yi, zi);
    let c010 = hash3(xi, yi + 1, zi);
    let c110 = hash3(xi + 1, yi + 1, zi);
    let c001 = hash3(xi, yi, zi + 1);
    let c101 = hash3(xi + 1, yi, zi + 1);
    let c011 = hash3(xi, yi + 1, zi + 1);
    let c111 = hash3(xi + 1, yi + 1, zi + 1);

    let x00 = lerp(c000, c100, fx);
    let x10 = lerp(c010, c110, fx);
    let x01 = lerp(c001, c101, fx);
    let x11 = lerp(c011, c111, fx);

    let y0 = lerp(x00, x10, fy);
    let y1 = lerp(x01, x11, fy);

    lerp(y0, y1, fz)
}

/// Seamless 2π-periodic polar shimmer factor evaluated on the unit circle.
#[inline]
fn polar_shimmer(dx: f32, dy: f32, amount: f32, detail: f32, phase_rad: f32, time_z: f32, scale: f32) -> f32 {
    if amount <= 1e-4 {
        return 1.0;
    }
    let dist_sq = dx * dx + dy * dy;
    let min_r = (2.0 * scale).max(1.0);
    let radial_fade = (dist_sq.sqrt() / min_r).clamp(0.0, 1.0);
    let amt = amount * radial_fade;
    if amt <= 1e-4 {
        return 1.0;
    }

    let theta = dy.atan2(dx) + phase_rad;
    let ct = theta.cos();
    let st = theta.sin();

    // Frequency spans broad lobes (~2) up to crisp fine shafts (~16+)
    let base_freq = 2.0 + (detail.clamp(1.0, 100.0) / 100.0) * 14.0;
    let n1 = value_noise_3d(ct * base_freq, st * base_freq, time_z * 0.7);
    let n2 = value_noise_3d(ct * (base_freq * 2.13) + 11.7, st * (base_freq * 2.13) - 5.3, time_z * 1.3 + 17.3);
    let n3 = value_noise_3d(ct * (base_freq * 4.27) - 23.1, st * (base_freq * 4.27) + 19.4, time_z * 2.1 + 41.9);

    let fbm = (0.55 * n1 + 0.30 * n2 + 0.15 * n3).clamp(0.0, 1.0);
    // Modulate rays around ~1.0 while carving dark cathedral shafts as amount rises.
    (1.0 - amt + amt * (0.2 + 1.6 * fbm)).max(0.0)
}

#[inline]
fn colorize_ray(rgb: [f32; 3], params: &Params, boost: f32) -> [f32; 3] {
    let r = rgb[0].max(0.0) * boost;
    let g = rgb[1].max(0.0) * boost;
    let b = rgb[2].max(0.0) * boost;
    let lum = (0.2126 * r + 0.7152 * g + 0.0722 * b).max(0.0);
    if lum <= 1e-7 {
        return [0.0, 0.0, 0.0];
    }

    let gamma = params.color_gamma.clamp(0.1, 4.0);
    let inv_gamma = 1.0 / gamma;

    match params.colorize_mode {
        ColorizeMode::None => {
            if (gamma - 1.0).abs() <= 1e-3 {
                [r, g, b]
            } else {
                let adj = lum.powf(inv_gamma) / lum;
                [r * adj, g * adj, b * adj]
            }
        }
        ColorizeMode::Tint1Color => {
            let energy = lum.powf(inv_gamma);
            [
                params.color_highlights[0].max(0.0) * energy,
                params.color_highlights[1].max(0.0) * energy,
                params.color_highlights[2].max(0.0) * energy,
            ]
        }
        ColorizeMode::Ramp3Color
        | ColorizeMode::Electric
        | ColorizeMode::Fire
        | ColorizeMode::Sunset
        | ColorizeMode::Cyan => {
            let (shadows, midtones, highlights) = match params.colorize_mode {
                ColorizeMode::Ramp3Color => (
                    params.color_shadows,
                    params.color_midtones,
                    params.color_highlights,
                ),
                ColorizeMode::Electric => (
                    [0.06, 0.12, 0.45],
                    [0.28, 0.65, 1.0],
                    [0.95, 0.99, 1.0],
                ),
                ColorizeMode::Fire => (
                    [0.35, 0.03, 0.01],
                    [1.0, 0.36, 0.05],
                    [1.0, 0.96, 0.65],
                ),
                ColorizeMode::Sunset => (
                    [0.24, 0.08, 0.36],
                    [0.96, 0.34, 0.32],
                    [1.0, 0.90, 0.58],
                ),
                ColorizeMode::Cyan => (
                    [0.02, 0.16, 0.28],
                    [0.08, 0.82, 0.88],
                    [0.88, 1.0, 1.0],
                ),
                _ => unreachable!(),
            };
            let t = lum.clamp(0.0, 1.0).powf(inv_gamma);
            let ramp = if t < 0.5 {
                lerp3(shadows, midtones, t * 2.0)
            } else {
                lerp3(midtones, highlights, (t - 0.5) * 2.0)
            };
            let energy = if lum > 1.0 { lum } else { t };
            [
                ramp[0].max(0.0) * energy,
                ramp[1].max(0.0) * energy,
                ramp[2].max(0.0) * energy,
            ]
        }
    }
}

/// Bilinear fetch from a 3-channel RGB buffer (`w * h * 3`), returning `[0, 0, 0]` outside bounds.
#[inline]
fn sample_rgb_bilinear(buf: &[f32], w: usize, h: usize, x: f32, y: f32) -> [f32; 3] {
    if x <= -1.0 || y <= -1.0 || x >= w as f32 || y >= h as f32 {
        return [0.0, 0.0, 0.0];
    }
    let wf = w as i32;
    let hf = h as i32;
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let x1 = x0 + 1;
    let y1 = y0 + 1;

    let mut r = 0.0f32;
    let mut g = 0.0f32;
    let mut b = 0.0f32;

    let row0_valid = y0 >= 0 && y0 < hf;
    let row1_valid = y1 >= 0 && y1 < hf;
    let col0_valid = x0 >= 0 && x0 < wf;
    let col1_valid = x1 >= 0 && x1 < wf;

    let inv_fx = 1.0 - fx;
    let inv_fy = 1.0 - fy;

    if row0_valid {
        let ro = y0 as usize * w;
        if col0_valid {
            let wt = inv_fx * inv_fy;
            let i = (ro + x0 as usize) * 3;
            r += buf[i] * wt;
            g += buf[i + 1] * wt;
            b += buf[i + 2] * wt;
        }
        if col1_valid {
            let wt = fx * inv_fy;
            let i = (ro + x1 as usize) * 3;
            r += buf[i] * wt;
            g += buf[i + 1] * wt;
            b += buf[i + 2] * wt;
        }
    }
    if row1_valid {
        let ro = y1 as usize * w;
        if col0_valid {
            let wt = inv_fx * fy;
            let i = (ro + x0 as usize) * 3;
            r += buf[i] * wt;
            g += buf[i + 1] * wt;
            b += buf[i + 2] * wt;
        }
        if col1_valid {
            let wt = fx * fy;
            let i = (ro + x1 as usize) * 3;
            r += buf[i] * wt;
            g += buf[i + 1] * wt;
            b += buf[i + 2] * wt;
        }
    }
    [r, g, b]
}

fn thread_count(rows: usize) -> usize {
    if rows < 64 {
        return 1;
    }
    let avail = thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    avail.clamp(1, 16).min(rows / 16).max(1)
}

/// Choose `(passes, taps_per_pass)` for exact geometric radial integration.
/// Total effective taps = `taps^passes` while total fetches per pixel = `passes * taps`.
fn pyramid_plan(samples: i32) -> (usize, usize) {
    let s = samples.clamp(16, 128);
    if s <= 24 {
        (3, 4) // 64 effective taps, 12 fetches
    } else if s <= 40 {
        (3, 5) // 125 effective taps, 15 fetches
    } else if s <= 64 {
        (4, 4) // 256 effective taps, 16 fetches
    } else if s <= 96 {
        (4, 5) // 625 effective taps, 20 fetches
    } else {
        (4, 6) // 1296 effective taps, 24 fetches
    }
}

/// Extract emitter RGB energy per pixel from premultiplied RGBA input.
fn extract_source(pixels: &[f32], w: usize, h: usize, params: &Params) -> Vec<f32> {
    let mut src = vec![0.0f32; w * h * 3];
    let thresh = (params.threshold.clamp(0.0, 100.0) / 100.0).max(0.0);
    let softness = (params.threshold_softness.clamp(0.0, 100.0) / 100.0).max(0.0);
    let channel = params.source_channel;
    let nt = thread_count(h);
    let chunk_rows = h.div_ceil(nt);

    thread::scope(|scope| {
        for (ti, dst_chunk) in src.chunks_mut(chunk_rows * w * 3).enumerate() {
            let y_start = ti * chunk_rows;
            let row_count = dst_chunk.len() / (w * 3);
            let src_slice = &pixels[y_start * w * 4..(y_start + row_count) * w * 4];
            scope.spawn(move || {
                for p in 0..row_count * w {
                    let si = p * 4;
                    let di = p * 3;
                    let r = sanitize(src_slice[si]).max(0.0);
                    let g = sanitize(src_slice[si + 1]).max(0.0);
                    let b = sanitize(src_slice[si + 2]).max(0.0);
                    let a = sanitize(src_slice[si + 3]).clamp(0.0, 1.0);

                    match channel {
                        SourceChannel::Alpha => {
                            let w_t = soft_knee_weight(a, thresh, softness);
                            let v = a * w_t;
                            dst_chunk[di] = v;
                            dst_chunk[di + 1] = v;
                            dst_chunk[di + 2] = v;
                        }
                        SourceChannel::Luminance => {
                            if a <= 1e-6 {
                                continue;
                            }
                            let inv_a = 1.0 / a;
                            let lum_u = 0.2126 * (r * inv_a) + 0.7152 * (g * inv_a) + 0.0722 * (b * inv_a);
                            let w_t = soft_knee_weight(lum_u, thresh, softness);
                            dst_chunk[di] = r * w_t;
                            dst_chunk[di + 1] = g * w_t;
                            dst_chunk[di + 2] = b * w_t;
                        }
                        SourceChannel::Rgb => {
                            if a <= 1e-6 {
                                continue;
                            }
                            let inv_a = 1.0 / a;
                            let wr = soft_knee_weight(r * inv_a, thresh, softness);
                            let wg = soft_knee_weight(g * inv_a, thresh, softness);
                            let wb = soft_knee_weight(b * inv_a, thresh, softness);
                            dst_chunk[di] = r * wr;
                            dst_chunk[di + 1] = g * wg;
                            dst_chunk[di + 2] = b * wb;
                        }
                        SourceChannel::Lightness => {
                            if a <= 1e-6 {
                                continue;
                            }
                            let inv_a = 1.0 / a;
                            let ur = r * inv_a;
                            let ug = g * inv_a;
                            let ub = b * inv_a;
                            let light_u = 0.5 * (ur.max(ug).max(ub) + ur.min(ug).min(ub));
                            let w_t = soft_knee_weight(light_u, thresh, softness);
                            dst_chunk[di] = r * w_t;
                            dst_chunk[di + 1] = g * w_t;
                            dst_chunk[di + 2] = b * w_t;
                        }
                    }
                }
            });
        }
    });

    src
}

fn radial_zoom_pass(
    src: &[f32],
    dst: &mut [f32],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    taps: usize,
    step_q: f32,
    step_beta: f32,
    apply_jitter: bool,
) {
    let mut w_sum = 0.0f32;
    let mut wt = 1.0f32;
    for _ in 0..taps {
        w_sum += wt;
        wt *= step_beta;
    }
    let inv_w_sum = if w_sum > 1e-8 { 1.0 / w_sum } else { 1.0 };

    let nt = thread_count(h);
    let chunk_rows = h.div_ceil(nt);

    thread::scope(|scope| {
        for (ti, dst_chunk) in dst.chunks_mut(chunk_rows * w * 3).enumerate() {
            let y_start = ti * chunk_rows;
            let row_count = dst_chunk.len() / (w * 3);
            scope.spawn(move || {
                for ry in 0..row_count {
                    let y = y_start + ry;
                    let dy = y as f32 - cy;
                    let row_off = ry * w * 3;
                    for x in 0..w {
                        let dx = x as f32 - cx;
                        let mut scale = if apply_jitter {
                            let j = interleaved_gradient_noise(x as f32, y as f32);
                            1.0 - j * (1.0 - step_q)
                        } else {
                            1.0
                        };
                        let mut weight = 1.0f32;
                        let mut ar = 0.0f32;
                        let mut ag = 0.0f32;
                        let mut ab = 0.0f32;

                        for _ in 0..taps {
                            let sx = cx + dx * scale;
                            let sy = cy + dy * scale;
                            let s = sample_rgb_bilinear(src, w, h, sx, sy);
                            ar += s[0] * weight;
                            ag += s[1] * weight;
                            ab += s[2] * weight;
                            scale *= step_q;
                            weight *= step_beta;
                        }

                        let di = row_off + x * 3;
                        dst_chunk[di] = ar * inv_w_sum;
                        dst_chunk[di + 1] = ag * inv_w_sum;
                        dst_chunk[di + 2] = ab * inv_w_sum;
                    }
                }
            });
        }
    });
}

fn sanitize_buffer(pixels: &mut [f32]) {
    for v in pixels.iter_mut() {
        if !v.is_finite() {
            *v = 0.0;
        }
    }
}

/// Render `mos_shine` in place on a premultiplied RGBA `f32` buffer.
pub fn render(
    pixels: &mut [f32],
    w: usize,
    h: usize,
    _origin: [f64; 2],
    _layer_size: [f64; 2],
    scale: f64,
    time: f64,
    params: &Params,
) -> Result<(), String> {
    let expected = w
        .checked_mul(h)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "frame dimensions overflow".to_string())?;
    if pixels.len() < expected {
        return Err(format!(
            "pixel buffer too small: got {}, need {expected}",
            pixels.len()
        ));
    }
    if w == 0 || h == 0 {
        return Ok(());
    }

    let mix = (sanitize(params.mix) / 100.0).clamp(0.0, 1.0);
    if mix <= 1e-5 {
        sanitize_buffer(&mut pixels[..expected]);
        return Ok(());
    }

    let s = if scale.is_finite() && scale > 0.0 {
        scale as f32
    } else {
        1.0
    };
    let ray_len_pct = sanitize(params.ray_length).clamp(0.0, 100.0);
    let boost_raw = sanitize(params.boost_light).max(0.0);
    let shine_op = (sanitize(params.shine_opacity) / 100.0).clamp(0.0, 1.0);
    let rays_only = params.rays_only;

    // Fast path when rays contribute zero energy.
    if ray_len_pct <= 0.05 || boost_raw <= 1e-5 || shine_op <= 1e-5 {
        if rays_only {
            for p in pixels[..expected].chunks_exact_mut(4) {
                let inv = 1.0 - mix;
                p[0] = sanitize(p[0]) * inv;
                p[1] = sanitize(p[1]) * inv;
                p[2] = sanitize(p[2]) * inv;
                p[3] = sanitize(p[3]).clamp(0.0, 1.0) * inv;
            }
        } else {
            sanitize_buffer(&mut pixels[..expected]);
        }
        return Ok(());
    }

    let cx = sanitize(params.source_point[0]);
    let cy = sanitize(params.source_point[1]);

    // Extract source emitter RGB energy
    let mut buf_a = extract_source(&pixels[..expected], w, h, params);
    let mut buf_b = vec![0.0f32; w * h * 3];

    let (passes, taps) = pyramid_plan(params.samples);
    let total_taps = (taps as u32).pow(passes as u32) as f32;
    let effective_len = (ray_len_pct / 100.0).clamp(0.0, 0.975);
    let q = (1.0 - effective_len).powf(1.0 / total_taps);

    let falloff = sanitize(params.ray_falloff).clamp(0.1, 5.0);
    let decay = falloff * 1.4;
    let beta = (-decay / (total_taps - 1.0).max(1.0)).exp();

    // Execute exact geometric radial zoom-blur passes: base-k representation hits every tap once.
    let mut stride: u32 = 1;
    for pass in 0..passes {
        let step_q = q.powi(stride as i32);
        let step_beta = beta.powi(stride as i32);
        let apply_jitter = pass == 0;
        radial_zoom_pass(
            &buf_a,
            &mut buf_b,
            w,
            h,
            cx,
            cy,
            taps,
            step_q,
            step_beta,
            apply_jitter,
        );
        std::mem::swap(&mut buf_a, &mut buf_b);
        stride *= taps as u32;
    }

    // Smooth fade-in near ray_length=0% to avoid abrupt pop when animating from 0.
    let len_fade = (ray_len_pct / 3.0).clamp(0.0, 1.0);
    let boost = boost_raw * len_fade;

    let shimmer_amt = (sanitize(params.shimmer_amount) / 100.0).clamp(0.0, 1.0);
    let shimmer_detail = sanitize(params.shimmer_detail).clamp(1.0, 100.0);
    let shimmer_phase_rad = sanitize(params.shimmer_phase) * (PI / 180.0);
    let t_sec = if time.is_finite() { time } else { 0.0 };
    let shimmer_speed = if params.shimmer_speed.is_finite() {
        params.shimmer_speed as f64
    } else {
        0.0
    };
    let time_z = (t_sec * shimmer_speed) as f32;

    let transfer = params.transfer_mode;
    let nt = thread_count(h);
    let chunk_rows = h.div_ceil(nt);

    thread::scope(|scope| {
        for (ti, px_chunk) in pixels[..expected].chunks_mut(chunk_rows * w * 4).enumerate() {
            let y_start = ti * chunk_rows;
            let row_count = px_chunk.len() / (w * 4);
            let ray_slice = &buf_a[y_start * w * 3..(y_start + row_count) * w * 3];
            scope.spawn(move || {
                for ry in 0..row_count {
                    let y = y_start + ry;
                    let dy = y as f32 - cy;
                    let row_ray_off = ry * w * 3;
                    let row_px_off = ry * w * 4;
                    for x in 0..w {
                        let ri = row_ray_off + x * 3;
                        let pi = row_px_off + x * 4;

                        let br = sanitize(px_chunk[pi]).max(0.0);
                        let bg = sanitize(px_chunk[pi + 1]).max(0.0);
                        let bb = sanitize(px_chunk[pi + 2]).max(0.0);
                        let ba = sanitize(px_chunk[pi + 3]).clamp(0.0, 1.0);

                        let shim = if shimmer_amt > 1e-4 {
                            let dx = x as f32 - cx;
                            polar_shimmer(
                                dx,
                                dy,
                                shimmer_amt,
                                shimmer_detail,
                                shimmer_phase_rad,
                                time_z,
                                s,
                            )
                        } else {
                            1.0
                        };

                        let colored = colorize_ray(
                            [ray_slice[ri], ray_slice[ri + 1], ray_slice[ri + 2]],
                            params,
                            boost * shim,
                        );
                        let rr = sanitize(colored[0]).max(0.0) * shine_op;
                        let rg = sanitize(colored[1]).max(0.0) * shine_op;
                        let rb = sanitize(colored[2]).max(0.0) * shine_op;
                        let ra = rr.max(rg).max(rb).clamp(0.0, 1.0);

                        let (cr, cg, cb, ca) = if rays_only {
                            (rr, rg, rb, ra)
                        } else {
                            match transfer {
                                TransferMode::Add => (
                                    br + rr,
                                    bg + rg,
                                    bb + rb,
                                    (ba + ra * (1.0 - ba)).clamp(0.0, 1.0),
                                ),
                                TransferMode::Screen => (
                                    br + rr - br.min(1.0) * rr.min(1.0),
                                    bg + rg - bg.min(1.0) * rg.min(1.0),
                                    bb + rb - bb.min(1.0) * rb.min(1.0),
                                    (ba + ra * (1.0 - ba)).clamp(0.0, 1.0),
                                ),
                                TransferMode::Normal => {
                                    let inv_ra = 1.0 - ra;
                                    (
                                        rr + br * inv_ra,
                                        rg + bg * inv_ra,
                                        rb + bb * inv_ra,
                                        (ra + ba * inv_ra).clamp(0.0, 1.0),
                                    )
                                }
                            }
                        };

                        let inv_m = 1.0 - mix;
                        px_chunk[pi] = sanitize(br * inv_m + cr * mix);
                        px_chunk[pi + 1] = sanitize(bg * inv_m + cg * mix);
                        px_chunk[pi + 2] = sanitize(bb * inv_m + cb * mix);
                        px_chunk[pi + 3] = sanitize(ba * inv_m + ca * mix).clamp(0.0, 1.0);
                    }
                }
            });
        }
    });

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_spot(w: usize, h: usize, cx: usize, cy: usize, rad: f32, col: [f32; 4]) -> Vec<f32> {
        let mut buf = vec![0.0f32; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let dx = x as f32 - cx as f32;
                let dy = y as f32 - cy as f32;
                if dx * dx + dy * dy <= rad * rad {
                    let i = (y * w + x) * 4;
                    buf[i] = col[0] * col[3];
                    buf[i + 1] = col[1] * col[3];
                    buf[i + 2] = col[2] * col[3];
                    buf[i + 3] = col[3];
                }
            }
        }
        buf
    }

    #[test]
    fn padding_scales_and_caps() {
        let mut p = Params::default();
        assert!(padding(&p, [1920.0, 1080.0], 1.0) > 0);
        assert_eq!(padding(&p, [1920.0, 1080.0], 1.0), 189);
        assert_eq!(padding(&p, [1920.0, 1080.0], 0.5), 95);

        p.ray_length = 100.0;
        assert_eq!(padding(&p, [4000.0, 4000.0], 1.0), 512);
        assert_eq!(padding(&p, [4000.0, 4000.0], 2.0), 1024);

        p.ray_length = 0.0;
        assert_eq!(padding(&p, [1920.0, 1080.0], 1.0), 0);

        p.ray_length = 50.0;
        p.mix = 0.0;
        assert_eq!(padding(&p, [1920.0, 1080.0], 1.0), 0);
    }

    #[test]
    fn mix_zero_is_identity_and_sanitizes() {
        let w = 64;
        let h = 64;
        let orig = make_spot(w, h, 32, 32, 8.0, [0.9, 0.5, 0.2, 1.0]);
        let mut buf = orig.clone();
        buf[0] = f32::NAN;
        buf[1] = f32::INFINITY;
        let p = Params {
            source_point: [32.0, 32.0],
            mix: 0.0,
            ..Params::default()
        };
        render(&mut buf, w, h, [0.0, 0.0], [64.0, 64.0], 1.0, 0.0, &p).unwrap();
        assert_eq!(buf[0], 0.0);
        assert_eq!(buf[1], 0.0);
        for i in 4..buf.len() {
            assert_eq!(buf[i], orig[i]);
        }
    }

    #[test]
    fn radial_rays_extend_outward_from_source_point() {
        let w = 128;
        let h = 128;
        let mut buf = make_spot(w, h, 64, 64, 10.0, [1.0, 1.0, 1.0, 1.0]);
        let p = Params {
            source_point: [64.0, 64.0],
            ray_length: 60.0,
            boost_light: 2.0,
            rays_only: true,
            ..Params::default()
        };
        render(&mut buf, w, h, [0.0, 0.0], [128.0, 128.0], 1.0, 0.0, &p).unwrap();
        // Outside the 10px spot at radius 22px should receive bright rays.
        let sample_px = &buf[(64 * w + 86) * 4..(64 * w + 86) * 4 + 4];
        assert!(sample_px[0] > 0.05 && sample_px[3] > 0.05, "got {:?}", sample_px);
        // Far corner (outside ray reach) should remain near zero.
        let corner = &buf[0..4];
        assert!(corner[0] < 1e-4 && corner[3] < 1e-4, "corner got {:?}", corner);
    }

    #[test]
    fn shimmer_animates_with_time_and_is_seamless() {
        let w = 96;
        let h = 96;
        let src = make_spot(w, h, 48, 48, 12.0, [1.0, 1.0, 1.0, 1.0]);
        let mut b0 = src.clone();
        let mut b1 = src.clone();
        let p = Params {
            source_point: [48.0, 48.0],
            ray_length: 65.0,
            boost_light: 1.5,
            shimmer_amount: 90.0,
            shimmer_speed: 1.5,
            shimmer_detail: 45.0,
            rays_only: true,
            ..Params::default()
        };
        render(&mut b0, w, h, [0.0, 0.0], [96.0, 96.0], 1.0, 0.0, &p).unwrap();
        render(&mut b1, w, h, [0.0, 0.0], [96.0, 96.0], 1.0, 1.25, &p).unwrap();
        let diff: f32 = b0
            .iter()
            .zip(b1.iter())
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(diff > 1.0, "shimmer must change with time, diff={diff}");

        // Seamless wrap check at theta = -pi vs +pi
        let s_neg = polar_shimmer(-30.0, -1e-4, 1.0, 50.0, 0.0, 0.7, 1.0);
        let s_pos = polar_shimmer(-30.0, 1e-4, 1.0, 50.0, 0.0, 0.7, 1.0);
        assert!(
            (s_neg - s_pos).abs() < 0.02,
            "polar shimmer seam mismatch: {s_neg} vs {s_pos}"
        );
    }

    #[test]
    fn source_channel_alpha_shines_black_silhouette() {
        let w = 96;
        let h = 96;
        let black_opaque = make_spot(w, h, 48, 48, 12.0, [0.0, 0.0, 0.0, 1.0]);

        let mut lum_buf = black_opaque.clone();
        let p_lum = Params {
            source_point: [48.0, 48.0],
            source_channel: SourceChannel::Luminance,
            ray_length: 60.0,
            rays_only: true,
            ..Params::default()
        };
        render(&mut lum_buf, w, h, [0.0, 0.0], [96.0, 96.0], 1.0, 0.0, &p_lum).unwrap();
        assert!(lum_buf[(48 * w + 68) * 4] < 1e-5);

        let mut alpha_buf = black_opaque;
        let p_alpha = Params {
            source_point: [48.0, 48.0],
            source_channel: SourceChannel::Alpha,
            ray_length: 60.0,
            boost_light: 2.0,
            rays_only: true,
            ..Params::default()
        };
        render(&mut alpha_buf, w, h, [0.0, 0.0], [96.0, 96.0], 1.0, 0.0, &p_alpha).unwrap();
        assert!(alpha_buf[(48 * w + 68) * 4] > 0.05);
    }

    #[test]
    fn hdr_values_preserved_without_nan_or_clipping() {
        let w = 64;
        let h = 64;
        let mut buf = make_spot(w, h, 32, 32, 6.0, [3.0, 1.5, 0.5, 1.0]);
        let p = Params {
            source_point: [32.0, 32.0],
            ray_length: 50.0,
            boost_light: 1.5,
            transfer_mode: TransferMode::Screen,
            ..Params::default()
        };
        render(&mut buf, w, h, [0.0, 0.0], [64.0, 64.0], 1.0, 0.0, &p).unwrap();
        assert!(buf.iter().all(|v| v.is_finite()));
        assert!(buf[(32 * w + 32) * 4] > 2.5, "HDR core clipped");
    }

    #[test]
    fn colorize_presets_and_modes_produce_distinct_hues() {
        let w = 64;
        let h = 64;
        let src = make_spot(w, h, 32, 32, 8.0, [1.0, 1.0, 1.0, 1.0]);
        let mut fire = src.clone();
        let mut cyan = src;
        let mut pf = Params {
            source_point: [32.0, 32.0],
            ray_length: 60.0,
            colorize_mode: ColorizeMode::Fire,
            rays_only: true,
            ..Params::default()
        };
        render(&mut fire, w, h, [0.0, 0.0], [64.0, 64.0], 1.0, 0.0, &pf).unwrap();
        pf.colorize_mode = ColorizeMode::Cyan;
        render(&mut cyan, w, h, [0.0, 0.0], [64.0, 64.0], 1.0, 0.0, &pf).unwrap();
        let idx = (32 * w + 46) * 4;
        assert!(fire[idx] > fire[idx + 2], "fire should be warm");
        assert!(cyan[idx + 2] > cyan[idx], "cyan should be cool");
    }

    #[test]
    fn screen_and_normal_and_add_differ_sensibly() {
        let w = 64;
        let h = 64;
        let mut src = make_spot(w, h, 32, 32, 8.0, [1.0, 1.0, 1.0, 1.0]);
        // Give background a dim blue fill
        for p in src.chunks_exact_mut(4) {
            if p[3] == 0.0 {
                p[0] = 0.2;
                p[1] = 0.3;
                p[2] = 0.5;
                p[3] = 1.0;
            }
        }
        let mut b_add = src.clone();
        let mut b_scr = src.clone();
        let mut b_nrm = src;
        let mut p = Params {
            source_point: [32.0, 32.0],
            ray_length: 60.0,
            threshold: 70.0,
            boost_light: 1.5,
            transfer_mode: TransferMode::Add,
            ..Params::default()
        };
        render(&mut b_add, w, h, [0.0, 0.0], [64.0, 64.0], 1.0, 0.0, &p).unwrap();
        p.transfer_mode = TransferMode::Screen;
        render(&mut b_scr, w, h, [0.0, 0.0], [64.0, 64.0], 1.0, 0.0, &p).unwrap();
        p.transfer_mode = TransferMode::Normal;
        render(&mut b_nrm, w, h, [0.0, 0.0], [64.0, 64.0], 1.0, 0.0, &p).unwrap();

        let idx = (32 * w + 46) * 4;
        // Over positive background, Add >= Screen >= Normal for neutral rays
        assert!(b_add[idx] >= b_scr[idx] - 1e-5);
        assert!(b_scr[idx] >= b_nrm[idx] - 1e-5);
        assert!(b_add[idx] > 0.2);
    }
}
