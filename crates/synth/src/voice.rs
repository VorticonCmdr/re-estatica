//! Voices: envelopes, state-variable filter, melodic voices and drum voices.
use crate::patches::{patch, DrumDef, OscKind, Patch};
use crate::tables::{level_for, read, tables};
use std::f32::consts::PI;

/// xorshift32 — deterministic, seedable noise.
#[derive(Clone, Copy, Debug)]
pub struct Rng(pub u32);
impl Rng {
    pub fn new(seed: u32) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9) | 1)
    }
    #[inline(always)]
    pub fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    /// Uniform in [-1, 1).
    #[inline(always)]
    pub fn bi(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
    }
    /// Uniform in [0, 1).
    #[inline(always)]
    pub fn uni(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 * (1.0 / 16_777_216.0)
    }
}

#[inline]
pub fn t60(time: f32, sr: f32) -> f32 {
    (-6.907_755 / (time.max(0.0005) * sr)).exp()
}

const OFF: u8 = 0;
const ATT: u8 = 1;
const DEC: u8 = 2;
const REL: u8 = 3;

#[derive(Clone, Copy, Debug, Default)]
pub struct Env {
    stage: u8,
    pub level: f32,
    a_inc: f32,
    d_coef: f32,
    s: f32,
    r_coef: f32,
}
impl Env {
    pub fn start(&mut self, p: &crate::patches::Adsr, sr: f32) {
        self.stage = ATT;
        self.level = 0.0;
        self.a_inc = 1.0 / (p.a.max(0.0005) * sr);
        self.d_coef = t60(p.d, sr);
        self.s = p.s;
        self.r_coef = t60(p.r, sr);
    }
    pub fn release(&mut self) {
        if self.stage != OFF {
            self.stage = REL;
        }
    }
    #[inline(always)]
    pub fn next(&mut self) -> f32 {
        match self.stage {
            ATT => {
                self.level += self.a_inc;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = DEC;
                }
            }
            DEC => self.level = self.s + (self.level - self.s) * self.d_coef,
            REL => self.level *= self.r_coef,
            _ => {}
        }
        self.level
    }
    /// Advance `n` samples at once (control-rate envelopes).
    pub fn advance(&mut self, n: usize) {
        match self.stage {
            ATT => {
                self.level += self.a_inc * n as f32;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = DEC;
                }
            }
            DEC => self.level = self.s + (self.level - self.s) * self.d_coef.powi(n as i32),
            REL => self.level *= self.r_coef.powi(n as i32),
            _ => {}
        }
    }
    /// Finished: released (or decayed with zero sustain) below −100 dB.
    pub fn done(&self) -> bool {
        match self.stage {
            OFF => true,
            REL => self.level < 1e-5,
            DEC => self.s == 0.0 && self.level < 1e-5,
            _ => false,
        }
    }
}

/// Topology-preserving state-variable filter (Simper), 12 dB/oct.
#[derive(Clone, Copy, Debug, Default)]
pub struct Svf {
    ic1: f32,
    ic2: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    k: f32,
}
impl Svf {
    pub fn set(&mut self, cut: f32, q: f32, sr: f32) {
        let g = (PI * (cut / sr).clamp(1e-5, 0.49)).tan();
        self.k = 1.0 / q.max(0.3);
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }
    pub fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }
    #[inline(always)]
    fn tick(&mut self, x: f32) -> (f32, f32) {
        let v3 = x - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v1, v2)
    }
    #[inline(always)]
    pub fn lp(&mut self, x: f32) -> f32 {
        self.tick(x).1
    }
    /// Band-pass normalised to unity gain at the centre frequency.
    #[inline(always)]
    pub fn bp(&mut self, x: f32) -> f32 {
        self.k * self.tick(x).0
    }
    #[inline(always)]
    pub fn hp(&mut self, x: f32) -> f32 {
        let (v1, v2) = self.tick(x);
        x - self.k * v1 - v2
    }
    pub fn flush(&mut self) {
        if self.ic1.abs() < 1e-20 {
            self.ic1 = 0.0;
        }
        if self.ic2.abs() < 1e-20 {
            self.ic2 = 0.0;
        }
    }
}

/// Fast sine for LFOs; `x` in cycles.
#[inline]
pub fn lfo_sin(x: f32) -> f32 {
    read(tables().sine(), x - x.floor())
}

pub fn key_hz(key: f32) -> f32 {
    440.0 * 2f32.powf((key - 69.0) / 12.0)
}

/// Channel-level inputs a voice reads each segment.
pub struct Ctx {
    pub sr: f32,
    /// Pitch bend in cents.
    pub bend: f32,
    /// Modulation wheel 0..1.
    pub modw: f32,
}

pub struct Voice {
    pub active: bool,
    pub ch: u8,
    pub key: u8,
    pub id: u32,
    pub age: u64,
    /// Key still down (not yet note-off).
    pub held: bool,
    /// Note-off arrived while the sustain pedal was down.
    pub pedal: bool,
    pub patch: &'static Patch,
    amp: f32,
    base_inc: [f32; 4],
    phase: [f32; 4],
    mphase: [f32; 4],
    env1: Env,
    env2: Env,
    fenv: Env,
    svf: Svf,
    svf2: Svf,
    base_cut: f32,
    bend: f32,
    t: f32,
    lfo: f32,
    tlfo: f32,
    rng: Rng,
    has2: bool,
    kill: f32,
    kill_step: f32,
}

impl Default for Voice {
    fn default() -> Self {
        Voice {
            active: false,
            ch: 0,
            key: 0,
            id: 0,
            age: 0,
            held: false,
            pedal: false,
            patch: patch(0),
            amp: 0.0,
            base_inc: [0.0; 4],
            phase: [0.0; 4],
            mphase: [0.0; 4],
            env1: Env::default(),
            env2: Env::default(),
            fenv: Env::default(),
            svf: Svf::default(),
            svf2: Svf::default(),
            base_cut: 1000.0,
            bend: 0.0,
            t: 0.0,
            lfo: 0.0,
            tlfo: 0.0,
            rng: Rng::new(1),
            has2: false,
            kill: 1.0,
            kill_step: 0.0,
        }
    }
}

impl Voice {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        &mut self,
        p: &'static Patch,
        ch: u8,
        key: u8,
        vel: u8,
        id: u32,
        age: u64,
        bend: f32,
        sr: f32,
        rng: &mut Rng,
    ) {
        self.active = true;
        self.ch = ch;
        self.key = key;
        self.id = id;
        self.age = age;
        self.held = true;
        self.pedal = false;
        self.patch = p;
        let v = vel as f32 / 127.0;
        self.amp = v.powf(p.velexp) * p.gain;
        let random_phase = p.amp.a > 0.02;
        self.has2 = false;
        for i in 0..p.n {
            let o = &p.osc[i];
            let f = key_hz(key as f32 + o.semi) * 2f32.powf(o.cents / 1200.0);
            self.base_inc[i] = f / sr;
            self.phase[i] = if random_phase { rng.uni() } else { 0.0 };
            self.mphase[i] = 0.0;
            self.has2 |= o.env2;
        }
        self.env1.start(&p.amp, sr);
        self.env2.start(&p.amp2, sr);
        self.fenv.start(&p.fenv, sr);
        self.svf.reset();
        self.svf2.reset();
        self.base_cut = p.cut
            * 2f32.powf(p.kt * (key as f32 - 60.0) / 12.0 + p.cvel * (vel as f32 - 96.0) / 64.0);
        self.bend = bend;
        self.t = 0.0;
        self.lfo = rng.uni();
        self.tlfo = rng.uni();
        self.rng = Rng::new(rng.next_u32());
        self.kill = 1.0;
        self.kill_step = 0.0;
    }

    pub fn release(&mut self) {
        self.held = false;
        self.env1.release();
        self.env2.release();
        self.fenv.release();
    }

    /// Fade out over `seconds` (voice stealing / tune change) and free.
    pub fn kill(&mut self, seconds: f32, sr: f32) {
        if self.kill_step == 0.0 {
            self.kill_step = 1.0 / (seconds * sr).max(1.0);
        }
    }
    pub fn killing(&self) -> bool {
        self.kill_step > 0.0
    }
    pub fn releasing(&self) -> bool {
        !self.held && !self.pedal
    }
    /// Rough current amplitude (for stealing decisions).
    pub fn level(&self) -> f32 {
        let l = if self.has2 {
            self.env1.level.max(self.env2.level)
        } else {
            self.env1.level
        };
        l * self.amp * self.kill
    }

    /// Add `out.len()` samples of this voice into `out`. `s1`/`s2` are scratch (≥ out.len()).
    pub fn render(&mut self, out: &mut [f32], cx: &Ctx, s1: &mut [f32], s2: &mut [f32]) {
        let n = out.len();
        if n == 0 || !self.active {
            return;
        }
        let p = self.patch;
        let sr = cx.sr;
        let dt = n as f32 / sr;
        // ── control rate ──
        let a = 1.0 - (-(n as f32) / (0.004 * sr)).exp();
        self.bend += (cx.bend - self.bend) * a;
        let (vr, vd, vdel) = p.vib;
        let depth = vd * ((self.t - vdel) / 0.5).clamp(0.0, 1.0) + cx.modw * 35.0;
        let vib = if depth > 0.0 {
            depth * lfo_sin(self.lfo)
        } else {
            0.0
        };
        self.lfo = (self.lfo + vr * dt).fract();
        let pe = if p.pitch.0 != 0.0 {
            p.pitch.0 * 100.0 * (-6.9 * self.t / p.pitch.1).exp()
        } else {
            0.0
        };
        let fac = 2f32.powf((self.bend + vib + pe) / 1200.0);
        let cut = if p.famt != 0.0 {
            self.base_cut * 2f32.powf(p.famt * self.fenv.level)
        } else {
            self.base_cut
        };
        let four = p.poles == 4;
        if four {
            // 4th-order: a gentle first stage, the patch resonance on the second
            self.svf.set(cut.clamp(20.0, 0.45 * sr), 0.6, sr);
            self.svf2.set(cut.clamp(20.0, 0.45 * sr), p.q, sr);
        } else {
            self.svf.set(cut.clamp(20.0, 0.45 * sr), p.q, sr);
        }
        self.fenv.advance(n);
        let trem = if p.trem.1 > 0.0 {
            let t = 1.0 - p.trem.1 * 0.5 * (1.0 + lfo_sin(self.tlfo));
            self.tlfo = (self.tlfo + p.trem.0 * dt).fract();
            t
        } else {
            1.0
        };
        let t_now = self.t;
        self.t += dt;
        // ── oscillators ──
        let s1 = &mut s1[..n];
        let s2 = &mut s2[..n];
        s1.fill(0.0);
        if self.has2 {
            s2.fill(0.0);
        }
        let tb = tables();
        for i in 0..p.n {
            let o = &p.osc[i];
            let buf: &mut [f32] = if o.env2 { &mut *s2 } else { &mut *s1 };
            let inc = self.base_inc[i] * fac;
            let lvl = o.level;
            match o.kind {
                OscKind::Wave(wv) => {
                    if inc >= 0.5 {
                        continue;
                    }
                    let t = tb.level(wv, level_for(inc));
                    let mut ph = self.phase[i];
                    for x in buf.iter_mut() {
                        *x += read(t, ph) * lvl;
                        ph += inc;
                        if ph >= 1.0 {
                            ph -= 1.0;
                        }
                    }
                    self.phase[i] = ph;
                }
                OscKind::Fm {
                    ratio,
                    index,
                    decay,
                    floor,
                } => {
                    if inc >= 0.5 {
                        continue;
                    }
                    let minc = inc * ratio;
                    let mut idx = index * (floor + (1.0 - floor) * (-6.9 * t_now / decay).exp());
                    // keep sidebands below Nyquist
                    idx = idx.min((0.45 / minc.max(1e-9) - 1.5).max(0.0));
                    let k = idx / (2.0 * PI);
                    let sine = tb.sine();
                    let (mut pc, mut pm) = (self.phase[i], self.mphase[i]);
                    for x in buf.iter_mut() {
                        let q = pc + k * read(sine, pm);
                        *x += read(sine, q - q.floor()) * lvl;
                        pc += inc;
                        if pc >= 1.0 {
                            pc -= 1.0;
                        }
                        pm += minc;
                        if pm >= 1.0 {
                            pm -= pm.floor();
                        }
                    }
                    self.phase[i] = pc;
                    self.mphase[i] = pm;
                }
                OscKind::Noise => {
                    for x in buf.iter_mut() {
                        *x += self.rng.bi() * lvl;
                    }
                }
            }
        }
        // ── envelopes, filter, gain ──
        let g = self.amp * trem;
        // amplitude envelopes into `s1`
        if self.has2 {
            for i in 0..n {
                s1[i] = s1[i] * self.env1.next() + s2[i] * self.env2.next();
            }
        } else {
            for x in s1.iter_mut() {
                *x *= self.env1.next();
            }
        }
        if four {
            for x in s1.iter_mut() {
                *x = self.svf2.lp(self.svf.lp(*x));
            }
            self.svf2.flush();
        } else {
            for x in s1.iter_mut() {
                *x = self.svf.lp(*x);
            }
        }
        if self.kill_step > 0.0 {
            for i in 0..n {
                self.kill = (self.kill - self.kill_step).max(0.0);
                out[i] += s1[i] * g * self.kill;
            }
        } else {
            for i in 0..n {
                out[i] += s1[i] * g;
            }
        }
        self.svf.flush();
        if (self.env1.done() && (!self.has2 || self.env2.done())) || self.kill <= 0.0 {
            self.active = false;
        }
    }
}

pub struct DrumVoice {
    pub active: bool,
    pub key: u8,
    pub age: u64,
    pub def: DrumDef,
    phase: [f32; 3],
    inc: [f32; 3],
    lvl: [f32; 3],
    coef: [f32; 3],
    nlev: f32,
    ncoef: f32,
    natt: f32,
    svf: Svf,
    rng: Rng,
    t: f32,
    amp: f32,
    gl: f32,
    gr: f32,
    kill: f32,
    kill_step: f32,
}

impl Default for DrumVoice {
    fn default() -> Self {
        DrumVoice {
            active: false,
            key: 0,
            age: 0,
            def: crate::patches::drum(crate::patches::Kit::Standard, 38).unwrap(),
            phase: [0.0; 3],
            inc: [0.0; 3],
            lvl: [0.0; 3],
            coef: [0.0; 3],
            nlev: 0.0,
            ncoef: 0.0,
            natt: 0.0,
            svf: Svf::default(),
            rng: Rng::new(1),
            t: 0.0,
            amp: 0.0,
            gl: 0.0,
            gr: 0.0,
            kill: 1.0,
            kill_step: 0.0,
        }
    }
}

impl DrumVoice {
    pub fn start(&mut self, def: DrumDef, key: u8, vel: u8, age: u64, sr: f32, rng: &mut Rng) {
        self.active = true;
        self.key = key;
        self.age = age;
        self.def = def;
        for i in 0..3 {
            let (f, l, d) = def.tones[i];
            let f = if def.keyed { key_hz(key as f32) * f } else { f };
            self.phase[i] = 0.0;
            self.inc[i] = f / sr;
            self.lvl[i] = if i < def.nt { l } else { 0.0 };
            self.coef[i] = t60(d, sr);
        }
        self.nlev = if def.nattack > 0.0 { 0.0 } else { def.noise };
        self.natt = if def.nattack > 0.0 {
            def.noise / (def.nattack * sr)
        } else {
            0.0
        };
        self.ncoef = t60(def.ndecay, sr);
        self.svf.reset();
        self.svf.set(def.nfreq.min(0.45 * sr), def.nq, sr);
        self.rng = Rng::new(rng.next_u32());
        self.t = 0.0;
        self.amp = (vel as f32 / 127.0).powf(1.5) * def.gain;
        let th = (def.pan.clamp(-1.0, 1.0) + 1.0) * PI / 4.0;
        self.gl = th.cos() * std::f32::consts::SQRT_2;
        self.gr = th.sin() * std::f32::consts::SQRT_2;
        self.kill = 1.0;
        self.kill_step = 0.0;
    }
    pub fn kill(&mut self, seconds: f32, sr: f32) {
        if self.kill_step == 0.0 {
            self.kill_step = 1.0 / (seconds * sr).max(1.0);
        }
    }
    /// Add into the rhythm channel's stereo buffers.
    pub fn render(&mut self, l: &mut [f32], r: &mut [f32], sr: f32, scratch: &mut [f32]) {
        let n = l.len();
        if n == 0 || !self.active {
            return;
        }
        let d = &self.def;
        let dt = n as f32 / sr;
        let fac = if d.sweep.0 != 0.0 {
            2f32.powf(d.sweep.0 * (-6.9 * self.t / d.sweep.1).exp() / 12.0)
        } else {
            1.0
        };
        let am = if d.am > 0.0 {
            let s = 0.5 + 0.5 * lfo_sin(d.am * self.t);
            s * s
        } else {
            1.0
        };
        self.t += dt;
        let buf = &mut scratch[..n];
        buf.fill(0.0);
        let tb = tables();
        let mut alive = false;
        for i in 0..d.nt {
            if self.lvl[i] < 1e-5 {
                continue;
            }
            alive = true;
            let inc = self.inc[i] * fac;
            if inc >= 0.5 {
                self.lvl[i] = 0.0;
                continue;
            }
            let t = tb.level(d.wave, level_for(inc));
            let (mut ph, mut lv, c) = (self.phase[i], self.lvl[i], self.coef[i]);
            for x in buf.iter_mut() {
                *x += read(t, ph) * lv;
                lv *= c;
                ph += inc;
                if ph >= 1.0 {
                    ph -= 1.0;
                }
            }
            self.phase[i] = ph;
            self.lvl[i] = lv;
        }
        if self.nlev > 1e-5 || self.natt > 0.0 {
            alive = true;
            let mode = d.nmode;
            for x in buf.iter_mut() {
                if self.natt > 0.0 {
                    self.nlev += self.natt;
                    if self.nlev >= d.noise {
                        self.nlev = d.noise;
                        self.natt = 0.0;
                    }
                } else {
                    self.nlev *= self.ncoef;
                }
                let w = self.rng.bi();
                let y = match mode {
                    0 => self.svf.lp(w),
                    1 => self.svf.bp(w),
                    _ => self.svf.hp(w),
                };
                *x += y * self.nlev * am;
            }
            self.svf.flush();
        }
        let (gl, gr) = (self.gl * self.amp, self.gr * self.amp);
        for i in 0..n {
            let mut x = buf[i];
            if self.kill_step > 0.0 {
                self.kill = (self.kill - self.kill_step).max(0.0);
                x *= self.kill;
            }
            l[i] += x * gl;
            r[i] += x * gr;
        }
        if !alive || self.kill <= 0.0 {
            self.active = false;
        }
    }
}
