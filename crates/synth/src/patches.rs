//! Instrument definitions: 128 General MIDI programs (tuned towards the GS / SCC-1 sounds the
//! score was written for) and the GS drum kits (Standard, Orchestra).
use crate::tables::Wave;
use std::sync::OnceLock;

/// Envelope: linear attack `a` (s), then exponential decay towards `s` with `d` = time (s) to
/// fall 60 dB, release likewise `r` (s to −60 dB).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Adsr {
    pub a: f32,
    pub d: f32,
    pub s: f32,
    pub r: f32,
}
pub const fn adsr(a: f32, d: f32, s: f32, r: f32) -> Adsr {
    Adsr { a, d, s, r }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OscKind {
    Wave(Wave),
    /// Two-operator FM: sine carrier, sine modulator at `ratio`·f; modulation index starts at
    /// `index` and decays exponentially (60 dB in `decay` s) towards `index · floor`.
    Fm {
        ratio: f32,
        index: f32,
        decay: f32,
        floor: f32,
    },
    /// White noise (shaped by the voice filter).
    Noise,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Osc {
    pub kind: OscKind,
    /// Transposition in semitones.
    pub semi: f32,
    /// Detune in cents.
    pub cents: f32,
    pub level: f32,
    /// Use the secondary amplitude envelope (layering a percussive attack over a pad, etc.).
    pub env2: bool,
}

/// Fixed vocal-tract formant set applied per MIDI channel (pitch independent).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Formant {
    None,
    Ah,
    Oo,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patch {
    pub osc: [Osc; 4],
    pub n: usize,
    pub amp: Adsr,
    pub amp2: Adsr,
    /// Low-pass cutoff (Hz) at key 60, velocity 96.
    pub cut: f32,
    /// Key tracking of the cutoff (1 = follows pitch).
    pub kt: f32,
    /// Octaves of cutoff per 64 velocity steps.
    pub cvel: f32,
    pub q: f32,
    pub fenv: Adsr,
    /// Filter-envelope depth in octaves.
    pub famt: f32,
    /// Vibrato (rate Hz, depth cents, delay s).
    pub vib: (f32, f32, f32),
    /// Tremolo (rate Hz, depth 0..1).
    pub trem: (f32, f32),
    /// Pitch envelope (start offset in semitones, 60 dB time in s).
    pub pitch: (f32, f32),
    pub gain: f32,
    pub formant: Formant,
    /// Send to the stereo echo bus.
    pub echo: f32,
    /// Extra chorus send on top of the channel's CC93.
    pub chorus: f32,
    /// Amplitude = (velocity/127)^velexp.
    pub velexp: f32,
    /// Low-pass slope: 2 (12 dB/oct) or 4 (24 dB/oct, smoother for bowed / sung / pad sounds).
    pub poles: u8,
}

const OFF: Osc = Osc {
    kind: OscKind::Wave(Wave::Sine),
    semi: 0.0,
    cents: 0.0,
    level: 0.0,
    env2: false,
};

fn p() -> Patch {
    Patch {
        osc: [OFF; 4],
        n: 0,
        amp: adsr(0.005, 2.0, 1.0, 0.4),
        amp2: adsr(0.002, 0.8, 0.0, 0.3),
        cut: 8000.0,
        kt: 0.5,
        cvel: 0.8,
        q: 0.707,
        fenv: adsr(0.001, 1.0, 1.0, 1.0),
        famt: 0.0,
        vib: (5.0, 0.0, 0.0),
        trem: (0.0, 0.0),
        pitch: (0.0, 0.1),
        gain: 1.0,
        formant: Formant::None,
        echo: 0.0,
        chorus: 0.0,
        velexp: 1.6,
        poles: 2,
    }
}

use OscKind::{Fm, Noise};
use Wave::*;
fn w(x: Wave) -> OscKind {
    OscKind::Wave(x)
}
fn fm(ratio: f32, index: f32, decay: f32, floor: f32) -> OscKind {
    Fm {
        ratio,
        index,
        decay,
        floor,
    }
}

impl Patch {
    fn o(mut self, kind: OscKind, semi: f32, cents: f32, level: f32) -> Self {
        if self.n < 4 {
            self.osc[self.n] = Osc {
                kind,
                semi,
                cents,
                level,
                env2: false,
            };
            self.n += 1;
        }
        self
    }
    fn o2(mut self, kind: OscKind, semi: f32, cents: f32, level: f32) -> Self {
        if self.n < 4 {
            self.osc[self.n] = Osc {
                kind,
                semi,
                cents,
                level,
                env2: true,
            };
            self.n += 1;
        }
        self
    }
    fn amp(mut self, a: f32, d: f32, s: f32, r: f32) -> Self {
        self.amp = adsr(a, d, s, r);
        self
    }
    fn amp2(mut self, a: f32, d: f32, s: f32, r: f32) -> Self {
        self.amp2 = adsr(a, d, s, r);
        self
    }
    fn filt(mut self, cut: f32, kt: f32, cvel: f32, q: f32) -> Self {
        self.cut = cut;
        self.kt = kt;
        self.cvel = cvel;
        self.q = q;
        self
    }
    fn fenv(mut self, a: f32, d: f32, s: f32, r: f32, amt: f32) -> Self {
        self.fenv = adsr(a, d, s, r);
        self.famt = amt;
        self
    }
    fn vib(mut self, rate: f32, depth: f32, delay: f32) -> Self {
        self.vib = (rate, depth, delay);
        self
    }
    fn trem(mut self, rate: f32, depth: f32) -> Self {
        self.trem = (rate, depth);
        self
    }
    fn pitch(mut self, semi: f32, time: f32) -> Self {
        self.pitch = (semi, time);
        self
    }
    fn gain(mut self, g: f32) -> Self {
        self.gain = g;
        self
    }
    fn formant(mut self, f: Formant) -> Self {
        self.formant = f;
        self
    }
    fn echo(mut self, e: f32) -> Self {
        self.echo = e;
        self
    }
    fn chorus(mut self, c: f32) -> Self {
        self.chorus = c;
        self
    }
    fn velexp(mut self, v: f32) -> Self {
        self.velexp = v;
        self
    }
    /// 24 dB/oct low-pass; the cutoff is raised a little to keep a similar brightness.
    fn smooth(mut self) -> Self {
        self.poles = 4;
        self.cut *= 1.35;
        self
    }
    /// True when this patch keeps sounding while the key is held.
    pub fn sustains(&self) -> bool {
        self.amp.s > 0.0
    }
}

/// Patch for a GM program (0..=127).
pub fn patch(program: u8) -> &'static Patch {
    static T: OnceLock<Vec<Patch>> = OnceLock::new();
    let t = T.get_or_init(|| {
        (0..128u8)
            .map(|i| {
                let mut p = build(i);
                p.gain *= TRIM[i as usize];
                p
            })
            .collect()
    });
    &t[(program & 127) as usize]
}

/// Plucked string body: bright start, filter closing, long-ish exponential decay.
fn pluck(wave: Wave, decay: f32, cut: f32) -> Patch {
    p().o(w(wave), 0.0, 0.0, 1.0)
        .amp(0.002, decay, 0.0, 0.3)
        .filt(cut, 0.6, 1.0, 0.8)
        .fenv(0.001, decay * 0.5, 0.0, 0.3, 2.0)
}
/// Bowed ensemble: three detuned oscillators.
fn ensemble(wave: Wave, det: f32, attack: f32, cut: f32) -> Patch {
    p().o(w(wave), 0.0, 0.0, 0.6)
        .o(w(wave), 0.0, det, 0.5)
        .o(w(wave), 0.0, -det, 0.5)
        .amp(attack, 1.5, 0.85, attack * 3.0 + 0.4)
        .filt(cut, 0.55, 0.9, 0.75)
        .fenv(attack * 0.8 + 0.05, 1.2, 0.7, 1.0, 0.8)
        .vib(5.3, 9.0, 0.35)
        .chorus(0.25)
        .smooth()
}
fn bell(ratio: f32, index: f32, idecay: f32, decay: f32) -> Patch {
    p().o(fm(ratio, index, idecay, 0.0), 0.0, 0.0, 1.0)
        .amp(0.001, decay, 0.0, decay * 0.4)
        .filt(12000.0, 0.3, 0.5, 0.707)
        .velexp(1.4)
}
fn pad(attack: f32, cut: f32) -> Patch {
    p().o(w(Saw), 0.0, 0.0, 0.5)
        .o(w(Saw), 0.0, 11.0, 0.5)
        .amp(attack, 2.0, 0.85, attack * 1.5 + 0.6)
        .filt(cut, 0.4, 0.5, 0.9)
        .fenv(attack * 1.5, 2.0, 0.6, 1.0, 1.0)
        .vib(4.5, 5.0, 0.6)
        .chorus(0.4)
        .velexp(1.2)
        .smooth()
}

/// Sung, bowed, blown-brass and pad programs that get the 24 dB/oct filter.
const SMOOTH: [u8; 22] = [
    52, 53, 54, 56, 57, 58, 60, 61, 62, 63, 85, 89, 90, 91, 92, 93, 94, 95, 97, 99, 101, 102,
];

fn build(prog: u8) -> Patch {
    let p = build_raw(prog);
    if SMOOTH.contains(&prog) && p.poles == 2 {
        p.smooth()
    } else {
        p
    }
}

fn build_raw(prog: u8) -> Patch {
    match prog {
        // ── Piano ──
        0..=2 => p()
            .o(w(Bright), 0.0, 0.0, 0.7)
            .o(w(Tri), 0.0, 3.0, 0.5)
            .o2(fm(1.0, 1.5, 0.4, 0.0), 12.0, 0.0, 0.25)
            .amp(0.002, 7.0, 0.0, 0.5)
            .amp2(0.001, 0.8, 0.0, 0.3)
            .filt(if prog == 1 { 2600.0 } else { 1700.0 }, 0.7, 1.4, 0.7)
            .fenv(0.001, 3.0, 0.15, 0.5, 2.0),
        3 => build(0).o(w(Bright), 0.0, 14.0, 0.5),
        4 | 5 => p()
            .o(fm(1.0, 1.8, 1.2, 0.15), 0.0, 0.0, 1.0)
            .o2(fm(14.0, 0.9, 0.08, 0.0), 0.0, 0.0, 0.25)
            .amp(0.002, 5.0, 0.0, 0.5)
            .filt(9000.0, 0.3, 0.5, 0.7)
            .chorus(if prog == 5 { 0.4 } else { 0.1 }),
        6 => p()
            .o(w(Bright), 0.0, 0.0, 0.7)
            .o(w(Pulse), 12.0, 0.0, 0.35)
            .amp(0.001, 3.0, 0.0, 0.25)
            .filt(4500.0, 0.6, 0.6, 0.9)
            .fenv(0.001, 0.8, 0.3, 0.2, 1.2),
        7 => p()
            .o(w(Pulse), 0.0, 0.0, 1.0)
            .amp(0.001, 2.0, 0.0, 0.1)
            .filt(2500.0, 0.8, 1.2, 2.0)
            .fenv(0.001, 0.4, 0.2, 0.1, 2.0),
        // ── Chromatic percussion ──
        8 => bell(1.0, 1.2, 0.5, 2.5).o(fm(4.0, 0.6, 0.3, 0.0), 12.0, 0.0, 0.25),
        9 => bell(3.5, 1.4, 0.6, 2.8).o(w(Sine), 24.0, 2.0, 0.3),
        10 => bell(4.0, 1.0, 0.8, 2.5).o(w(Sine), 12.0, 0.0, 0.35),
        11 => bell(4.0, 0.8, 0.5, 4.0).trem(5.5, 0.35),
        12 => bell(4.0, 1.2, 0.12, 1.2).o(w(Sine), 0.0, 0.0, 0.5),
        13 => bell(3.0, 1.6, 0.08, 0.7).o(w(Sine), 0.0, 0.0, 0.4),
        14 => bell(2.76, 2.2, 2.5, 7.0).o(fm(5.4, 0.9, 1.5, 0.0), 0.0, 0.0, 0.3),
        15 => p()
            .o(w(Bright), 0.0, 0.0, 0.6)
            .o(w(Bright), 0.0, 9.0, 0.6)
            .amp(0.001, 3.5, 0.0, 0.5)
            .filt(3000.0, 0.7, 1.0, 0.9)
            .fenv(0.001, 1.2, 0.2, 0.5, 1.8)
            .chorus(0.2),
        // ── Organ ──
        16 => p()
            .o(w(Organ), 0.0, 0.0, 1.0)
            .amp(0.008, 1.0, 1.0, 0.12)
            .filt(9000.0, 0.2, 0.0, 0.7)
            .vib(6.5, 6.0, 0.0)
            .velexp(0.3),
        17 => build(16)
            .o2(w(Sine), 24.0, 0.0, 0.5)
            .amp2(0.001, 0.35, 0.0, 0.1),
        18 => p()
            .o(w(Organ), 0.0, 0.0, 0.8)
            .o(w(Saw), 0.0, 6.0, 0.25)
            .amp(0.006, 1.0, 1.0, 0.12)
            .filt(3500.0, 0.4, 0.0, 0.9)
            .vib(6.8, 10.0, 0.0)
            .chorus(0.5)
            .velexp(0.3),
        19 => p()
            .o(w(Pipe), 0.0, 0.0, 0.8)
            .o(w(Pipe), 12.0, 2.0, 0.45)
            .o(w(Sine), 19.0, 0.0, 0.15)
            .o(w(Pipe), -12.0, -2.0, 0.35)
            .amp(0.06, 1.0, 1.0, 0.7)
            .filt(5000.0, 0.3, 0.0, 0.7)
            .velexp(0.3),
        20 => p()
            .o(w(Reed), 0.0, 0.0, 1.0)
            .amp(0.05, 1.0, 1.0, 0.2)
            .filt(3000.0, 0.5, 0.0, 0.7)
            .velexp(0.5),
        21 | 23 => p()
            .o(w(Reed), 0.0, 0.0, 0.6)
            .o(w(Reed), 0.0, 12.0, 0.5)
            .amp(0.03, 1.0, 1.0, 0.15)
            .filt(3500.0, 0.5, 0.5, 0.8)
            .trem(5.0, 0.1),
        22 => p()
            .o(w(Reed), 0.0, 0.0, 1.0)
            .amp(0.03, 1.0, 0.9, 0.12)
            .filt(3000.0, 0.6, 1.0, 1.2)
            .vib(5.5, 18.0, 0.3),
        // ── Guitar ──
        24 => pluck(Tri, 3.5, 2000.0),
        25 => pluck(Bright, 4.0, 3500.0),
        26 => pluck(Soft, 3.0, 2500.0),
        27 => pluck(Saw, 3.0, 2800.0).chorus(0.3),
        28 => pluck(Saw, 0.5, 1500.0),
        29 | 30 => p()
            .o(w(Saw), 0.0, 0.0, 0.6)
            .o(w(Square), 0.0, 10.0, 0.5)
            .amp(0.003, 6.0, 0.6, 0.2)
            .filt(2200.0, 0.4, 0.8, 1.6)
            .gain(0.8),
        31 => p()
            .o(w(Sine), 12.0, 0.0, 1.0)
            .o(w(Sine), 24.0, 0.0, 0.3)
            .o(w(Sine), 19.0, 0.0, 0.2)
            .amp(0.002, 4.0, 0.0, 0.8)
            .chorus(0.3)
            .echo(0.25),
        // ── Bass ──
        32 => p()
            .o(w(Tri), 0.0, 0.0, 1.0)
            .o(w(Saw), 0.0, 0.0, 0.35)
            .amp(0.003, 3.0, 0.0, 0.15)
            .filt(900.0, 0.35, 1.0, 0.8)
            .fenv(0.001, 0.5, 0.3, 0.2, 1.2),
        33 | 34 => p()
            .o(w(Saw), 0.0, 0.0, 0.8)
            .o(w(Tri), 0.0, 0.0, 0.6)
            .amp(0.002, 3.5, 0.0, 0.15)
            .filt(1100.0, 0.35, 1.0, 0.9)
            .fenv(0.001, 0.6, 0.3, 0.2, 1.5),
        35 => p()
            .o(w(Tri), 0.0, 0.0, 1.0)
            .o(w(Soft), 0.0, 0.0, 0.6)
            .amp(0.012, 4.0, 0.25, 0.2)
            .o(w(Saw), 0.0, 4.0, 0.25)
            .filt(950.0, 0.3, 0.8, 1.0)
            .fenv(0.005, 0.6, 0.4, 0.2, 1.0)
            .vib(5.0, 6.0, 0.4),
        36 | 37 => p()
            .o(w(Saw), 0.0, 0.0, 1.0)
            .amp(0.002, 2.0, 0.0, 0.1)
            .filt(1500.0, 0.6, 1.0, 1.2)
            .fenv(0.001, 0.3, 0.2, 0.1, 2.0),
        38 | 39 => p()
            .o(w(if prog == 38 { Saw } else { Square }), 0.0, 0.0, 1.0)
            .amp(0.002, 1.5, 0.4, 0.12)
            .filt(600.0, 0.35, 1.0, 3.5)
            .fenv(0.001, 0.35, 0.1, 0.1, 2.5),
        // ── Strings / orchestra ──
        40 => ensemble(Saw, 5.0, 0.06, 3000.0).vib(5.8, 18.0, 0.25),
        41 => ensemble(Saw, 5.0, 0.07, 2400.0).vib(5.6, 16.0, 0.25),
        42 => ensemble(Saw, 5.0, 0.08, 1800.0).vib(5.4, 14.0, 0.25),
        43 => ensemble(Saw, 5.0, 0.1, 1200.0).vib(5.0, 12.0, 0.3),
        44 => ensemble(Saw, 8.0, 0.08, 2200.0).trem(11.0, 0.6),
        45 => p()
            .o(w(Saw), 0.0, 0.0, 0.6)
            .o(w(Saw), 0.0, 9.0, 0.5)
            .amp(0.002, 0.9, 0.0, 0.25)
            .filt(900.0, 0.8, 1.0, 0.9)
            .fenv(0.001, 0.25, 0.0, 0.2, 2.0)
            .chorus(0.2),
        46 => p()
            .o(w(Tri), 0.0, 0.0, 0.8)
            .o(w(Soft), 0.0, 0.0, 0.5)
            .o2(w(Bright), 0.0, 0.0, 0.25)
            .amp(0.002, 4.5, 0.0, 1.5)
            .amp2(0.001, 0.4, 0.0, 0.3)
            .filt(3000.0, 0.7, 0.8, 0.8)
            .echo(0.1),
        47 => p()
            .o(fm(1.5, 1.2, 0.35, 0.2), 0.0, 0.0, 1.0)
            .o(w(Sine), 0.0, 0.0, 0.6)
            .o2(Noise, 0.0, 0.0, 0.5)
            .amp(0.002, 2.5, 0.0, 1.2)
            .amp2(0.001, 0.12, 0.0, 0.1)
            .filt(900.0, 0.5, 1.2, 0.8)
            .pitch(0.4, 0.15)
            .velexp(1.4),
        48 => ensemble(Saw, 7.0, 0.1, 2200.0),
        49 => ensemble(Saw, 9.0, 0.45, 1700.0).amp(0.45, 2.5, 0.9, 1.2),
        50 => pad(0.15, 2500.0).chorus(0.5),
        51 => pad(0.35, 1800.0).o(w(Soft), 12.0, 0.0, 0.2).chorus(0.6),
        52 => p()
            .o(w(Saw), 0.0, 0.0, 0.55)
            .o(w(Saw), 0.0, 10.0, 0.45)
            .o(w(Saw), 0.0, -12.0, 0.45)
            .o(Noise, 0.0, 0.0, 0.025)
            .amp(0.22, 2.0, 0.9, 0.8)
            .filt(3800.0, 0.3, 0.6, 0.7)
            .vib(5.0, 12.0, 0.3)
            .formant(Formant::Ah)
            .chorus(0.4)
            .velexp(1.2),
        53 => p()
            .o(w(Soft), 0.0, 0.0, 0.7)
            .o(w(Saw), 0.0, 8.0, 0.25)
            .o(w(Soft), 0.0, -9.0, 0.5)
            .amp(0.18, 2.0, 0.9, 0.7)
            .filt(2500.0, 0.3, 0.5, 0.7)
            .vib(5.0, 10.0, 0.3)
            .formant(Formant::Oo)
            .chorus(0.4)
            .velexp(1.2),
        54 => p()
            .o(w(Saw), 0.0, 0.0, 0.7)
            .o(w(Saw), 0.0, 7.0, 0.5)
            .amp(0.08, 2.0, 0.85, 0.6)
            .filt(3000.0, 0.3, 0.6, 0.7)
            .vib(5.0, 8.0, 0.3)
            .formant(Formant::Ah)
            .chorus(0.5),
        55 => p()
            .o(w(Saw), 0.0, 0.0, 0.5)
            .o(w(Saw), 12.0, 6.0, 0.4)
            .o(w(Saw), 7.0, -5.0, 0.3)
            .o(w(Square), -12.0, 0.0, 0.4)
            .amp(0.002, 0.9, 0.0, 0.4)
            .filt(3500.0, 0.4, 1.0, 0.8)
            .fenv(0.001, 0.4, 0.0, 0.3, 1.5)
            .pitch(-0.3, 0.1)
            .velexp(1.2),
        // ── Brass ──
        56 => p()
            .o(w(Saw), 0.0, 0.0, 1.0)
            .amp(0.03, 2.0, 0.85, 0.15)
            .filt(1300.0, 0.7, 1.4, 0.8)
            .fenv(0.04, 0.6, 0.6, 0.2, 1.4)
            .vib(5.5, 8.0, 0.4)
            .pitch(-0.6, 0.05),
        57 => p()
            .o(w(Saw), 0.0, 0.0, 1.0)
            .amp(0.04, 2.0, 0.85, 0.18)
            .filt(900.0, 0.6, 1.4, 0.8)
            .fenv(0.05, 0.7, 0.6, 0.2, 1.3)
            .vib(5.0, 6.0, 0.5)
            .pitch(-0.5, 0.06),
        58 => p()
            .o(w(Saw), 0.0, 0.0, 0.8)
            .o(w(Soft), 0.0, 0.0, 0.6)
            .amp(0.05, 2.0, 0.85, 0.2)
            .filt(450.0, 0.5, 1.4, 0.8)
            .fenv(0.05, 0.8, 0.6, 0.2, 1.3)
            .pitch(-0.4, 0.06),
        59 => p()
            .o(w(Pulse), 0.0, 0.0, 1.0)
            .amp(0.02, 2.0, 0.8, 0.12)
            .filt(1600.0, 0.7, 1.0, 3.0)
            .vib(5.5, 8.0, 0.4),
        60 => p()
            .o(w(Soft), 0.0, 0.0, 0.9)
            .o(w(Saw), 0.0, 4.0, 0.3)
            .amp(0.07, 2.0, 0.9, 0.35)
            .filt(800.0, 0.6, 1.2, 0.7)
            .fenv(0.08, 1.0, 0.7, 0.3, 0.8)
            .vib(4.8, 5.0, 0.5)
            .chorus(0.15),
        61 => p()
            .o(w(Saw), 0.0, 0.0, 0.6)
            .o(w(Saw), 0.0, 8.0, 0.6)
            .amp(0.04, 2.0, 0.85, 0.2)
            .filt(1300.0, 0.6, 1.3, 0.8)
            .fenv(0.05, 0.6, 0.6, 0.2, 1.3)
            .chorus(0.3),
        62 | 63 => p()
            .o(w(Saw), 0.0, 0.0, 0.6)
            .o(w(Saw), 0.0, 12.0, 0.6)
            .amp(0.03, 2.0, 0.8, 0.3)
            .filt(700.0, 0.5, 1.0, 1.4)
            .fenv(0.06, 0.8, 0.4, 0.3, 2.2)
            .chorus(0.4),
        // ── Reed ──
        64..=67 => p()
            .o(w(Reed), 0.0, 0.0, 0.8)
            .o(w(Saw), 0.0, 5.0, 0.2)
            .amp(0.03, 2.0, 0.9, 0.12)
            .filt(2600.0 - (prog - 64) as f32 * 450.0, 0.6, 1.3, 1.0)
            .fenv(0.03, 0.5, 0.7, 0.1, 0.6)
            .vib(5.2, 14.0, 0.35),
        68 | 69 => p()
            .o(w(Reed), 0.0, 0.0, 1.0)
            .amp(0.03, 2.0, 0.9, 0.12)
            .filt(3500.0, 0.6, 0.8, 1.4)
            .vib(5.5, 12.0, 0.3),
        70 => p()
            .o(w(Reed), 0.0, 0.0, 1.0)
            .amp(0.04, 2.0, 0.9, 0.12)
            .filt(1200.0, 0.5, 0.8, 1.2)
            .vib(5.0, 8.0, 0.4),
        71 => p()
            .o(w(Hollow), 0.0, 0.0, 1.0)
            .amp(0.03, 2.0, 0.9, 0.12)
            .filt(2200.0, 0.6, 1.0, 0.8)
            .vib(5.0, 6.0, 0.4),
        // ── Pipe ──
        72..=79 => {
            let (wave, breath, cut, vib) = match prog {
                72 => (Tri, 0.05, 6000.0, 12.0),
                73 => (Tri, 0.06, 4000.0, 10.0),
                74 => (Tri, 0.03, 3000.0, 4.0),
                75 => (Sine, 0.12, 3500.0, 8.0),
                76 => (Sine, 0.2, 2500.0, 3.0),
                77 => (Tri, 0.2, 2500.0, 14.0),
                78 => (Sine, 0.02, 8000.0, 10.0),
                _ => (Sine, 0.04, 3000.0, 6.0),
            };
            p().o(w(wave), 0.0, 0.0, 1.0)
                .o(w(Sine), 12.0, 0.0, 0.12)
                .o(Noise, 0.0, 0.0, breath)
                .o2(Noise, 0.0, 0.0, breath * 3.0)
                .amp(0.04, 2.0, 0.85, 0.2)
                .amp2(0.005, 0.12, 0.0, 0.05)
                .filt(cut, 0.8, 0.8, 1.0)
                .vib(5.0, vib, 0.3)
                .echo(if prog == 75 { 0.15 } else { 0.0 })
        }
        // ── Synth lead ──
        80 => p()
            .o(w(Square), 0.0, 0.0, 1.0)
            .amp(0.005, 2.0, 0.85, 0.15)
            .filt(3000.0, 0.6, 1.0, 1.0)
            .vib(5.5, 8.0, 0.4)
            .gain(0.8),
        81 => p()
            .o(w(Saw), 0.0, 0.0, 0.7)
            .o(w(Saw), 0.0, 8.0, 0.5)
            .amp(0.005, 2.0, 0.85, 0.15)
            .filt(3000.0, 0.6, 1.0, 1.2)
            .fenv(0.005, 0.5, 0.6, 0.1, 1.0),
        82 => p()
            .o(w(Sine), 0.0, 0.0, 0.8)
            .o(w(Tri), 12.0, 0.0, 0.3)
            .o(Noise, 0.0, 0.0, 0.06)
            .amp(0.02, 2.0, 0.85, 0.2)
            .filt(4000.0, 0.8, 0.5, 1.0)
            .vib(5.6, 14.0, 0.15)
            .chorus(0.3),
        83 => p()
            .o(w(Square), 0.0, 0.0, 0.8)
            .o2(Noise, 0.0, 0.0, 0.6)
            .amp(0.01, 2.0, 0.8, 0.2)
            .amp2(0.001, 0.15, 0.0, 0.05)
            .filt(3000.0, 0.7, 0.8, 1.0),
        84 => p()
            .o(w(Saw), 0.0, 0.0, 0.7)
            .o(w(Square), 0.0, 6.0, 0.5)
            .amp(0.003, 3.0, 0.6, 0.2)
            .filt(3500.0, 0.5, 1.0, 1.5),
        85 => p()
            .o(w(Saw), 0.0, 0.0, 0.6)
            .o(w(Saw), 0.0, 9.0, 0.5)
            .o(w(Soft), 12.0, 0.0, 0.2)
            .amp(0.06, 2.0, 0.85, 0.6)
            .filt(3200.0, 0.4, 0.6, 0.8)
            .vib(5.0, 14.0, 0.25)
            .formant(Formant::Ah)
            .chorus(0.4),
        86 => p()
            .o(w(Saw), 0.0, 0.0, 0.6)
            .o(w(Saw), 7.0, 4.0, 0.45)
            .amp(0.005, 1.5, 0.6, 0.2)
            .filt(1800.0, 0.5, 1.2, 1.4)
            .fenv(0.003, 0.4, 0.3, 0.2, 1.5)
            .chorus(0.2),
        87 => p()
            .o(w(Saw), 0.0, 0.0, 0.7)
            .o(w(Saw), -12.0, 5.0, 0.6)
            .amp(0.004, 2.0, 0.7, 0.15)
            .filt(1500.0, 0.5, 1.0, 1.8)
            .fenv(0.002, 0.3, 0.2, 0.1, 2.0),
        // ── Synth pad ──
        88 => pad(0.4, 1500.0)
            .o2(fm(2.0, 1.5, 1.2, 0.0), 12.0, 0.0, 0.5)
            .amp2(0.002, 2.5, 0.0, 1.0)
            .echo(0.2),
        89 => pad(0.5, 900.0).o(w(Soft), -12.0, 0.0, 0.3),
        90 => p()
            .o(w(Saw), 0.0, 0.0, 0.5)
            .o(w(Saw), 0.0, 9.0, 0.5)
            .amp(0.01, 3.0, 0.6, 0.6)
            .filt(900.0, 0.5, 1.0, 1.1)
            .fenv(0.005, 1.2, 0.3, 0.6, 2.2)
            .chorus(0.4),
        91 => p()
            .o(w(Saw), 0.0, 0.0, 0.45)
            .o(w(Saw), 0.0, 12.0, 0.45)
            .o(w(Soft), 0.0, -8.0, 0.5)
            .amp(0.6, 3.0, 0.9, 1.4)
            .filt(2600.0, 0.3, 0.4, 0.7)
            .fenv(0.8, 2.0, 0.8, 1.0, 0.7)
            .vib(4.6, 8.0, 0.6)
            .formant(Formant::Ah)
            .chorus(0.6)
            .velexp(1.0),
        92 => p()
            .o(w(Saw), 0.0, 0.0, 0.5)
            .o(w(Soft), 0.0, 7.0, 0.6)
            .amp(0.5, 2.5, 0.85, 1.0)
            .filt(700.0, 0.4, 0.5, 1.2)
            .fenv(0.7, 1.5, 0.5, 1.0, 1.2)
            .vib(4.0, 10.0, 0.4)
            .chorus(0.4),
        93 => p()
            .o(fm(3.01, 1.0, 4.0, 0.6), 0.0, 0.0, 0.6)
            .o(w(Saw), 0.0, 7.0, 0.35)
            .amp(0.35, 3.0, 0.85, 1.2)
            .filt(2500.0, 0.4, 0.5, 1.5)
            .fenv(1.0, 3.0, 0.5, 1.0, 1.0)
            .chorus(0.6),
        94 => p()
            .o(w(Soft), 0.0, 0.0, 0.7)
            .o(w(Saw), 0.0, 10.0, 0.3)
            .o(w(Sine), 12.0, -6.0, 0.25)
            .amp(0.7, 3.0, 0.9, 1.5)
            .filt(2000.0, 0.4, 0.4, 0.8)
            .vib(4.2, 6.0, 0.8)
            .formant(Formant::Oo)
            .chorus(0.6)
            .echo(0.15),
        95 => p()
            .o(w(Saw), 0.0, 0.0, 0.5)
            .o(w(Saw), 0.0, 13.0, 0.5)
            .amp(0.4, 3.0, 0.9, 1.2)
            .filt(300.0, 0.4, 0.4, 3.0)
            .fenv(2.5, 4.0, 0.3, 1.5, 3.2)
            .chorus(0.5),
        // ── Synth FX ──
        96 => bell(3.5, 1.5, 0.8, 2.0)
            .o(Noise, 0.0, 0.0, 0.05)
            .echo(0.35)
            .chorus(0.3),
        97 => p()
            .o(w(Saw), 0.0, 0.0, 0.45)
            .o(w(Saw), 0.0, 10.0, 0.45)
            .o(w(Soft), 12.0, 0.0, 0.25)
            .amp(0.7, 3.0, 0.85, 1.5)
            .filt(700.0, 0.4, 0.5, 1.2)
            .fenv(1.5, 3.5, 0.6, 1.5, 2.0)
            .vib(0.25, 8.0, 0.0)
            .chorus(0.6)
            .echo(0.15),
        98 => bell(3.5, 1.4, 1.2, 3.0)
            .o(w(Soft), 0.0, 6.0, 0.25)
            .o(w(Sine), 24.0, 0.0, 0.15)
            .echo(0.3)
            .chorus(0.3),
        99 => p()
            .o2(w(Bright), 0.0, 0.0, 0.5)
            .o(w(Soft), 0.0, 0.0, 0.5)
            .o(w(Saw), 0.0, 9.0, 0.2)
            .amp(0.5, 4.0, 0.8, 1.5)
            .amp2(0.002, 2.5, 0.0, 0.6)
            .filt(1600.0, 0.5, 0.8, 0.8)
            .chorus(0.5)
            .echo(0.2),
        100 => bell(2.0, 2.0, 1.5, 3.5)
            .o(w(Saw), 0.0, 8.0, 0.25)
            .echo(0.25)
            .chorus(0.4),
        101 => p()
            .o(w(Saw), 0.0, -14.0, 0.5)
            .o(w(Saw), 0.0, 14.0, 0.5)
            .o(w(Square), -12.0, 0.0, 0.3)
            .amp(1.2, 3.0, 0.9, 1.6)
            .filt(380.0, 0.35, 0.3, 2.6)
            .fenv(2.5, 5.0, 0.4, 2.0, 2.2)
            .vib(0.35, 22.0, 0.5)
            .trem(0.6, 0.25)
            .chorus(0.5)
            .velexp(1.0),
        102 => p()
            .o2(fm(2.0, 2.0, 1.2, 0.0), 0.0, 0.0, 0.6)
            .o2(w(Sine), 12.0, 3.0, 0.2)
            .o(w(Soft), 0.0, 0.0, 0.45)
            .o(w(Tri), 0.0, -7.0, 0.3)
            .amp(0.35, 4.0, 0.7, 1.8)
            .amp2(0.002, 2.8, 0.0, 1.0)
            .filt(1800.0, 0.4, 0.6, 0.9)
            .chorus(0.4)
            .echo(0.45)
            .velexp(1.3),
        103 => p()
            .o(w(Saw), 0.0, 0.0, 0.6)
            .o(fm(1.41, 2.0, 2.0, 0.3), 0.0, 0.0, 0.5)
            .amp(0.05, 3.0, 0.7, 1.0)
            .filt(1500.0, 0.5, 0.8, 4.0)
            .vib(7.0, 40.0, 0.0)
            .echo(0.3),
        // ── Ethnic ──
        104 => p()
            .o(w(Bright), 0.0, 0.0, 0.8)
            .o(w(Bright), 0.0, 6.0, 0.4)
            .amp(0.002, 4.0, 0.0, 0.5)
            .filt(1500.0, 0.6, 1.0, 5.0)
            .fenv(0.004, 1.5, 0.2, 0.5, 2.0)
            .chorus(0.2),
        105 => pluck(Bright, 1.5, 4000.0),
        106 => pluck(Bright, 1.2, 3000.0).filt(3000.0, 0.6, 1.0, 2.5),
        107 => pluck(Tri, 2.5, 3500.0).o(w(Bright), 12.0, 0.0, 0.2),
        108 => bell(1.0, 2.0, 0.08, 1.4).o(w(Sine), 0.0, 0.0, 0.5),
        109 => p()
            .o(w(Reed), 0.0, 0.0, 0.8)
            .o(w(Reed), -12.0, 0.0, 0.5)
            .amp(0.02, 2.0, 1.0, 0.1)
            .filt(3000.0, 0.4, 0.0, 1.5)
            .velexp(0.4),
        110 => ensemble(Saw, 4.0, 0.05, 3000.0).vib(6.0, 22.0, 0.2),
        111 => p()
            .o(w(Reed), 0.0, 0.0, 1.0)
            .amp(0.02, 2.0, 0.9, 0.15)
            .filt(4000.0, 0.6, 1.0, 2.0)
            .vib(6.0, 25.0, 0.2),
        // ── Percussive ──
        112 => bell(5.19, 1.2, 0.8, 2.0)
            .o(fm(7.1, 0.7, 0.5, 0.0), 12.0, 0.0, 0.3)
            .echo(0.2),
        113 => bell(2.51, 1.0, 0.15, 0.6),
        114 => bell(2.0, 1.0, 0.6, 1.8).o(fm(3.0, 0.5, 0.4, 0.0), 0.0, 7.0, 0.4),
        115 => bell(2.1, 1.2, 0.03, 0.25).filt(4000.0, 0.8, 0.5, 2.0),
        116 => p()
            .o(w(Sine), 0.0, 0.0, 1.0)
            .o2(Noise, 0.0, 0.0, 0.8)
            .amp(0.001, 1.5, 0.0, 0.5)
            .amp2(0.001, 0.3, 0.0, 0.2)
            .filt(700.0, 0.6, 1.0, 0.8)
            .pitch(5.0, 0.15),
        117 | 118 => p()
            .o(w(Sine), 0.0, 0.0, 1.0)
            .o2(Noise, 0.0, 0.0, 0.4)
            .amp(0.001, 1.0, 0.0, 0.3)
            .amp2(0.001, 0.1, 0.0, 0.1)
            .filt(1500.0, 0.8, 1.0, 0.8)
            .pitch(8.0, 0.2),
        119 => p()
            .o(Noise, 0.0, 0.0, 1.0)
            .amp(2.0, 1.0, 1.0, 0.15)
            .filt(6000.0, 0.2, 0.0, 0.8)
            .fenv(2.0, 1.0, 1.0, 0.2, 1.0),
        // ── Sound effects ──
        120 => p()
            .o(Noise, 0.0, 0.0, 1.0)
            .o(w(Saw), 0.0, 0.0, 0.3)
            .amp(0.01, 0.25, 0.0, 0.05)
            .filt(2500.0, 0.6, 0.8, 4.0)
            .pitch(4.0, 0.2),
        121 => p()
            .o(Noise, 0.0, 0.0, 1.0)
            .amp(0.08, 1.0, 0.7, 0.3)
            .filt(1500.0, 0.8, 0.5, 2.0),
        122 => p()
            .o(Noise, 0.0, 0.0, 1.0)
            .amp(1.5, 2.0, 0.8, 2.0)
            .filt(900.0, 0.3, 0.0, 0.8)
            .trem(0.12, 0.7),
        123 => p()
            .o(w(Sine), 24.0, 0.0, 1.0)
            .amp(0.01, 0.4, 0.5, 0.1)
            .vib(14.0, 150.0, 0.0),
        124 => p()
            .o(w(Square), 12.0, 0.0, 0.8)
            .amp(0.005, 1.0, 1.0, 0.05)
            .filt(2500.0, 0.2, 0.0, 1.0)
            .trem(17.0, 1.0),
        125 => p()
            .o(Noise, 0.0, 0.0, 1.0)
            .amp(0.3, 1.0, 1.0, 0.5)
            .filt(500.0, 0.3, 0.0, 1.5)
            .trem(12.0, 0.9),
        126 => p()
            .o(Noise, 0.0, 0.0, 1.0)
            .amp(0.8, 2.0, 0.8, 1.5)
            .filt(3500.0, 0.2, 0.0, 0.7)
            .trem(9.0, 0.5),
        _ => p()
            .o(Noise, 0.0, 0.0, 1.0)
            .amp(0.001, 0.8, 0.0, 0.5)
            .filt(1800.0, 0.3, 0.5, 0.8)
            .pitch(12.0, 0.1),
    }
}

/// Per-program loudness trim (dB → gain), measured by `examples/calibrate.rs` so that every
/// program plays a held C4/C3 at roughly equal RMS. Regenerate after editing patches.
const TRIM: [f32; 128] = [
    1.039, 1.037, 1.039, 0.939, 0.708, 0.708, 2.082, 0.852, 0.583, 0.556, 0.553, 0.619, 0.445,
    0.554, 0.488, 2.823, 0.525, 0.485, 0.519, 0.410, 0.767, 1.084, 0.968, 1.084, 0.729, 2.923,
    0.589, 0.878, 1.332, 0.742, 0.742, 0.554, 0.606, 0.617, 0.617, 0.385, 0.917, 0.917, 0.789,
    0.473, 0.830, 0.834, 0.840, 0.836, 1.127, 1.056, 0.499, 0.379, 0.846, 0.809, 0.820, 0.723,
    2.459, 0.939, 2.661, 0.906, 0.821, 0.831, 1.127, 0.667, 0.531, 0.772, 0.802, 0.802, 1.078,
    1.072, 1.065, 1.061, 0.938, 0.938, 0.915, 0.490, 0.661, 0.660, 0.659, 0.541, 0.539, 0.656,
    0.543, 0.541, 0.579, 0.733, 0.657, 0.589, 0.558, 2.345, 1.043, 0.743, 0.784, 0.670, 0.937,
    2.203, 0.649, 0.766, 1.133, 0.752, 0.603, 0.771, 0.483, 0.884, 0.462, 0.707, 0.631, 0.845,
    2.599, 3.301, 3.893, 0.752, 0.448, 0.570, 0.864, 0.918, 0.578, 0.806, 0.385, 1.102, 0.646,
    0.716, 0.716, 0.858, 1.619, 1.701, 8.589, 0.718, 0.824, 3.823, 2.126, 3.112,
];

/// Loudness trim currently applied to `program` (see [`TRIM`]).
pub fn trim(program: u8) -> f32 {
    TRIM[(program & 127) as usize]
}

// ───────────────────────────────────── drums ─────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrumDef {
    /// Up to three tonal partials: (frequency Hz — or ratio of the key's pitch when `keyed` —, level, T60 s).
    pub tones: [(f32, f32, f32); 3],
    pub nt: usize,
    pub keyed: bool,
    pub wave: Wave,
    /// Pitch sweep: start offset (semitones) and its 60 dB time.
    pub sweep: (f32, f32),
    pub noise: f32,
    pub nattack: f32,
    pub ndecay: f32,
    pub nfreq: f32,
    pub nq: f32,
    /// 0 = low-pass, 1 = band-pass, 2 = high-pass.
    pub nmode: u8,
    /// Amplitude modulation of the noise (Hz), e.g. guiro scrape.
    pub am: f32,
    pub gain: f32,
    /// Choke group (0 = none): a new hit kills ringing voices of the same group.
    pub choke: u8,
    /// Stereo position −1..1 (GS kits spread instruments).
    pub pan: f32,
}

const D0: DrumDef = DrumDef {
    tones: [(0.0, 0.0, 0.1); 3],
    nt: 0,
    keyed: false,
    wave: Wave::Sine,
    sweep: (0.0, 0.05),
    noise: 0.0,
    nattack: 0.0,
    ndecay: 0.1,
    nfreq: 5000.0,
    nq: 0.7,
    nmode: 2,
    am: 0.0,
    gain: 1.0,
    choke: 0,
    pan: 0.0,
};

fn tone(f: f32, decay: f32) -> DrumDef {
    DrumDef {
        tones: [(f, 1.0, decay), (0.0, 0.0, 0.1), (0.0, 0.0, 0.1)],
        nt: 1,
        ..D0
    }
}
fn hiss(mode: u8, freq: f32, q: f32, decay: f32) -> DrumDef {
    DrumDef {
        noise: 1.0,
        nmode: mode,
        nfreq: freq,
        nq: q,
        ndecay: decay,
        ..D0
    }
}
impl DrumDef {
    fn partial(mut self, f: f32, level: f32, decay: f32) -> Self {
        if self.nt < 3 {
            self.tones[self.nt] = (f, level, decay);
            self.nt += 1;
        }
        self
    }
    fn noise(mut self, level: f32, mode: u8, freq: f32, q: f32, decay: f32) -> Self {
        self.noise = level;
        self.nmode = mode;
        self.nfreq = freq;
        self.nq = q;
        self.ndecay = decay;
        self
    }
    fn sweep(mut self, semi: f32, time: f32) -> Self {
        self.sweep = (semi, time);
        self
    }
    fn g(mut self, gain: f32) -> Self {
        self.gain = gain;
        self
    }
    fn pan(mut self, p: f32) -> Self {
        self.pan = p;
        self
    }
    fn choke(mut self, c: u8) -> Self {
        self.choke = c;
        self
    }
}

/// GS drum kit selected by the program number on the rhythm channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kit {
    Standard,
    Orchestra,
}
impl Kit {
    pub fn from_program(p: u8) -> Kit {
        if p == 48 {
            Kit::Orchestra
        } else {
            Kit::Standard
        }
    }
}

/// Drum sound for `key` in `kit`, `None` for unmapped keys.
pub fn drum(kit: Kit, key: u8) -> Option<DrumDef> {
    if kit == Kit::Orchestra {
        let d = match key {
            35 | 36 => Some(
                tone(52.0, 1.4)
                    .partial(80.0, 0.35, 0.8)
                    .sweep(3.0, 0.08)
                    .noise(0.5, 0, 400.0, 0.7, 0.25)
                    .g(0.6),
            ),
            38 | 40 => Some(
                hiss(1, 3200.0, 0.9, 0.3)
                    .partial(190.0, 0.4, 0.12)
                    .partial(330.0, 0.2, 0.08)
                    .g(1.3),
            ),
            39 => Some(hiss(1, 2400.0, 3.0, 0.06).g(2.0).pan(0.3)),
            41..=53 => {
                let f = 440.0 * 2f32.powf((key as f32 - 69.0) / 12.0);
                Some(
                    DrumDef {
                        keyed: false,
                        ..tone(f, 2.6)
                    }
                    .partial(f * 1.504, 0.45, 1.6)
                    .partial(f * 1.987, 0.25, 1.1)
                    .sweep(0.35, 0.12)
                    .noise(0.35, 0, 350.0, 0.7, 0.12)
                    .g(0.62)
                    .pan(-0.25),
                )
            }
            57 | 59 => Some(
                DrumDef {
                    nattack: 0.004,
                    ..hiss(2, 4200.0, 0.6, 3.2)
                }
                .partial(410.0, 0.08, 1.5)
                .g(0.55)
                .pan(0.3),
            ),
            88 => Some(
                DrumDef {
                    nattack: 0.4,
                    am: 9.0,
                    ..hiss(1, 2500.0, 0.5, 2.0)
                }
                .g(0.6),
            ),
            _ => None,
        };
        if d.is_some() {
            return d;
        }
    }
    let hz = |k: f32| 440.0 * 2f32.powf((k - 69.0) / 12.0);
    Some(match key {
        27 => hiss(1, 6000.0, 4.0, 0.05).partial(1800.0, 0.5, 0.05),
        28..=30 => hiss(2, 3000.0, 0.8, 0.2),
        31 => hiss(1, 3000.0, 2.0, 0.04),
        32 => tone(2500.0, 0.06),
        33 | 34 => tone(1700.0, 0.4).partial(4400.0, 0.4, 0.2),
        35 | 36 => tone(55.0, 0.6)
            .sweep(10.0, 0.04)
            .noise(0.3, 1, 3000.0, 1.0, 0.015)
            .g(0.85),
        37 => hiss(1, 1800.0, 2.0, 0.05).partial(420.0, 0.6, 0.04).g(0.8),
        38 | 40 => tone(200.0, 0.15)
            .sweep(2.0, 0.03)
            .noise(1.1, 1, 2500.0, 0.6, 0.25)
            .g(1.0),
        39 => DrumDef {
            am: 0.0,
            ..hiss(1, 1300.0, 1.5, 0.18)
        }
        .g(0.9),
        41 | 43 | 45 | 47 | 48 | 50 => {
            let f = 80.0 * 2f32.powf((key as f32 - 41.0) / 12.0 * 1.4);
            tone(f, 0.6)
                .sweep(4.0, 0.12)
                .noise(0.15, 0, 1200.0, 0.7, 0.05)
                .g(0.7)
                .pan((key as f32 - 45.0) / 12.0)
        }
        42 | 44 => hiss(2, 8000.0, 0.8, 0.08)
            .partial(5400.0, 0.08, 0.05)
            .g(0.8)
            .choke(1)
            .pan(0.35),
        46 => hiss(2, 7500.0, 0.8, 0.6)
            .partial(5400.0, 0.08, 0.3)
            .g(0.5)
            .choke(1)
            .pan(0.35),
        49 | 57 | 52 | 55 => hiss(2, 4800.0, 0.6, if key == 55 { 1.0 } else { 2.2 })
            .partial(560.0, 0.06, 1.0)
            .g(0.55)
            .pan(-0.3),
        51 | 59 => hiss(2, 7000.0, 0.8, 1.6)
            .partial(4700.0, 0.12, 1.2)
            .g(0.45)
            .pan(0.4),
        53 => tone(2400.0, 1.2)
            .partial(3700.0, 0.6, 0.8)
            .noise(0.3, 2, 8000.0, 0.7, 0.4)
            .g(0.45),
        54 => hiss(1, 7500.0, 1.2, 0.25)
            .partial(6200.0, 0.1, 0.15)
            .g(1.0)
            .pan(-0.4),
        56 => DrumDef {
            wave: Wave::Square,
            ..tone(560.0, 0.25)
        }
        .partial(840.0, 0.7, 0.2)
        .g(0.35),
        58 => DrumDef {
            am: 25.0,
            ..hiss(1, 3000.0, 3.0, 0.9)
        }
        .g(0.6),
        60..=64 => tone(
            [400.0, 300.0, 330.0, 260.0, 190.0][(key - 60) as usize],
            0.25,
        )
        .sweep(1.5, 0.03)
        .noise(0.2, 1, 2000.0, 1.0, 0.03),
        65 | 66 => tone(if key == 65 { 380.0 } else { 260.0 }, 0.5)
            .noise(0.4, 1, 3500.0, 1.0, 0.2)
            .g(0.8),
        67 | 68 => DrumDef {
            wave: Wave::Square,
            ..tone(if key == 67 { 900.0 } else { 620.0 }, 0.25)
        }
        .g(0.3),
        69 | 70 | 82 => hiss(2, 6000.0, 0.8, if key == 69 { 0.12 } else { 0.07 })
            .g(0.5)
            .pan(0.25),
        71 | 72 => DrumDef {
            ..tone(
                if key == 71 { 2600.0 } else { 2300.0 },
                if key == 71 { 0.2 } else { 0.6 },
            )
        }
        .g(0.4),
        73 | 74 => DrumDef {
            am: 32.0,
            ..hiss(1, 3500.0, 2.0, if key == 73 { 0.15 } else { 0.45 })
        }
        .g(0.6),
        75 => tone(2500.0, 0.12).g(0.6),
        76 | 77 => tone(if key == 76 { 1200.0 } else { 900.0 }, 0.08)
            .partial(2600.0, 0.4, 0.04)
            .g(0.7),
        78 | 79 => tone(if key == 78 { 700.0 } else { 450.0 }, 0.3)
            .sweep(if key == 78 { 7.0 } else { -5.0 }, 0.2)
            .g(0.5),
        80 | 81 => tone(4100.0, if key == 80 { 0.2 } else { 2.5 })
            .partial(5900.0, 0.5, if key == 80 { 0.15 } else { 1.8 })
            .partial(7300.0, 0.3, if key == 80 { 0.1 } else { 1.2 })
            .g(0.4)
            .choke(2)
            .pan(0.45),
        83 => hiss(1, 9000.0, 3.0, 0.3).partial(7000.0, 0.2, 0.3).g(0.4),
        84 => tone(6000.0, 1.5).partial(7500.0, 0.6, 1.0).g(0.2),
        85 => hiss(1, 2400.0, 3.0, 0.06).g(0.8),
        86 | 87 => tone(hz(38.0) * 2.0, if key == 86 { 0.25 } else { 1.0 })
            .sweep(1.0, 0.05)
            .noise(0.2, 0, 800.0, 0.7, 0.05)
            .g(0.6)
            .choke(3)
            .pan(-0.2),
        _ => return None,
    })
}
