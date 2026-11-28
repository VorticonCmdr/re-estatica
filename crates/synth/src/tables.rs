//! Band-limited wavetables (one mip level per octave), built once per process by inverse FFT.
use std::f64::consts::PI;
use std::sync::OnceLock;

pub const TBL_BITS: u32 = 11;
/// Samples per table cycle (each level stores one guard sample more for interpolation).
pub const TBL: usize = 1 << TBL_BITS;
/// Mip levels: level `k` holds harmonics `1..=min(1023, 1024 >> k)`.
pub const LEVELS: usize = 11;

/// Single-cycle waveforms. Everything is built from harmonic series, so nothing aliases as long
/// as the right level is picked for the playback increment ([`level_for`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wave {
    Sine,
    Tri,
    Saw,
    Square,
    /// 25 % pulse.
    Pulse,
    /// Drawbar organ (8' 4' 2⅔' 2' 1⅗' …).
    Organ,
    /// Principal pipe with mixture.
    Pipe,
    /// Double-reed spectrum peaking at harmonics 3–4.
    Reed,
    /// Clarinet-like: odd harmonics, faint even ones.
    Hollow,
    /// 1/h² rolloff — mellow, flute/pad base.
    Soft,
    /// 1/h^0.75 — nasal, harpsichord / sitar / plucks.
    Bright,
}
pub const WAVES: usize = 11;
const ALL: [Wave; WAVES] = [
    Wave::Sine,
    Wave::Tri,
    Wave::Saw,
    Wave::Square,
    Wave::Pulse,
    Wave::Organ,
    Wave::Pipe,
    Wave::Reed,
    Wave::Hollow,
    Wave::Soft,
    Wave::Bright,
];

pub struct Tables {
    data: Vec<f32>,
}

impl Tables {
    #[inline]
    pub fn level(&self, w: Wave, lvl: usize) -> &[f32] {
        let i = (w as usize * LEVELS + lvl.min(LEVELS - 1)) * (TBL + 1);
        &self.data[i..i + TBL + 1]
    }
    /// Full-band sine (used by FM operators and LFO-free tones).
    #[inline]
    pub fn sine(&self) -> &[f32] {
        self.level(Wave::Sine, 0)
    }
}

/// Shared tables (≈ 1 MB), built lazily on first use (~ a few ms).
pub fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(build)
}

/// Mip level for a phase increment (cycles per sample): highest harmonic stays below 0.48·fs.
#[inline]
pub fn level_for(inc: f32) -> usize {
    let maxh = 0.48 / inc.max(1e-9);
    let mut k = 0;
    while k < LEVELS - 1 && (1024usize >> k) as f32 > maxh {
        k += 1;
    }
    k
}

/// Linear-interpolated table read; `phase` in [0, 1).
#[inline(always)]
pub fn read(t: &[f32], phase: f32) -> f32 {
    let x = phase * TBL as f32;
    let i = x as usize & (TBL - 1);
    let f = x - x.floor();
    let a = t[i];
    a + (t[i + 1] - a) * f
}

/// (sine amplitude, cosine amplitude) of harmonic `h ≥ 1`.
fn coef(w: Wave, h: usize) -> (f64, f64) {
    let hf = h as f64;
    let odd = h % 2 == 1;
    match w {
        Wave::Sine => (if h == 1 { 1.0 } else { 0.0 }, 0.0),
        Wave::Tri => {
            if odd {
                let s = if (h / 2).is_multiple_of(2) { 1.0 } else { -1.0 };
                (s / (hf * hf), 0.0)
            } else {
                (0.0, 0.0)
            }
        }
        Wave::Saw => (1.0 / hf, 0.0),
        Wave::Square => (if odd { 1.0 / hf } else { 0.0 }, 0.0),
        Wave::Pulse => (0.0, (PI * hf * 0.25).sin() / hf),
        Wave::Organ => (
            match h {
                1 => 1.0,
                2 => 0.75,
                3 => 0.5,
                4 => 0.5,
                5 => 0.12,
                6 => 0.3,
                8 => 0.25,
                10 => 0.08,
                12 => 0.1,
                16 => 0.06,
                _ => 0.0,
            },
            0.0,
        ),
        Wave::Pipe => (
            match h {
                1 => 1.0,
                2 => 0.6,
                3 => 0.42,
                4 => 0.4,
                5 => 0.16,
                6 => 0.26,
                8 => 0.2,
                12 => 0.12,
                16 => 0.08,
                _ => 0.06 / hf,
            },
            0.0,
        ),
        Wave::Reed => {
            const PK: [f64; 8] = [0.45, 0.75, 1.0, 0.9, 0.62, 0.45, 0.32, 0.24];
            (if h <= 8 { PK[h - 1] } else { 1.9 / hf }, 0.0)
        }
        Wave::Hollow => (if odd { 1.0 / hf } else { 0.07 / hf }, 0.0),
        Wave::Soft => (1.0 / (hf * hf), 0.0),
        Wave::Bright => (1.0 / hf.powf(0.75), 0.0),
    }
}

fn fft_inverse(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = 2.0 * PI / len as f64;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0, 0.0);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let ncr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = ncr;
            }
        }
        len <<= 1;
    }
}

fn build() -> Tables {
    let mut data = vec![0f32; WAVES * LEVELS * (TBL + 1)];
    let mut re = vec![0f64; TBL];
    let mut im = vec![0f64; TBL];
    for &w in &ALL {
        let mut norm = 1.0;
        for lvl in 0..LEVELS {
            let hmax = (1024usize >> lvl).min(TBL / 2 - 1);
            re.iter_mut().for_each(|x| *x = 0.0);
            im.iter_mut().for_each(|x| *x = 0.0);
            for h in 1..=hmax {
                let (s, c) = coef(w, h);
                // Im((s + i c)·e^{iθ}) = s·sinθ + c·cosθ
                re[h] = s;
                im[h] = c;
            }
            fft_inverse(&mut re, &mut im);
            if lvl == 0 {
                let peak = im.iter().fold(0f64, |m, v| m.max(v.abs()));
                norm = if peak > 0.0 { 1.0 / peak } else { 1.0 };
            }
            let base = (w as usize * LEVELS + lvl) * (TBL + 1);
            for i in 0..TBL {
                data[base + i] = (im[i] * norm) as f32;
            }
            data[base + TBL] = data[base];
        }
    }
    Tables { data }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sine_and_levels() {
        let t = tables();
        let s = t.sine();
        assert!((s[TBL / 4] - 1.0).abs() < 1e-5);
        assert!(s[0].abs() < 1e-6);
        assert_eq!(level_for(440.0 / 48000.0), 5); // 32 harmonics · 440 Hz < 0.48 · 48 kHz
        assert_eq!(level_for(20.0 / 48000.0), 0);
        assert_eq!(level_for(0.4), LEVELS - 1);
        for w in ALL {
            for l in 0..LEVELS {
                let tb = t.level(w, l);
                assert!(
                    tb.iter().all(|x| x.is_finite() && x.abs() <= 1.3),
                    "{w:?} {l}"
                );
            }
        }
    }

    /// Power not on the harmonics of `f` (dB re total) for a table oscillator at `f` Hz, 48 kHz.
    fn inharmonic_db(w: Wave, f: f64) -> f64 {
        let sr = 48000.0;
        let n = 48000usize; // 1 s: integer cycles for integer f, harmonics fall on exact bins
        let t = tables().level(w, level_for((f / sr) as f32));
        // f64 phase isolates table + interpolation quality from the (inaudible, ppm-level)
        // pitch drift of the voices' f32 accumulators, which would smear harmonic bins
        let x: Vec<f64> = (0..n)
            .map(|i| read(t, (i as f64 * f / sr).fract() as f32) as f64)
            .collect();
        let total: f64 = x.iter().map(|v| v * v).sum::<f64>() / n as f64;
        let mut harm = 0.0;
        let mut h = 1.0;
        while h * f < sr / 2.0 {
            // Goertzel at bin h·f
            let w0 = 2.0 * PI * h * f / sr;
            let c = 2.0 * w0.cos();
            let (mut s1, mut s2) = (0.0, 0.0);
            for &v in &x {
                let s0 = v + c * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            let p = s1 * s1 + s2 * s2 - c * s1 * s2; // |X|²
            let amp = 2.0 * p.sqrt() / n as f64;
            harm += amp * amp / 2.0;
            h += 1.0;
        }
        10.0 * ((total - harm).max(1e-30) / total).log10()
    }

    #[test]
    fn no_aliasing() {
        // a naive (non-band-limited) sawtooth measures −26 / −15 / −11 / −9 dB at these pitches
        for w in [Wave::Saw, Wave::Square, Wave::Pulse, Wave::Bright] {
            for f in [110.0, 1234.0, 3100.0, 5555.0] {
                let r = inharmonic_db(w, f);
                assert!(r < -60.0, "{w:?} at {f} Hz: inharmonic power {r:.1} dB");
            }
        }
    }
}
