//! Sound-effect mixer: 8-bit PCM voices resampled into an interleaved stereo stream.
//!
//! With every audio enhancement at 0 the mixer runs the plain path ([`Mixer::mix_unclipped`]
//! → `mix_plain`): the original driver's resampling — nearest-sample stepping on its 22050 Hz
//! mix grid (docs/re/08 rev 5: SBL0 mixes `Σ int8(sample)·v` at fn 0x10 CX = 22050; nothing
//! interpolates), held to the output rate — a fixed per-voice balance from the screen position
//! at the start, master 0.6. SampleInterpolation 1 alone (linear) runs the same path with the
//! linear kernel, byte-identical to the mixer before the enhancements (tests/audio_golden.rs).
//!
//! The optional enhancements (crate::enhance, ids 12–14) switch to the "enhanced" path:
//!
//! * **SampleInterpolation** (14): 0 = original nearest (22050 Hz grid), 1 = linear, 2 =
//!   band-limited: a 32-tap Kaiser-windowed sinc (β = 6, cutoff 0.44 of the *source* rate,
//!   1024-phase table, nearest phase) that removes the spectral images of the 11–22 kHz samples
//!   above their Nyquist frequency instead of letting them through as grit.
//! * **PositionalAudio** (12): every voice keeps its emitter (thing + part). Before each mix
//!   block [`Game::update_audio`] maps the emitter into the camera space of the active view:
//!   pan = sin(azimuth)·0.75 with an equal-power law, gain = 1 inside 1.25× the hero's camera
//!   distance, inverse-distance beyond, ×0.7 when off screen, ×0.4 when the thing is not drawn
//!   in this view (another area), floor 0.1. Gains glide per sample (40 ms one-pole) so camera
//!   cuts and movement do not click. Sounds without an emitter stay centred at full level.
//! * **Reverb** (13): mono send → 11 ms predelay → 4 series allpass diffusers → 8-line feedback
//!   delay network (Hadamard matrix, 31–74 ms prime lengths, one-pole damping per line), stereo
//!   output from disjoint line sets. Room parameters come from [`room_from_depth`] (per view,
//!   cached by camera) and glide over ~250 ms on view changes; delay lengths never change, so
//!   parameter changes cannot click or pitch-shift.
//!
//! Everything is per-sample state, so the output does not depend on the block size; buffers are
//! allocated on first use / when the block size or rate grows, never in steady state.
use crate::assets::SoundData;
use crate::math::V3;
use std::rc::Rc;

/// Maximum simultaneous voices; the oldest is dropped beyond this.
pub const MAX_VOICES: usize = 16;

/// The thing (and part) a sound comes from, for positional audio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Emitter {
    /// Thing index.
    pub thing: usize,
    /// Part id within the thing's skeleton (`-1`/unknown = the thing's position).
    pub part: i32,
    /// Gain the cue would have at full audibility (the positional model replaces the original
    /// hero-distance audibility with camera-relative attenuation).
    pub full_gain: f32,
    /// Last known world position (kept when the thing disappears).
    pub pos: V3,
}

struct Voice {
    data: Rc<SoundData>,
    /// Position in source samples.
    pos: f64,
    gain_l: f32,
    gain_r: f32,
    emitter: Option<Emitter>,
    /// Enhanced path: target / smoothed gains (left, right, reverb send).
    tgt: [f32; 3],
    cur: [f32; 3],
    fresh: bool,
}

/// Which enhanced features are active (from `Game::enhance`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modes {
    pub interp: i32,
    pub positional: bool,
    pub reverb: i32,
}

impl Modes {
    pub fn original(&self) -> bool {
        self.interp == 0 && !self.positional && self.reverb == 0
    }
    /// Handled by the plain (pre-enhancement) mixer: no positional audio, no reverb, nearest or
    /// linear kernel.
    fn plain(&self) -> bool {
        self.interp <= 1 && !self.positional && self.reverb == 0
    }
    /// Effects-bus trim of the enhanced path: equal-power panning and the reverb's coherent
    /// early energy raise peaks; this keeps typical peaks near −2 dBFS before the final clip.
    pub fn trim(&self) -> f32 {
        if self.plain() {
            1.0
        } else if self.reverb == 1 {
            ENH_TRIM_REVERB_LIGHT
        } else if self.reverb != 0 {
            ENH_TRIM_REVERB
        } else {
            ENH_TRIM
        }
    }
}

/// Mix rate of the original sample driver (SBL0 fn 0x10, docs/re/08 rev 5).
pub const DOS_MIX_RATE: u32 = 22050;
/// Effects-bus trims of the enhanced modes (see [`Modes::trim`]).
pub const ENH_TRIM: f32 = 0.9;
pub const ENH_TRIM_REVERB: f32 = 0.78;
pub const ENH_TRIM_REVERB_LIGHT: f32 = 0.85;

/// Source index played at source position `pos` by the original driver: it steps the sample
/// once per 22050 Hz mix frame without interpolation, so the output holds sample
/// `floor(floor(t·22050)·rate/22050)` at time t = pos / rate.
#[inline]
fn zoh_index(pos: f64, src_rate: u32) -> usize {
    let m = (pos * DOS_MIX_RATE as f64 / src_rate as f64) as u64;
    (m * src_rate as u64 / DOS_MIX_RATE as u64) as usize
}

pub struct Mixer {
    voices: Vec<Voice>,
    pub master: f32,
    pub modes: Modes,
    send: Vec<f32>,
    reverb: Reverb,
    /// Camera whose room parameters are loaded into the reverb.
    room_cam: Option<usize>,
}

impl Default for Mixer {
    fn default() -> Self {
        Mixer::new()
    }
}

impl Mixer {
    pub fn new() -> Mixer {
        Mixer {
            voices: Vec::with_capacity(MAX_VOICES),
            master: 0.6,
            modes: Modes::default(),
            send: Vec::new(),
            reverb: Reverb::default(),
            room_cam: None,
        }
    }

    /// Start a sound; `pan` −1 (left) … 1 (right).
    pub fn play(&mut self, data: Rc<SoundData>, volume: f32, pan: f32) {
        self.play_from(data, volume, pan, None);
    }

    /// Start a sound coming from `emitter` (used by positional audio; the original path ignores it).
    pub fn play_from(&mut self, data: Rc<SoundData>, volume: f32, pan: f32, emitter: Option<Emitter>) {
        if data.samples.is_empty() {
            return;
        }
        if self.voices.len() >= MAX_VOICES {
            self.voices.remove(0);
        }
        let p = pan.clamp(-1.0, 1.0);
        let v = volume.clamp(0.0, 2.0);
        let (gl, gr) = (v * (1.0 - p.max(0.0)), v * (1.0 + p.min(0.0)));
        let t = [gl, gr, 0.5 * (gl + gr)];
        self.voices.push(Voice {
            data,
            pos: 0.0,
            gain_l: gl,
            gain_r: gr,
            emitter,
            tgt: t,
            cur: t,
            fresh: true,
        });
    }

    pub fn active(&self) -> usize {
        self.voices.len()
    }

    /// Mix into `out` (interleaved stereo, overwritten) at `rate` Hz, soft-clipped.
    pub fn mix(&mut self, out: &mut [f32], rate: u32) {
        self.mix_unclipped(out, rate);
        for s in out.iter_mut() {
            *s = soft_clip(*s);
        }
    }

    /// Mix into `out` (overwritten) scaled by `master`, without clipping (the caller adds music
    /// and clips once).
    pub fn mix_unclipped(&mut self, out: &mut [f32], rate: u32) {
        if self.modes.plain() {
            if self.reverb.active {
                self.reverb.clear();
            }
            self.mix_plain(out, rate, self.modes.interp == 0);
        } else {
            self.mix_enhanced(out, rate);
        }
    }

    /// The pre-enhancement mixer (its linear kernel byte-identical to before), or with
    /// `nearest` the original driver's stepping.
    fn mix_plain(&mut self, out: &mut [f32], rate: u32, nearest: bool) {
        out.fill(0.0);
        let rate = rate.clamp(4000, 384_000) as f64;
        let frames = out.len() / 2;
        for v in &mut self.voices {
            let src = &v.data.samples;
            let step = v.data.rate as f64 / rate;
            let n = src.len();
            for f in 0..frames {
                let i = v.pos as usize;
                if i >= n {
                    break;
                }
                let s = if nearest {
                    src[zoh_index(v.pos, v.data.rate).min(n - 1)]
                } else {
                    let fr = (v.pos - i as f64) as f32;
                    let a = src[i];
                    let b = if i + 1 < n { src[i + 1] } else { 0.0 };
                    a + (b - a) * fr
                };
                out[f * 2] += s * v.gain_l;
                out[f * 2 + 1] += s * v.gain_r;
                v.pos += step;
            }
        }
        self.voices
            .retain(|v| (v.pos as usize) < v.data.samples.len());
        let m = self.master;
        for s in out.iter_mut() {
            *s *= m;
        }
    }

    fn mix_enhanced(&mut self, out: &mut [f32], rate: u32) {
        out.fill(0.0);
        let rate = rate.clamp(4000, 384_000);
        let ratef = rate as f64;
        let frames = out.len() / 2;
        let reverb = self.modes.reverb != 0;
        if reverb {
            if self.send.len() < frames {
                self.send.resize(frames, 0.0);
            }
            self.send[..frames].fill(0.0);
        }
        let sinc = self.modes.interp == 2;
        let table = if sinc { Some(sinc_table()) } else { None };
        // gain glide: 40 ms one-pole
        let k = 1.0 - (-1.0 / (0.040 * rate as f32)).exp();
        for v in &mut self.voices {
            if !self.modes.positional {
                v.tgt = [v.gain_l, v.gain_r, 0.5 * (v.gain_l + v.gain_r)];
            }
            if v.fresh {
                v.cur = v.tgt;
                v.fresh = false;
            }
            let src = &v.data.samples[..];
            let step = v.data.rate as f64 / ratef;
            let n = src.len();
            let end = if sinc { n + SINC_HALF } else { n };
            for f in 0..frames {
                let i = v.pos as usize;
                if i >= end {
                    break;
                }
                let s = match table {
                    Some(t) => sinc_at(src, t, v.pos),
                    None if self.modes.interp == 0 => src[zoh_index(v.pos, v.data.rate).min(n - 1)],
                    None => {
                        let fr = (v.pos - i as f64) as f32;
                        let a = src[i];
                        let b = if i + 1 < n { src[i + 1] } else { 0.0 };
                        a + (b - a) * fr
                    }
                };
                for c in 0..3 {
                    v.cur[c] += (v.tgt[c] - v.cur[c]) * k;
                }
                out[f * 2] += s * v.cur[0];
                out[f * 2 + 1] += s * v.cur[1];
                if reverb {
                    self.send[f] += s * v.cur[2];
                }
                v.pos += step;
            }
        }
        let extra = if sinc { SINC_HALF } else { 0 };
        self.voices
            .retain(|v| (v.pos as usize) < v.data.samples.len() + extra);
        if reverb {
            self.reverb.mode = self.modes.reverb;
            self.reverb.process(&self.send[..frames], &mut out[..frames * 2], rate);
        } else if self.reverb.active {
            self.reverb.clear();
        }
        let m = self.master * self.modes.trim();
        for s in out.iter_mut() {
            *s *= m;
        }
    }

    /// Set the reverb's target room (per camera; a no-op when `cam` is already loaded).
    pub fn set_room(&mut self, cam: usize, room: Room) {
        self.room_cam = Some(cam);
        self.reverb.room = room;
    }

    pub fn room_cam(&self) -> Option<usize> {
        self.room_cam
    }

    pub fn room(&self) -> Room {
        self.reverb.room
    }
}

/// Gentle saturation, hard limit at ±1.
pub fn soft_clip(x: f32) -> f32 {
    if !x.is_finite() {
        0.0
    } else if x > 1.0 {
        1.0
    } else if x < -1.0 {
        -1.0
    } else {
        x - x * x * x * 0.1
    }
}

// ── band-limited interpolation ──

const SINC_TAPS: usize = 32;
/// Taps before the interpolation point minus one (offsets −15 … +16).
const SINC_HALF: usize = SINC_TAPS / 2;
const SINC_PHASES: usize = 1024;
const SINC_CUTOFF: f64 = 0.44;
const SINC_BETA: f64 = 6.0;

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let q = x * x / 4.0;
    for k in 1..40 {
        term *= q / (k * k) as f64;
        sum += term;
        if term < sum * 1e-16 {
            break;
        }
    }
    sum
}

/// `(SINC_PHASES + 1) × SINC_TAPS` kernel rows; row p is for fractional position p / PHASES,
/// tap k weights source sample `floor(pos) − 15 + k`. Each row sums to 1.
fn sinc_table() -> &'static [f32] {
    static TABLE: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = vec![0.0f32; (SINC_PHASES + 1) * SINC_TAPS];
        let i0b = bessel_i0(SINC_BETA);
        let half = SINC_HALF as f64;
        for p in 0..=SINC_PHASES {
            let frac = p as f64 / SINC_PHASES as f64;
            let row = &mut t[p * SINC_TAPS..(p + 1) * SINC_TAPS];
            let mut w = [0.0f64; SINC_TAPS];
            let mut sum = 0.0;
            for (k, wk) in w.iter_mut().enumerate() {
                let x = k as f64 - (half - 1.0) - frac;
                let r = x / half;
                let win = if r.abs() >= 1.0 { 0.0 } else { bessel_i0(SINC_BETA * (1.0 - r * r).sqrt()) / i0b };
                let a = 2.0 * SINC_CUTOFF * x;
                let s = if a.abs() < 1e-12 { 1.0 } else { (std::f64::consts::PI * a).sin() / (std::f64::consts::PI * a) };
                *wk = 2.0 * SINC_CUTOFF * s * win;
                sum += *wk;
            }
            for (r, wk) in row.iter_mut().zip(w.iter()) {
                *r = (*wk / sum) as f32;
            }
        }
        t
    })
}

#[inline]
fn sinc_at(src: &[f32], table: &[f32], pos: f64) -> f32 {
    let i = pos as usize;
    let ph = ((pos - i as f64) * SINC_PHASES as f64 + 0.5) as usize;
    let row = &table[ph * SINC_TAPS..(ph + 1) * SINC_TAPS];
    let start = i as isize - (SINC_HALF as isize - 1);
    if start >= 0 && start as usize + SINC_TAPS <= src.len() {
        let s = &src[start as usize..start as usize + SINC_TAPS];
        let mut acc = [0.0f32; 4];
        for (a, b) in s.chunks_exact(4).zip(row.chunks_exact(4)) {
            acc[0] += a[0] * b[0];
            acc[1] += a[1] * b[1];
            acc[2] += a[2] * b[2];
            acc[3] += a[3] * b[3];
        }
        (acc[0] + acc[1]) + (acc[2] + acc[3])
    } else {
        let mut acc = 0.0;
        for (k, &w) in row.iter().enumerate() {
            let j = start + k as isize;
            if j >= 0 && (j as usize) < src.len() {
                acc += src[j as usize] * w;
            }
        }
        acc
    }
}

// ── positional model ──

/// Maximum pan (of ±1): keeps a little of every sound in both ears.
pub const PAN_WIDTH: f32 = 0.75;
/// Lowest distance/visibility attenuation, so far-away sounds stay audible.
pub const ATT_FLOOR: f32 = 0.1;
/// Multipliers for an emitter that is drawn but off screen / not drawn in this view.
pub const OFFSCREEN: f32 = 0.7;
pub const OTHER_AREA: f32 = 0.4;

/// Per-channel gain of a centred sound. The original balance law (1 − p, 1) loses power off
/// centre; equal power at 0.9 matches its average loudness over typical pans (|p| ≈ 0.3).
pub const PAN_CENTRE: f32 = 0.9;

/// Equal-power gains for `pan` −1 … 1, normalised so the centre is (PAN_CENTRE, PAN_CENTRE).
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let th = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    let (s, c) = th.sin_cos();
    let k = PAN_CENTRE * std::f32::consts::SQRT_2;
    (k * c, k * s)
}

/// Distance attenuation: 1 up to `1.25·reference`, then inverse distance, never below the floor.
pub fn distance_gain(d: f32, reference: f32) -> f32 {
    let plateau = 1.25 * reference.max(1.0);
    if d <= plateau {
        1.0
    } else {
        (plateau / d).max(ATT_FLOOR)
    }
}

/// Camera-space emitter position → (gain, pan, reverb send) for a cue of unit volume.
/// `visibility` is 1 (visible), [`OFFSCREEN`] or [`OTHER_AREA`].
pub fn spatialize(c: V3, reference: f32, visibility: f32) -> (f32, f32, f32) {
    let d = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
    let g = (distance_gain(d, reference) * visibility).max(ATT_FLOOR);
    let h = (c[0] * c[0] + c[2] * c[2]).sqrt();
    let pan = if h < 1.0 { 0.0 } else { (c[0] / h).clamp(-1.0, 1.0) * PAN_WIDTH };
    // distant / hidden sounds keep relatively more reverb
    (g, pan, g.sqrt())
}

impl crate::game::Game {
    /// Per mix block: pass the enhancement settings to the mixer, update positional targets
    /// from the active camera and the reverb room from the current view. Reads game state only
    /// (no RNG, no gameplay writes; the view LRU may be touched).
    pub(crate) fn update_audio(&mut self) {
        let e = self.enhance;
        let modes = Modes {
            interp: e.sample_interpolation,
            positional: e.positional_audio != 0,
            reverb: e.reverb,
        };
        self.mixer.modes = modes;
        if modes.original() {
            return;
        }
        if modes.positional {
            let view = self.view;
            let reference = self
                .things
                .get(self.hero_idx)
                .and_then(|t| t.as_ref())
                .map_or(4000.0, |h| crate::math::len(view.to_cam(h.actor.pos)))
                .clamp(1500.0, 12000.0);
            let things = &self.things;
            for v in self.mixer.voices.iter_mut() {
                let Some(em) = v.emitter.as_mut() else {
                    // no emitter (UI / global cue): centred at its full volume
                    let g = v.gain_l.max(v.gain_r);
                    v.tgt = [g, g, g];
                    continue;
                };
                let mut vis = OTHER_AREA;
                if let Some(t) = things.get(em.thing).and_then(|t| t.as_ref()) {
                    use crate::thing::tflag;
                    let drawn = t.in_world() && t.flags & (tflag::DRAWN | tflag::BACKGROUND) != 0;
                    em.pos = if drawn {
                        t.actor
                            .skel
                            .by_id
                            .get(&em.part)
                            .and_then(|&p| t.actor.parts.get(p))
                            .map_or(t.actor.pos, |p| p.centre)
                    } else {
                        t.actor.pos
                    };
                    if drawn {
                        vis = match view.project(em.pos) {
                            Some(p) if (-40.0..360.0).contains(&p[0]) && (-40.0..240.0).contains(&p[1]) => 1.0,
                            _ => OFFSCREEN,
                        };
                    }
                }
                let (g, pan, send) = spatialize(view.to_cam(em.pos), reference, vis);
                let (l, r) = pan_gains(pan);
                let f = em.full_gain;
                v.tgt = [f * g * l, f * g * r, f * send];
            }
        }
        if modes.reverb != 0 && self.cam != 0 && self.mixer.room_cam != Some(self.cam) {
            let cam = self.cam;
            if let Some(v) = self.assets.view(cam) {
                let room = room_from_depth(&v.depth);
                self.mixer.set_room(cam, room);
            }
        }
    }
}

// ── room estimate ──

/// Acoustic estimate of a view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    /// 0 = enclosed … 1 = open air.
    pub outdoor: f32,
    /// 0 = small (≈1.5 m to the far walls) … 1 = large (≥15 m).
    pub size: f32,
}

impl Default for Room {
    fn default() -> Self {
        Room { outdoor: 0.0, size: 0.4 }
    }
}

/// Depth value of sky / "infinitely far" background pixels in the view depth planes.
pub const SKY_DEPTH: u16 = 32000;

/// Room heuristic from the pre-rendered view's depth plane (camera-space z, world units ≈ mm):
/// * `outdoor` = smoothstep of the sky fraction (pixels at the depth ceiling 32764) between 3 %
///   and 25 %, raised towards 0.6 when the median non-sky depth exceeds 10 000 (vast spaces seen
///   from above without sky);
/// * `size` = log-scale position of the 90th-percentile non-sky depth between 1 500 and 15 000.
///
/// Deterministic, computed once per camera (cached in the mixer). A 256-bin histogram keeps it
/// allocation-free.
pub fn room_from_depth(depth: &[u16]) -> Room {
    let mut hist = [0u32; 256];
    let mut sky = 0u32;
    for &d in depth {
        if d >= SKY_DEPTH {
            sky += 1;
        } else {
            hist[(d >> 7) as usize] += 1;
        }
    }
    let total = depth.len().max(1) as f32;
    let solid: u32 = hist.iter().sum();
    let pct = |q: f32| -> f32 {
        if solid == 0 {
            return SKY_DEPTH as f32;
        }
        let want = (solid as f32 * q) as u32;
        let mut acc = 0;
        for (b, &c) in hist.iter().enumerate() {
            acc += c;
            if acc > want {
                return (b as f32 + 0.5) * 128.0;
            }
        }
        SKY_DEPTH as f32
    };
    let smooth = |x: f32| {
        let x = x.clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    let sky_frac = sky as f32 / total;
    let d50 = pct(0.5);
    let d90 = pct(0.9);
    let outdoor = smooth((sky_frac - 0.03) / 0.22).max(0.6 * smooth((d50 - 10000.0) / 6000.0));
    let size = ((d90 / 1500.0).ln() / 10f32.ln()).clamp(0.0, 1.0);
    Room { outdoor, size }
}

/// Reverb parameters (RT60 s, damping corner Hz, wet/dry energy ratio dB) for `room` at setting
/// `mode` (1, 2).
pub fn room_params(room: Room, mode: i32) -> (f32, f32, f32) {
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let o = room.outdoor.clamp(0.0, 1.0);
    let s = room.size.clamp(0.0, 1.0);
    let rt = lerp(lerp(0.45, 1.7, s), 0.35, o);
    let damp = lerp(lerp(7000.0, 4500.0, s), 3500.0, o);
    // wetter for big halls, little for open air
    // (the short, dark open-air tail measures ≈ 1.5 dB below its nominal value: ≈ −17 dB)
    let wet_db = lerp(lerp(-11.0, -8.0, s), -15.5, o);
    if mode >= 2 {
        (rt, damp, wet_db)
    } else {
        (rt * 0.7, damp, wet_db - 6.0)
    }
}

// ── reverb ──

const LINES: usize = 8;
/// Wet/dry energy ratio of the network at output gain 1 (measured, ≈ independent of RT60 and
/// damping in the used range; `reverb_wet_levels` checks it).
const WET_CAL_DB: f32 = -6.7;
const LINE_MS: [f32; LINES] = [31.3, 37.9, 41.9, 47.3, 53.9, 59.3, 67.1, 73.7];
const AP_MS: [f32; 4] = [4.3, 3.1, 11.3, 7.9];
const AP_G: f32 = 0.62;
/// Level of the diffused early part relative to the network output.
const EARLY: f32 = 0.3;
const PREDELAY_MS: f32 = 11.0;
const IN_SIGN: [f32; LINES] = [1.0, 1.0, -1.0, -1.0, 1.0, -1.0, 1.0, -1.0];
const L_SIGN: [f32; LINES] = [1.0, 0.0, -1.0, 0.0, 1.0, 0.0, -1.0, 0.0];
const R_SIGN: [f32; LINES] = [0.0, 1.0, 0.0, -1.0, 0.0, 1.0, 0.0, -1.0];

#[derive(Default)]
struct Delay {
    buf: Vec<f32>,
    idx: usize,
}

impl Delay {
    fn new(len: usize) -> Delay {
        Delay { buf: vec![0.0; len.max(1)], idx: 0 }
    }
    #[inline]
    fn read(&self) -> f32 {
        self.buf[self.idx]
    }
    #[inline]
    fn write(&mut self, x: f32) {
        self.buf[self.idx] = x;
        self.idx += 1;
        if self.idx == self.buf.len() {
            self.idx = 0;
        }
    }
}

fn is_prime(n: usize) -> bool {
    n >= 2 && (2..).take_while(|d| d * d <= n).all(|d| n % d != 0)
}

fn prime_len(ms: f32, rate: u32) -> usize {
    let mut n = (ms * rate as f32 / 1000.0).round().max(2.0) as usize;
    while !is_prime(n) {
        n += 1;
    }
    n
}

#[derive(Default)]
struct Reverb {
    rate: u32,
    pre: Delay,
    ap: [Delay; 4],
    lines: [Delay; LINES],
    lp: [f32; LINES],
    /// Smoothed / target parameters: per-line feedback gains, damping coefficient, wet gain,
    /// dry gain (keeps the total level when the wet part is added).
    cur: [f32; LINES + 3],
    tgt: [f32; LINES + 3],
    room: Room,
    mode: i32,
    active: bool,
    started: bool,
}

impl Reverb {
    fn init(&mut self, rate: u32) {
        self.rate = rate;
        self.pre = Delay::new(prime_len(PREDELAY_MS, rate));
        for (d, &ms) in self.ap.iter_mut().zip(AP_MS.iter()) {
            *d = Delay::new(prime_len(ms, rate));
        }
        for (d, &ms) in self.lines.iter_mut().zip(LINE_MS.iter()) {
            *d = Delay::new(prime_len(ms, rate));
        }
        self.lp = [0.0; LINES];
        self.started = false;
    }

    fn clear(&mut self) {
        self.pre.buf.fill(0.0);
        for d in self.ap.iter_mut().chain(self.lines.iter_mut()) {
            d.buf.fill(0.0);
        }
        self.lp = [0.0; LINES];
        self.active = false;
        self.started = false;
    }

    fn targets(&mut self) {
        let (rt, damp_hz, wet_db) = room_params(self.room, self.mode);
        let fs = self.rate as f32;
        for i in 0..LINES {
            let n = self.lines[i].buf.len() as f32;
            self.tgt[i] = 10f32.powf(-3.0 * n / (rt * fs));
        }
        self.tgt[LINES] = 1.0 - (-std::f32::consts::TAU * damp_hz / fs).exp();
        self.tgt[LINES + 1] = 10f32.powf((wet_db - WET_CAL_DB) / 20.0);
        // the early tail adds partly coherently to the dry sound: compensate for twice its energy
        self.tgt[LINES + 2] = 1.0 / (1.0 + 2.0 * 10f32.powf(wet_db / 10.0)).sqrt();
    }

    /// Add the reverb of the mono `send` into the stereo `out`.
    fn process(&mut self, send: &[f32], out: &mut [f32], rate: u32) {
        if self.rate != rate || self.lines[0].buf.is_empty() {
            self.init(rate);
        }
        self.active = true;
        self.targets();
        if !self.started {
            self.cur = self.tgt;
            self.started = true;
        }
        // parameter glide ≈ 250 ms
        let k = 1.0 - (-1.0 / (0.25 * rate as f32)).exp();
        let h = 1.0 / (LINES as f32).sqrt();
        for (f, &x) in send.iter().enumerate() {
            for (c, t) in self.cur.iter_mut().zip(self.tgt.iter()) {
                *c += (t - *c) * k;
            }
            let mut d = self.pre.read();
            self.pre.write(x);
            // early part: the outputs of diffusers 2 and 4 go straight to L / R, filling the gap
            // before the first line returns (≈ 42 ms)
            let mut early = [0.0f32; 2];
            for (k, ap) in self.ap.iter_mut().enumerate() {
                let z = ap.read();
                let v = d + AP_G * z;
                ap.write(v);
                d = z - AP_G * v;
                if k % 2 == 1 {
                    early[k / 2] = d;
                }
            }
            let damp = self.cur[LINES];
            let mut y = [0.0f32; LINES];
            for i in 0..LINES {
                self.lp[i] += damp * (self.lines[i].read() - self.lp[i]);
                y[i] = self.lp[i];
            }
            let (mut l, mut r) = (0.0, 0.0);
            for i in 0..LINES {
                l += L_SIGN[i] * y[i];
                r += R_SIGN[i] * y[i];
            }
            // fast Walsh–Hadamard transform (orthogonal after scaling by 1/√8)
            let mut len = 1;
            while len < LINES {
                let mut i = 0;
                while i < LINES {
                    for j in i..i + len {
                        let (a, b) = (y[j], y[j + len]);
                        y[j] = a + b;
                        y[j + len] = a - b;
                    }
                    i += len * 2;
                }
                len *= 2;
            }
            for i in 0..LINES {
                self.lines[i].write(y[i] * h * self.cur[i] + d * IN_SIGN[i] * 0.5);
            }
            let (wet, dry) = (self.cur[LINES + 1], self.cur[LINES + 2]);
            out[f * 2] = out[f * 2] * dry + (l * 0.5 + early[0] * EARLY) * wet;
            out[f * 2 + 1] = out[f * 2 + 1] * dry + (r * 0.5 + early[1] * EARLY) * wet;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound(rate: u32, samples: Vec<f32>) -> Rc<SoundData> {
        Rc::new(SoundData { rate, samples, volume: 100 })
    }

    #[test]
    fn resamples_and_finishes() {
        let mut m = Mixer::new();
        m.play(sound(11025, vec![0.5; 11025]), 1.0, 0.0);
        let mut out = vec![0.0; 8192 * 2];
        m.mix(&mut out, 44100);
        assert!(out[0] > 0.1 && out[1] > 0.1);
        // one second of source = 44100 output frames; after 6 blocks of 8192 it is done
        for _ in 0..5 {
            m.mix(&mut out, 44100);
        }
        assert_eq!(m.active(), 0);
        m.mix(&mut out, 48000);
        assert!(out.iter().all(|&s| s == 0.0));
        // odd lengths are fine
        let mut odd = vec![0.0; 7];
        m.mix(&mut odd, 44100);
    }

    #[test]
    fn pan_law_symmetric_equal_power() {
        let (l0, r0) = pan_gains(0.0);
        assert!((l0 - PAN_CENTRE).abs() < 1e-6 && (r0 - PAN_CENTRE).abs() < 1e-6);
        let p2 = 2.0 * PAN_CENTRE * PAN_CENTRE;
        for i in 0..=20 {
            let p = i as f32 / 20.0;
            let (l, r) = pan_gains(p);
            let (l2, r2) = pan_gains(-p);
            assert!((l - r2).abs() < 1e-6 && (r - l2).abs() < 1e-6, "mirror at {p}");
            assert!((l * l + r * r - p2).abs() < 1e-5, "constant power at {p}");
            assert!(r >= l);
        }
        // camera-space mirror → mirrored pan
        let (g1, p1, _) = spatialize([1500.0, 0.0, 4000.0], 4000.0, 1.0);
        let (g2, p2, _) = spatialize([-1500.0, 0.0, 4000.0], 4000.0, 1.0);
        assert_eq!(g1, g2);
        assert!((p1 + p2).abs() < 1e-6 && p1 > 0.2);
        assert!(spatialize([1e6, 0.0, 1.0], 4000.0, 1.0).1 <= PAN_WIDTH);
    }

    #[test]
    fn attenuation_monotonic() {
        let mut last = f32::INFINITY;
        for i in 0..400 {
            let d = i as f32 * 100.0;
            let g = distance_gain(d, 4000.0);
            assert!(g <= last && g >= ATT_FLOOR && g <= 1.0);
            last = g;
        }
        assert_eq!(distance_gain(4500.0, 4000.0), 1.0);
        assert!(distance_gain(20000.0, 4000.0) < 0.3);
        assert_eq!(distance_gain(1e9, 4000.0), ATT_FLOOR);
        // other areas are quieter than visible ones at the same place, but still audible
        let a = spatialize([0.0, 0.0, 8000.0], 4000.0, 1.0).0;
        let b = spatialize([0.0, 0.0, 8000.0], 4000.0, OTHER_AREA).0;
        assert!(b < a && b >= ATT_FLOOR);
    }

    /// Positional gains glide: a target jump (camera cut) produces no step in the output.
    #[test]
    fn positional_glide_no_click() {
        let mut m = Mixer::new();
        m.modes = Modes { interp: 1, positional: true, reverb: 0 };
        m.play_from(sound(22050, vec![0.5; 44100]), 1.0, 0.0, None);
        let mut out = vec![0.0; 256 * 2];
        m.mix_unclipped(&mut out, 48000);
        let before = out[out.len() - 2];
        m.voices[0].tgt = [0.0, 1.4, 0.5];
        m.mix_unclipped(&mut out, 48000);
        assert!((out[0] - before).abs() < 0.01, "{} vs {}", out[0], before);
        assert!(out[out.len() - 2] < before);
    }

    fn reverb_ir(room: Room, mode: i32, rate: u32, secs: f32) -> Vec<f32> {
        let mut r = Reverb { room, mode, ..Default::default() };
        let n = (secs * rate as f32) as usize;
        let mut send = vec![0.0f32; n];
        send[0] = 1.0;
        let mut out = vec![0.0f32; n * 2];
        r.process(&send, &mut out, rate);
        out
    }

    #[test]
    fn reverb_tail_decays_and_is_bounded() {
        let rate = 48000;
        for &(room, mode) in &[
            (Room { outdoor: 0.0, size: 1.0 }, 2),
            (Room { outdoor: 0.0, size: 0.0 }, 2),
            (Room { outdoor: 1.0, size: 0.5 }, 1),
        ] {
            let ir = reverb_ir(room, mode, rate, 4.0);
            assert!(ir.iter().all(|x| x.is_finite() && x.abs() < 1.0));
            let energy = |a: f32, b: f32| -> f32 {
                let (i, j) = ((a * rate as f32) as usize * 2, (b * rate as f32) as usize * 2);
                ir[i..j].iter().map(|x| x * x).sum()
            };
            let (rt, _, _) = room_params(room, mode);
            let early = energy(0.0, 0.25);
            let late = energy(rt, rt + 0.25);
            assert!(early > 0.0);
            // −60 dB at RT60 (allow the diffuser build-up: at least −40 dB)
            assert!(late < early * 1e-4, "{room:?}: early {early} late {late}");
            assert!(energy(3.5, 4.0) < early * 1e-6);
            // both channels carry the tail, decorrelated
            let (mut l2, mut r2, mut lr) = (0.0f64, 0.0f64, 0.0f64);
            for f in 0..(rate as usize) {
                let (l, r) = (ir[f * 2] as f64, ir[f * 2 + 1] as f64);
                l2 += l * l;
                r2 += r * r;
                lr += l * r;
            }
            assert!(l2 > 0.0 && r2 > 0.0 && (lr / (l2 * r2).sqrt()).abs() < 0.3);
        }
        // a sustained full-scale input stays bounded
        let mut r = Reverb { room: Room { outdoor: 0.0, size: 1.0 }, mode: 2, ..Default::default() };
        let send = vec![1.0f32; 48000 * 3];
        let mut out = vec![0.0f32; send.len() * 2];
        r.process(&send, &mut out, 48000);
        assert!(out.iter().all(|x| x.abs() < 4.0));
    }

    fn band_energy(x: &[f32], rate: f32, lo: f32, hi: f32) -> f64 {
        // direct DFT on a Hann-windowed 4096-sample slice, coarse bins
        let n = 4096.min(x.len());
        let x = &x[..n];
        let mut e = 0.0f64;
        let mut k = (lo / rate * n as f32) as usize;
        let k_hi = ((hi / rate * n as f32) as usize).min(n / 2);
        while k < k_hi {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, &v) in x.iter().enumerate() {
                let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos();
                let a = std::f64::consts::TAU * (k * i) as f64 / n as f64;
                re += v as f64 * w * a.cos();
                im -= v as f64 * w * a.sin();
            }
            e += re * re + im * im;
            k += 1;
        }
        e
    }

    #[test]
    fn interpolation_reduces_images() {
        // 8-bit 1.5 kHz + 3.7 kHz tone at 11025 Hz → 48 kHz; images sit above 5.5 kHz
        let rate = 11025;
        let src: Vec<f32> = (0..11025)
            .map(|i| {
                let t = i as f32 / rate as f32;
                let s = 0.45 * (std::f32::consts::TAU * 1500.0 * t).sin() + 0.35 * (std::f32::consts::TAU * 3700.0 * t).sin();
                (s * 127.0).round() / 128.0
            })
            .collect();
        let mut res = Vec::new();
        for interp in 0..=2 {
            let mut m = Mixer::new();
            m.modes = Modes { interp, positional: false, reverb: 0 };
            m.play(sound(rate, src.clone()), 1.0, 0.0);
            let mut out = vec![0.0; 8192 * 2];
            m.mix_unclipped(&mut out, 48000);
            let mono: Vec<f32> = out.chunks(2).skip(1000).map(|c| c[0]).collect();
            let inband = band_energy(&mono, 48000.0, 1000.0, 4500.0);
            let images = band_energy(&mono, 48000.0, 6000.0, 24000.0);
            res.push((inband, images));
        }
        let ratio = |(a, b): (f64, f64)| b / a;
        println!(
            "image/in-band energy: nearest {:.2} dB, linear {:.2} dB, sinc {:.2} dB",
            10.0 * ratio(res[0]).log10(),
            10.0 * ratio(res[1]).log10(),
            10.0 * ratio(res[2]).log10()
        );
        assert!(ratio(res[1]) < ratio(res[0]) * 0.5, "linear vs nearest");
        assert!(ratio(res[2]) < ratio(res[1]) * 0.02, "sinc: {:?} vs linear {:?}", res[2], res[1]);
        // passband kept (no dulling): in-band energy within 1.5 dB of linear's
        assert!(res[2].0 > res[1].0 * 0.7 && res[2].0 < res[1].0 * 1.4);
    }

    #[test]
    fn sinc_rows_normalised_and_dc_exact() {
        let t = sinc_table();
        for p in [0, 1, 511, 1023, 1024] {
            let s: f32 = t[p * SINC_TAPS..(p + 1) * SINC_TAPS].iter().sum();
            assert!((s - 1.0).abs() < 1e-5);
        }
        let src = vec![0.25f32; 200];
        assert!((sinc_at(&src, t, 100.37) - 0.25).abs() < 1e-5);
        // a band-limited signal is reproduced between the samples
        let f = |x: f64| ((x * 0.31).sin() * 0.5 + (x * 1.1).cos() * 0.3) as f32;
        let src: Vec<f32> = (0..200).map(|i| f(i as f64)).collect();
        for i in 0..300 {
            let x = 40.0 + i as f64 * 0.37;
            assert!((sinc_at(&src, t, x) - f(x)).abs() < 2e-3, "{x}");
        }
    }

    /// Wet/dry energy ratio of the reverb (dB, per channel), for tuning; see `wet_ratio_db`.
    #[test]
    fn reverb_wet_levels() {
        for &(o, sz) in &[(0.0, 0.0), (0.0, 0.6), (0.0, 1.0), (0.4, 0.6), (1.0, 0.7)] {
            let room = Room { outdoor: o, size: sz };
            let r1 = wet_ratio_db(room, 1);
            let r2 = wet_ratio_db(room, 2);
            println!("room {o} {sz}: light {r1:.1} dB, full {r2:.1} dB");
            assert!(r1 < r2 && r2 < -4.0 && r1 > -30.0);
            for (m, r) in [(1, r1), (2, r2)] {
                let want = room_params(room, m).2;
                let tol = if o == 0.0 { 1.5 } else { 3.5 };
                assert!((r - want).abs() < tol, "mode {m}: {r} vs {want}");
            }
        }
    }

    fn wet_ratio_db(room: Room, mode: i32) -> f32 {
        let ir = reverb_ir(room, mode, 48000, 4.0);
        let e: f32 = ir.iter().map(|x| x * x).sum::<f32>() / 2.0;
        10.0 * e.log10()
    }

    #[test]
    fn original_stepping_on_22050_grid() {
        // 22050 Hz samples step once per mix frame; 11000 Hz ones repeat on the 22050 grid
        for p in [0.0, 0.99, 1.0, 7.5, 1000.2] {
            assert_eq!(zoh_index(p, 22050), p as usize);
        }
        let idx: Vec<usize> = (0..12).map(|m| zoh_index(m as f64 * 11000.0 / 22050.0 + 1e-9, 11000)).collect();
        assert_eq!(idx, vec![0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5]);
        // held between mix frames at 48 kHz output
        let mut m = Mixer::new();
        m.play(sound(11000, (0..100).map(|i| i as f32 / 100.0).collect()), 1.0, 0.0);
        let mut out = vec![0.0; 64];
        m.mix_unclipped(&mut out, 48000);
        let l: Vec<f32> = out.chunks(2).map(|c| c[0]).collect();
        assert!(l.windows(2).all(|w| w[1] >= w[0]));
        assert!(l.iter().all(|&x| ((x / 0.6) * 100.0 - ((x / 0.6) * 100.0).round()).abs() < 1e-3));
    }

    #[test]
    fn room_heuristic() {
        let mut d = vec![2000u16; crate::PIXELS];
        let small = room_from_depth(&d);
        assert_eq!(small.outdoor, 0.0);
        for x in d.iter_mut().take(crate::PIXELS / 3) {
            *x = 32764;
        }
        let open = room_from_depth(&d);
        assert!(open.outdoor > 0.9);
        let big = room_from_depth(&vec![14000u16; crate::PIXELS]);
        assert!(big.size > small.size && big.size > 0.9);
    }
}

impl crate::game::Game {
    /// Debug: the camera and room estimate loaded into the reverb (None before reverb ran).
    pub fn audio_room(&self) -> Option<(usize, Room)> {
        self.mixer.room_cam().map(|c| (c, self.mixer.room()))
    }

    /// Debug: number of playing effect voices.
    pub fn audio_voices(&self) -> usize {
        self.mixer.active()
    }
}
