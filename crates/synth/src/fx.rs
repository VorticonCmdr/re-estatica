//! Music-bus effects: stereo FDN reverb, chorus, ping-pong echo, DC/rumble high-pass and a
//! look-ahead peak limiter with a soft-clip ceiling.
use crate::voice::lfo_sin;

#[inline]
fn flush(x: f32) -> f32 {
    if x.abs() < 1e-20 {
        0.0
    } else {
        x
    }
}

struct Delay {
    buf: Vec<f32>,
    pos: usize,
}
impl Delay {
    fn new(len: usize) -> Self {
        Delay {
            buf: vec![0.0; len.max(2)],
            pos: 0,
        }
    }
    #[inline(always)]
    fn read(&self, d: usize) -> f32 {
        let n = self.buf.len();
        self.buf[(self.pos + n - d.min(n - 1)) % n]
    }
    /// Fractional read `d` samples back (1 ≤ d < len − 1).
    #[inline(always)]
    fn readf(&self, d: f32) -> f32 {
        let n = self.buf.len();
        let i = d as usize;
        let f = d - i as f32;
        let a = self.buf[(self.pos + n - i) % n];
        let b = self.buf[(self.pos + n - i - 1) % n];
        a + (b - a) * f
    }
    #[inline(always)]
    fn write(&mut self, x: f32) {
        self.pos += 1;
        if self.pos == self.buf.len() {
            self.pos = 0;
        }
        self.buf[self.pos] = x;
    }
    fn clear(&mut self) {
        self.buf.iter_mut().for_each(|x| *x = 0.0);
    }
}

/// Schroeder all-pass diffuser.
struct Allpass {
    d: Delay,
    len: usize,
    g: f32,
}
impl Allpass {
    fn new(len: usize, g: f32) -> Self {
        Allpass {
            d: Delay::new(len + 1),
            len,
            g,
        }
    }
    #[inline(always)]
    fn tick(&mut self, x: f32) -> f32 {
        let z = self.d.read(self.len);
        let v = x + self.g * z;
        self.d.write(flush(v));
        z - self.g * v
    }
}

/// 8-line feedback delay network with Hadamard mixing and per-line damping.
pub struct Reverb {
    lines: Vec<Delay>,
    len: [usize; 8],
    /// Slow delay modulation (breaks up metallic modes): phase, increment, depth (samples).
    mph: [f32; 8],
    minc: [f32; 8],
    mdepth: f32,
    g: [f32; 8],
    lp: [f32; 8],
    damp: f32,
    pre_l: Delay,
    pre_r: Delay,
    pre: usize,
    ap_l: [Allpass; 4],
    ap_r: [Allpass; 4],
}

impl Reverb {
    pub fn new(sr: f32, t60: f32) -> Self {
        const MS: [f32; 8] = [53.3, 59.9, 67.1, 75.7, 86.3, 94.1, 109.7, 124.9];
        let mut len = [0usize; 8];
        let mut g = [0f32; 8];
        for i in 0..8 {
            len[i] = (MS[i] * 0.001 * sr) as usize;
            g[i] = 10f32.powf(-3.0 * len[i] as f32 / (t60 * sr));
        }
        let ms = |m: f32| ((m * 0.001 * sr) as usize).max(1);
        let mdepth = 0.0008 * sr;
        Reverb {
            lines: len
                .iter()
                .map(|&l| Delay::new(l + mdepth as usize + 4))
                .collect(),
            len,
            mph: std::array::from_fn(|i| i as f32 / 8.0),
            minc: std::array::from_fn(|i| (0.13 + 0.11 * i as f32) / sr),
            mdepth,
            g,
            lp: [0.0; 8],
            // one-pole damping ≈ 4.5 kHz in the loop
            damp: (-2.0 * std::f32::consts::PI * 4500.0 / sr).exp(),
            pre_l: Delay::new(ms(25.0) + 1),
            pre_r: Delay::new(ms(25.0) + 1),
            pre: ms(22.0),
            ap_l: [
                Allpass::new(ms(4.77), 0.65),
                Allpass::new(ms(3.59), 0.65),
                Allpass::new(ms(12.73), 0.55),
                Allpass::new(ms(9.31), 0.55),
            ],
            ap_r: [
                Allpass::new(ms(5.13), 0.65),
                Allpass::new(ms(3.17), 0.65),
                Allpass::new(ms(11.97), 0.55),
                Allpass::new(ms(8.63), 0.55),
            ],
        }
    }
    #[inline]
    pub fn tick(&mut self, il: f32, ir: f32) -> (f32, f32) {
        self.pre_l.write(il);
        self.pre_r.write(ir);
        let mut xl = self.pre_l.read(self.pre);
        let mut xr = self.pre_r.read(self.pre);
        for a in &mut self.ap_l {
            xl = a.tick(xl);
        }
        for a in &mut self.ap_r {
            xr = a.tick(xr);
        }
        let mut o = [0f32; 8];
        for i in 0..8 {
            self.mph[i] += self.minc[i];
            if self.mph[i] >= 1.0 {
                self.mph[i] -= 1.0;
            }
            let d = self.len[i] as f32 + self.mdepth * lfo_sin(self.mph[i]);
            let y = self.lines[i].readf(d);
            self.lp[i] = flush(y + (self.lp[i] - y) * self.damp);
            o[i] = self.lp[i];
        }
        let out_l = o[0] - o[2] + o[4] - o[6];
        let out_r = o[1] - o[3] + o[5] - o[7];
        // fast Walsh–Hadamard transform (orthogonal after 1/√8)
        let mut h = o;
        let mut s = 1;
        while s < 8 {
            let mut i = 0;
            while i < 8 {
                for j in i..i + s {
                    let (a, b) = (h[j], h[j + s]);
                    h[j] = a + b;
                    h[j + s] = a - b;
                }
                i += 2 * s;
            }
            s *= 2;
        }
        const NORM: f32 = 0.353_553_4;
        for i in 0..8 {
            let inp = if i % 2 == 0 { xl } else { xr };
            self.lines[i].write(flush(h[i] * NORM * self.g[i] + inp));
        }
        (out_l * 0.5, out_r * 0.5)
    }
    pub fn clear(&mut self) {
        self.lines.iter_mut().for_each(Delay::clear);
        self.lp = [0.0; 8];
        self.mph = std::array::from_fn(|i| i as f32 / 8.0);
        self.pre_l.clear();
        self.pre_r.clear();
        for a in self.ap_l.iter_mut().chain(self.ap_r.iter_mut()) {
            a.d.clear();
        }
    }
}

/// Stereo chorus: mono in, two modulated taps per side in quadrature.
pub struct Chorus {
    d: Delay,
    phase: f32,
    rate: f32,
    base: f32,
    depth: f32,
}
impl Chorus {
    pub fn new(sr: f32) -> Self {
        Chorus {
            d: Delay::new((0.04 * sr) as usize),
            phase: 0.0,
            rate: 0.45 / sr,
            base: 0.012 * sr,
            depth: 0.0035 * sr,
        }
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> (f32, f32) {
        self.d.write(x);
        let p = self.phase;
        self.phase += self.rate;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        let tap = |off: f32, scale: f32, d: &Delay, base: f32, depth: f32| {
            d.readf(base * scale + depth * lfo_sin(p + off))
        };
        let l = tap(0.0, 1.0, &self.d, self.base, self.depth)
            + tap(0.5, 1.37, &self.d, self.base, self.depth);
        let r = tap(0.25, 1.0, &self.d, self.base, self.depth)
            + tap(0.75, 1.29, &self.d, self.base, self.depth);
        (l * 0.5, r * 0.5)
    }
    pub fn clear(&mut self) {
        self.d.clear();
        self.phase = 0.0;
    }
}

/// Ping-pong echo with damping (≈ 0.38 s / 0.57 s).
pub struct Echo {
    l: Delay,
    r: Delay,
    dl: usize,
    dr: usize,
    lp_l: f32,
    lp_r: f32,
    damp: f32,
    fb: f32,
}
impl Echo {
    pub fn new(sr: f32) -> Self {
        let dl = (0.38 * sr) as usize;
        let dr = (0.57 * sr) as usize;
        Echo {
            l: Delay::new(dl + 2),
            r: Delay::new(dr + 2),
            dl,
            dr,
            lp_l: 0.0,
            lp_r: 0.0,
            damp: (-2.0 * std::f32::consts::PI * 3000.0 / sr).exp(),
            fb: 0.42,
        }
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> (f32, f32) {
        let yl = self.l.read(self.dl);
        let yr = self.r.read(self.dr);
        self.lp_l = flush(yl + (self.lp_l - yl) * self.damp);
        self.lp_r = flush(yr + (self.lp_r - yr) * self.damp);
        self.l.write(x + self.lp_r * self.fb);
        self.r.write(self.lp_l * self.fb);
        (yl, yr)
    }
    pub fn clear(&mut self) {
        self.l.clear();
        self.r.clear();
        self.lp_l = 0.0;
        self.lp_r = 0.0;
    }
}

/// 2nd-order Butterworth high-pass (rumble / DC), stereo.
pub struct Hpf {
    b: [f32; 3],
    a: [f32; 2],
    z: [[f32; 2]; 2],
}
impl Hpf {
    pub fn new(fc: f32, sr: f32) -> Self {
        let w = 2.0 * std::f32::consts::PI * fc / sr;
        let (s, c) = w.sin_cos();
        let alpha = s * std::f32::consts::FRAC_1_SQRT_2; // sin(w) / (2·Q), Q = 1/√2
        let a0 = 1.0 + alpha;
        Hpf {
            b: [(1.0 + c) / 2.0 / a0, -(1.0 + c) / a0, (1.0 + c) / 2.0 / a0],
            a: [-2.0 * c / a0, (1.0 - alpha) / a0],
            z: [[0.0; 2]; 2],
        }
    }
    #[inline]
    pub fn tick(&mut self, ch: usize, x: f32) -> f32 {
        // transposed direct form II
        let z = &mut self.z[ch];
        let y = self.b[0] * x + z[0];
        z[0] = flush(self.b[1] * x - self.a[0] * y + z[1]);
        z[1] = flush(self.b[2] * x - self.a[1] * y);
        y
    }
    pub fn clear(&mut self) {
        self.z = [[0.0; 2]; 2];
    }
}

/// Feed-forward RMS compressor evaluated once per chunk (gain is ramped linearly by the caller).
pub struct Compressor {
    env: f32,
    att: f32,
    rel: f32,
    thr: f32,
    slope: f32,
    g: f32,
}
impl Compressor {
    pub fn new(sr: f32, chunk: usize, thr_db: f32, ratio: f32) -> Self {
        let per = |t: f32| 1.0 - (-(chunk as f32) / (t * sr)).exp();
        Compressor {
            env: 0.0,
            att: per(0.015),
            rel: per(0.4),
            thr: thr_db,
            slope: 1.0 - 1.0 / ratio,
            g: 1.0,
        }
    }
    /// Returns (gain at chunk start, gain at chunk end).
    pub fn process(&mut self, l: &[f32], r: &[f32]) -> (f32, f32) {
        let ms = l
            .iter()
            .zip(r)
            .map(|(a, b)| 0.5 * (a * a + b * b))
            .sum::<f32>()
            / l.len().max(1) as f32;
        let c = if ms > self.env { self.att } else { self.rel };
        self.env = flush(self.env + (ms - self.env) * c);
        let db = 10.0 * self.env.max(1e-12).log10();
        let target = if db > self.thr {
            10f32.powf(-(db - self.thr) * self.slope / 20.0)
        } else {
            1.0
        };
        let g0 = self.g;
        self.g = target;
        (g0, target)
    }
    pub fn clear(&mut self) {
        self.env = 0.0;
        self.g = 1.0;
    }
}

/// Look-ahead peak limiter (threshold `thr`) followed by a soft clipper that never exceeds `ceil`.
pub struct Limiter {
    dl: Delay,
    dr: Delay,
    look: usize,
    held: f32,
    hold: usize,
    g: f32,
    att: f32,
    rel: f32,
    pub thr: f32,
    pub ceil: f32,
    /// Smallest gain applied since the last reset (diagnostics).
    pub min_gain: f32,
}
impl Limiter {
    pub fn new(sr: f32, thr: f32, ceil: f32) -> Self {
        let look = ((0.0015 * sr) as usize).max(4);
        Limiter {
            dl: Delay::new(look + 2),
            dr: Delay::new(look + 2),
            look,
            held: 0.0,
            hold: 0,
            g: 1.0,
            att: 1.0 - (-5.0 / look as f32).exp(),
            rel: 1.0 - (-1.0 / (0.25 * sr)).exp(),
            thr,
            ceil,
            min_gain: 1.0,
        }
    }
    #[inline]
    fn soft(&self, x: f32) -> f32 {
        let k = self.thr;
        let a = x.abs();
        if a <= k {
            x
        } else {
            let r = self.ceil - k;
            let y = k + r * ((a - k) / r).tanh();
            y.copysign(x)
        }
    }
    #[inline]
    pub fn tick(&mut self, l: f32, r: f32) -> (f32, f32) {
        let pk = l.abs().max(r.abs());
        if pk >= self.held {
            self.held = pk;
            self.hold = self.look + 1;
        } else if self.hold > 0 {
            self.hold -= 1;
        } else {
            self.held = pk.max(self.held * 0.9995);
        }
        let target = if self.held > self.thr {
            self.thr / self.held
        } else {
            1.0
        };
        let c = if target < self.g { self.att } else { self.rel };
        self.g += (target - self.g) * c;
        if self.g < self.min_gain {
            self.min_gain = self.g;
        }
        self.dl.write(l);
        self.dr.write(r);
        let yl = self.dl.read(self.look) * self.g;
        let yr = self.dr.read(self.look) * self.g;
        (self.soft(yl), self.soft(yr))
    }
    pub fn clear(&mut self) {
        self.dl.clear();
        self.dr.clear();
        self.held = 0.0;
        self.hold = 0;
        self.g = 1.0;
    }
}
