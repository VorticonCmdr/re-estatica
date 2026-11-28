//! Music synthesiser for Ecstatica's "Sound Images" sequences.
//!
//! Contract used by the engine (keep these signatures stable):
//!   let mut p = MusicPlayer::new();
//!   p.play(tune, looping);          // replaces whatever is playing
//!   p.fade_out(seconds); p.stop();
//!   p.render(out, sample_rate);     // ADDS interleaved stereo f32 into `out`
//!
//! Pure Rust, no dependencies, no `unsafe`. Internally everything runs in fixed 32-frame
//! chunks on a global sample grid (events are applied at their exact sample inside a chunk), so
//! the output is bit-identical whatever block sizes `render` is called with. See README.md.
#![forbid(unsafe_code)]
use ecstatica_formats::music::{Control, ControlKind, Tune};

mod fx;
pub mod patches;
pub mod tables;
mod voice;

use fx::{Chorus, Compressor, Echo, Hpf, Limiter, Reverb};
use patches::{drum, patch, Formant, Kit};
use voice::{Ctx, DrumVoice, Rng, Svf, Voice};

/// Internal processing quantum (frames).
pub const CHUNK: usize = 32;
/// Melodic voices sounding at once (the SCC-1 had 24); further notes steal.
pub const POLYPHONY: usize = 32;
const VOICE_SLOTS: usize = POLYPHONY + 8;
const DRUM_SLOTS: usize = 16;
/// Output ceiling of the music bus before master volume (−3 dBFS).
pub const CEILING: f32 = 0.707_946;
/// Limiter threshold (−4 dBFS); the soft clipper saturates between this and [`CEILING`].
const THRESHOLD: f32 = 0.630_957;
/// Bus gain in front of the limiter (calibrated so typical tunes rarely touch it).
const MASTER: f32 = 0.56;
/// Gentle RMS bus compression (dBFS, ratio) ahead of the limiter evens out dense passages.
const COMP_THRESHOLD_DB: f32 = -20.0;
const COMP_RATIO: f32 = 2.5;
const REVERB_SEND: f32 = 0.42;
const REVERB_T60: f32 = 2.8;
const CHORUS_SEND: f32 = 0.7;
const ECHO_SEND: f32 = 0.6;
/// Default noise seed.
pub const DEFAULT_SEED: u32 = 0x00EC_57A7;

#[derive(Clone, Copy, Debug)]
enum Ev {
    Off { id: u32 },
    Ctl(Control),
    On { ch: u8, key: u8, vel: u8, id: u32 },
}

#[derive(Clone, Copy, Debug)]
struct Event {
    tick: u32,
    ord: u8,
    ev: Ev,
}

struct Seq {
    events: Vec<Event>,
    idx: usize,
    /// Tick position at the start of the current chunk (may go negative after a loop wrap).
    pos: f64,
    ticks: u32,
    looping: bool,
    tick_seconds: f64,
    running: bool,
    loops: u32,
}

impl Seq {
    fn new(t: &Tune, looping: bool) -> Option<Seq> {
        if t.ticks == 0 {
            return None;
        }
        let ticks = t.ticks;
        let mut events = Vec::with_capacity(t.notes.len() * 2 + t.controls.len());
        for c in &t.controls {
            events.push(Event {
                tick: c.t.min(ticks),
                ord: 1,
                ev: Ev::Ctl(*c),
            });
        }
        for (i, n) in t.notes.iter().enumerate() {
            if n.t >= ticks {
                continue;
            }
            let id = i as u32 + 1;
            events.push(Event {
                tick: n.t,
                ord: 2,
                ev: Ev::On {
                    ch: n.ch & 15,
                    key: n.key & 127,
                    vel: n.vel.min(127),
                    id,
                },
            });
            events.push(Event {
                tick: n.t.saturating_add(n.d.max(1)).min(ticks),
                ord: 0,
                ev: Ev::Off { id },
            });
        }
        // note-offs before controls before note-ons on the same tick; stable otherwise
        events.sort_by_key(|e| (e.tick, e.ord));
        Some(Seq {
            events,
            idx: 0,
            pos: 0.0,
            ticks,
            looping,
            tick_seconds: t.tick_seconds(),
            running: true,
            loops: 0,
        })
    }
    /// Tick of the next thing to happen (an event, or the end of the tune).
    fn next_tick(&self) -> u32 {
        self.events
            .get(self.idx)
            .map_or(self.ticks, |e| e.tick.min(self.ticks))
    }
}

#[derive(Clone, Copy, Debug)]
struct Channel {
    program: u8,
    vol: u8,
    expr: u8,
    pan: u8,
    bend: f32,
    rev: u8,
    cho: u8,
    modw: u8,
    sustain: bool,
    /// Current mix gains: dry L, dry R, reverb L, reverb R, chorus, echo.
    g: [f32; 6],
    fmt: [Svf; 3],
}

impl Channel {
    fn gs_reset() -> Channel {
        let mut c = Channel {
            program: 0,
            vol: 100,
            expr: 127,
            pan: 64,
            bend: 0.0,
            rev: 40,
            cho: 0,
            modw: 0,
            sustain: false,
            g: [0.0; 6],
            fmt: [Svf::default(); 3],
        };
        c.g = c.targets(false, false);
        c
    }
    fn targets(&self, drums: bool, dry_only: bool) -> [f32; 6] {
        let v = (self.vol as f32 / 127.0).powi(2) * (self.expr as f32 / 127.0).powi(2);
        let p = ((self.pan as f32 - 64.0) / 63.0).clamp(-1.0, 1.0);
        let th = (p + 1.0) * std::f32::consts::FRAC_PI_4;
        let (mut gl, mut gr) = (th.cos() * v, th.sin() * v);
        if drums {
            // drum voices are already panned per instrument: channel pan acts as balance
            gl *= std::f32::consts::SQRT_2;
            gr *= std::f32::consts::SQRT_2;
        }
        if dry_only {
            return [gl, gr, 0.0, 0.0, 0.0, 0.0];
        }
        let (pc, pe) = if drums {
            (0.0, 0.0)
        } else {
            let p = patch(self.program);
            (p.chorus, p.echo)
        };
        let rs = self.rev as f32 / 127.0 * REVERB_SEND;
        let cs = (self.cho as f32 / 127.0 + 0.5 * pc).min(1.0) * CHORUS_SEND * v;
        [gl, gr, gl * rs, gr * rs, cs, pe * ECHO_SEND * v]
    }
}

/// Rate-dependent bus processing.
struct Bus {
    reverb: Reverb,
    chorus: Chorus,
    echo: Echo,
    hpf: Hpf,
    comp: Compressor,
    limiter: Limiter,
}
impl Bus {
    fn new(sr: f32) -> Bus {
        Bus {
            reverb: Reverb::new(sr, REVERB_T60),
            chorus: Chorus::new(sr),
            echo: Echo::new(sr),
            hpf: Hpf::new(28.0, sr),
            comp: Compressor::new(sr, CHUNK, COMP_THRESHOLD_DB, COMP_RATIO),
            limiter: Limiter::new(sr, THRESHOLD, CEILING),
        }
    }
    fn clear(&mut self) {
        self.reverb.clear();
        self.chorus.clear();
        self.echo.clear();
        self.hpf.clear();
        self.comp.clear();
        self.limiter.clear();
    }
}

pub struct MusicPlayer {
    seq: Option<Seq>,
    sr: u32,
    voices: Vec<Voice>,
    drums: Vec<DrumVoice>,
    ch: [Channel; 16],
    bus: Option<Bus>,
    out: [f32; CHUNK * 2],
    out_pos: usize,
    seed: u32,
    rng: Rng,
    age: u64,
    volume: f32,
    vol_cur: f32,
    fade_len: f32,
    fade_pos: f32,
    gate: f32,
    gate_step: f32,
    idle: bool,
    quiet: u32,
    tempo_scale: f64,
    dry_only: bool,
    chbuf: [[f32; CHUNK]; 16],
    /// Channel buffers written during the current chunk (cleared lazily at the next one).
    used: [bool; 16],
    dl: [f32; CHUNK],
    dr: [f32; CHUNK],
    s1: [f32; CHUNK],
    s2: [f32; CHUNK],
    peak: f32,
}

impl Default for MusicPlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl MusicPlayer {
    pub fn new() -> Self {
        Self::with_seed(DEFAULT_SEED)
    }
    /// Player whose noise sources (breath, drums, phase scatter) derive from `seed`. Every
    /// `play` restarts the generator, so a tune always renders identically.
    pub fn with_seed(seed: u32) -> Self {
        // build the shared tables now rather than inside the first audio callback
        let _ = tables::tables();
        let _ = patch(0);
        MusicPlayer {
            seq: None,
            sr: 0,
            voices: (0..VOICE_SLOTS).map(|_| Voice::default()).collect(),
            drums: (0..DRUM_SLOTS).map(|_| DrumVoice::default()).collect(),
            ch: [Channel::gs_reset(); 16],
            bus: None,
            out: [0.0; CHUNK * 2],
            out_pos: CHUNK,
            seed,
            rng: Rng::new(seed),
            age: 0,
            volume: 1.0,
            vol_cur: 1.0,
            fade_len: 0.0,
            fade_pos: 0.0,
            gate: 1.0,
            gate_step: 0.0,
            idle: true,
            quiet: 0,
            tempo_scale: 1.0,
            dry_only: false,
            chbuf: [[0.0; CHUNK]; 16],
            used: [false; 16],
            dl: [0.0; CHUNK],
            dr: [0.0; CHUNK],
            s1: [0.0; CHUNK],
            s2: [0.0; CHUNK],
            peak: 0.0,
        }
    }

    /// Start a tune from its beginning. `looping` overrides nothing: a tune that ends with a
    /// stop marker plays once regardless; pass the tune's own `loops` flag normally.
    pub fn play(&mut self, tune: Tune, looping: bool) {
        self.play_ref(&tune, looping);
    }

    /// Same as [`play`](Self::play) without giving up the tune.
    pub fn play_ref(&mut self, tune: &Tune, looping: bool) {
        let sr = self.sr as f32;
        for v in self.voices.iter_mut().filter(|v| v.active) {
            if sr > 0.0 {
                v.kill(0.012, sr)
            } else {
                v.active = false
            }
        }
        for d in self.drums.iter_mut().filter(|d| d.active) {
            if sr > 0.0 {
                d.kill(0.012, sr)
            } else {
                d.active = false
            }
        }
        if self.idle {
            // nothing audible is pending: start on a fresh chunk so replays are bit-identical
            self.out_pos = CHUNK;
        }
        self.ch = [Channel::gs_reset(); 16];
        self.rng = Rng::new(self.seed);
        self.seq = Seq::new(tune, looping && tune.loops);
        self.fade_len = 0.0;
        self.fade_pos = 0.0;
        self.gate = 1.0;
        self.gate_step = 0.0;
        self.idle = false;
        self.quiet = 0;
    }

    /// Stop immediately (10 ms de-click ramp, then silence including effect tails).
    pub fn stop(&mut self) {
        if self.sr == 0 || self.idle {
            self.hard_stop();
        } else {
            self.seq_halt();
            if self.gate_step == 0.0 {
                self.gate_step = 1.0 / (0.01 * self.sr as f32);
            }
        }
    }

    /// Fade the music to silence over `seconds`, then stop. `seconds <= 0` behaves like `stop`.
    pub fn fade_out(&mut self, seconds: f32) {
        if seconds.is_nan() || seconds <= 0.0 || self.sr == 0 || self.idle {
            return self.stop();
        }
        let len = seconds * self.sr as f32;
        if self.fade_len > 0.0 {
            // already fading: keep the current gain, shorten only
            let left = (self.fade_len - self.fade_pos).min(len);
            let g = 1.0 - self.fade_pos / self.fade_len;
            self.fade_len = left / g.max(1e-6);
            self.fade_pos = self.fade_len - left;
        } else {
            self.fade_len = len;
            self.fade_pos = 0.0;
        }
    }

    /// True while a tune is being sequenced (also during a `fade_out`). A one-shot tune stops
    /// "playing" when its sequence ends; release and reverb tails still ring out in `render`.
    pub fn is_playing(&self) -> bool {
        self.gate_step == 0.0 && self.seq.as_ref().is_some_and(|s| s.running)
    }

    /// Master music volume 0..1 (smoothed, applied after the limiter).
    pub fn set_volume(&mut self, v: f32) {
        self.volume = if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    /// Playback speed factor (1 = `60 / (tempo · ppq)` seconds per tick). Clamped to 0.25..4.
    pub fn set_tempo_scale(&mut self, s: f64) {
        self.tempo_scale = if s.is_finite() {
            s.clamp(0.25, 4.0)
        } else {
            1.0
        };
    }
    pub fn tempo_scale(&self) -> f64 {
        self.tempo_scale
    }
    /// Current position inside the tune in seconds (at tempo scale 1), if sequencing.
    pub fn position_seconds(&self) -> Option<f64> {
        let s = self.seq.as_ref().filter(|s| s.running)?;
        Some(s.pos.max(0.0) * s.tick_seconds)
    }
    /// Number of loop wraps since `play`.
    pub fn loop_count(&self) -> u32 {
        self.seq.as_ref().map_or(0, |s| s.loops)
    }
    /// Voices currently sounding (melodic + drum).
    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
            + self.drums.iter().filter(|d| d.active).count()
    }
    /// Largest absolute sample produced since the last call (diagnostics).
    pub fn take_peak(&mut self) -> f32 {
        std::mem::take(&mut self.peak)
    }
    /// Smallest limiter gain applied since the last call (1 = never limited).
    pub fn take_min_limiter_gain(&mut self) -> f32 {
        self.bus
            .as_mut()
            .map_or(1.0, |b| std::mem::replace(&mut b.limiter.min_gain, 1.0))
    }
    /// Analysis mode: no reverb/chorus/echo sends and no bus compression (the limiter stays).
    #[doc(hidden)]
    pub fn set_dry_only(&mut self, dry: bool) {
        self.dry_only = dry;
    }

    /// Mix (add) the next `out.len() / 2` stereo frames at `sample_rate` Hz into `out`.
    pub fn render(&mut self, out: &mut [f32], sample_rate: u32) {
        if sample_rate == 0 {
            return;
        }
        if sample_rate != self.sr {
            self.set_rate(sample_rate);
        }
        let frames = out.len() / 2;
        let mut i = 0;
        while i < frames {
            if self.out_pos >= CHUNK {
                if self.idle {
                    return;
                }
                self.render_chunk();
                self.out_pos = 0;
            }
            let take = (CHUNK - self.out_pos).min(frames - i);
            let src = &self.out[self.out_pos * 2..(self.out_pos + take) * 2];
            for (d, s) in out[i * 2..(i + take) * 2].iter_mut().zip(src) {
                *d += *s;
            }
            i += take;
            self.out_pos += take;
        }
    }

    // ───────────────────────────── internals ─────────────────────────────

    fn set_rate(&mut self, sr: u32) {
        self.sr = sr;
        self.bus = Some(Bus::new(sr as f32));
        for v in &mut self.voices {
            v.active = false;
        }
        for d in &mut self.drums {
            d.active = false;
        }
        self.out_pos = CHUNK;
    }

    fn seq_halt(&mut self) {
        if let Some(s) = &mut self.seq {
            s.running = false;
        }
    }

    fn hard_stop(&mut self) {
        self.seq = None;
        for v in &mut self.voices {
            v.active = false;
        }
        for d in &mut self.drums {
            d.active = false;
        }
        if let Some(b) = &mut self.bus {
            b.clear();
        }
        for c in &mut self.ch {
            for f in &mut c.fmt {
                f.reset();
            }
        }
        self.fade_len = 0.0;
        self.fade_pos = 0.0;
        self.gate = 1.0;
        self.gate_step = 0.0;
        self.idle = true;
        self.quiet = 0;
    }

    fn samples_per_tick(&self, s: &Seq) -> f64 {
        self.sr as f64 * s.tick_seconds / self.tempo_scale
    }

    fn render_chunk(&mut self) {
        let sr = self.sr as f32;
        for c in 0..16 {
            if self.used[c] {
                self.chbuf[c] = [0.0; CHUNK];
                self.used[c] = false;
            }
        }
        self.dl = [0.0; CHUNK];
        self.dr = [0.0; CHUNK];

        // ── sequencing with sample-accurate segments ──
        let mut off = 0usize;
        loop {
            let mut next = CHUNK;
            if let Some(s) = self.seq.as_ref().filter(|s| s.running) {
                let spt = self.samples_per_tick(s);
                let at = ((s.next_tick() as f64 - s.pos) * spt)
                    .ceil()
                    .max(off as f64);
                if at < CHUNK as f64 {
                    next = at as usize;
                }
            }
            if next > off {
                self.render_voices(off, next);
                off = next;
            }
            if off >= CHUNK {
                break;
            }
            self.fire_due(off);
        }
        if let Some(s) = self.seq.as_mut() {
            if s.running {
                let spt = self.sr as f64 * s.tick_seconds / self.tempo_scale;
                s.pos += CHUNK as f64 / spt;
            }
        }

        // ── channel mixdown ──
        let mut dry_l = [0f32; CHUNK];
        let mut dry_r = [0f32; CHUNK];
        let mut rev_l = [0f32; CHUNK];
        let mut rev_r = [0f32; CHUNK];
        let mut cho = [0f32; CHUNK];
        let mut echo = [0f32; CHUNK];
        let inv = 1.0 / CHUNK as f32;
        for c in 0..16 {
            let drums = c == 9;
            let target = self.ch[c].targets(drums, self.dry_only);
            if !self.used[c] {
                self.ch[c].g = target;
                continue;
            }
            let g0 = self.ch[c].g;
            let step: [f32; 6] = std::array::from_fn(|k| (target[k] - g0[k]) * inv);
            if drums {
                for i in 0..CHUNK {
                    let f = i as f32;
                    let (l, r) = (self.dl[i], self.dr[i]);
                    dry_l[i] += l * (g0[0] + step[0] * f);
                    dry_r[i] += r * (g0[1] + step[1] * f);
                    rev_l[i] += l * (g0[2] + step[2] * f);
                    rev_r[i] += r * (g0[3] + step[3] * f);
                    cho[i] += (l + r) * 0.5 * (g0[4] + step[4] * f);
                }
            } else {
                let fm = patch(self.ch[c].program).formant;
                if fm != Formant::None {
                    apply_formant(&mut self.chbuf[c], &mut self.ch[c].fmt, fm, sr);
                }
                let x = &self.chbuf[c];
                for i in 0..CHUNK {
                    let f = i as f32;
                    let s = x[i];
                    dry_l[i] += s * (g0[0] + step[0] * f);
                    dry_r[i] += s * (g0[1] + step[1] * f);
                    rev_l[i] += s * (g0[2] + step[2] * f);
                    rev_r[i] += s * (g0[3] + step[3] * f);
                    cho[i] += s * (g0[4] + step[4] * f);
                    echo[i] += s * (g0[5] + step[5] * f);
                }
            }
            self.ch[c].g = target;
        }

        // ── bus: effects, high-pass, limiter, volume/fade/gate ──
        let bus = self.bus.as_mut().expect("bus exists once a rate is set");
        let vol_coef = 1.0 - (-1.0 / (0.02 * sr)).exp();
        let mut peak = 0f32;
        let mut bl = [0f32; CHUNK];
        let mut br = [0f32; CHUNK];
        for i in 0..CHUNK {
            let (el, er) = bus.echo.tick(echo[i]);
            let (cl, cr) = bus.chorus.tick(cho[i]);
            let (rl, rr) = bus
                .reverb
                .tick(rev_l[i] + 0.25 * (el + cl), rev_r[i] + 0.25 * (er + cr));
            bl[i] = bus.hpf.tick(0, dry_l[i] + el + cl + rl) * MASTER;
            br[i] = bus.hpf.tick(1, dry_r[i] + er + cr + rr) * MASTER;
        }
        let (g0, g1) = if self.dry_only {
            (1.0, 1.0)
        } else {
            bus.comp.process(&bl, &br)
        };
        let gstep = (g1 - g0) / CHUNK as f32;
        for i in 0..CHUNK {
            let gc = g0 + gstep * i as f32;
            let (l, r) = bus.limiter.tick(bl[i] * gc, br[i] * gc);
            self.vol_cur += (self.volume - self.vol_cur) * vol_coef;
            if (self.volume - self.vol_cur).abs() < 1e-6 {
                self.vol_cur = self.volume;
            }
            let mut g = self.vol_cur * self.gate;
            if self.fade_len > 0.0 {
                let x = (1.0 - self.fade_pos / self.fade_len).max(0.0);
                g *= x * x;
                self.fade_pos += 1.0;
            }
            if self.gate_step > 0.0 {
                self.gate = (self.gate - self.gate_step).max(0.0);
            }
            let (l, r) = (l * g, r * g);
            peak = peak.max(l.abs()).max(r.abs());
            self.out[i * 2] = l;
            self.out[i * 2 + 1] = r;
        }
        self.peak = self.peak.max(peak);

        let faded = self.fade_len > 0.0 && self.fade_pos >= self.fade_len;
        let gated = self.gate_step > 0.0 && self.gate <= 0.0;
        if faded || gated {
            self.hard_stop();
            return;
        }
        let busy = self.seq.as_ref().is_some_and(|s| s.running)
            || self.voices.iter().any(|v| v.active)
            || self.drums.iter().any(|d| d.active);
        if !busy && peak < 1e-7 {
            self.quiet += 1;
            if self.quiet > 64 {
                self.hard_stop();
            }
        } else {
            self.quiet = 0;
        }
    }

    fn render_voices(&mut self, a: usize, b: usize) {
        let sr = self.sr as f32;
        for v in self.voices.iter_mut().filter(|v| v.active) {
            let c = (v.ch & 15) as usize;
            let ch = &self.ch[c];
            let cx = Ctx {
                sr,
                bend: ch.bend,
                modw: ch.modw as f32 / 127.0,
            };
            v.render(&mut self.chbuf[c][a..b], &cx, &mut self.s1, &mut self.s2);
            self.used[c] = true;
        }
        for d in self.drums.iter_mut().filter(|d| d.active) {
            d.render(&mut self.dl[a..b], &mut self.dr[a..b], sr, &mut self.s1);
            self.used[9] = true;
        }
    }

    /// Apply every event (and the end-of-tune wrap) due at sample `off` of this chunk.
    fn fire_due(&mut self, off: usize) {
        loop {
            let Some(s) = self.seq.as_ref().filter(|s| s.running) else {
                return;
            };
            let spt = self.samples_per_tick(s);
            let at = ((s.next_tick() as f64 - s.pos) * spt).ceil();
            if at > off as f64 {
                return;
            }
            let s = self.seq.as_mut().unwrap();
            if s.idx < s.events.len() && s.events[s.idx].tick <= s.ticks {
                let e = s.events[s.idx];
                s.idx += 1;
                self.apply(e.ev);
            } else if s.looping {
                s.pos -= s.ticks as f64;
                s.idx = 0;
                s.loops += 1;
            } else {
                s.running = false;
                for v in self.voices.iter_mut().filter(|v| v.active && v.held) {
                    v.release();
                }
                return;
            }
        }
    }

    fn apply(&mut self, ev: Ev) {
        let sr = self.sr as f32;
        match ev {
            Ev::On { ch, key, vel, id } => {
                if vel == 0 {
                    return;
                }
                self.age += 1;
                if ch == 9 {
                    let kit = Kit::from_program(self.ch[9].program);
                    let Some(def) = drum(kit, key) else { return };
                    if def.choke != 0 {
                        for d in self
                            .drums
                            .iter_mut()
                            .filter(|d| d.active && d.def.choke == def.choke)
                        {
                            d.kill(0.01, sr);
                        }
                    }
                    let slot = match self.drums.iter().position(|d| !d.active) {
                        Some(i) => i,
                        None => (0..self.drums.len())
                            .min_by_key(|&i| self.drums[i].age)
                            .unwrap_or(0),
                    };
                    self.drums[slot].start(def, key, vel, self.age, sr, &mut self.rng);
                } else {
                    let slot = self.alloc_voice();
                    let c = &self.ch[ch as usize];
                    let p = patch(c.program);
                    let bend = c.bend;
                    self.voices[slot].start(p, ch, key, vel, id, self.age, bend, sr, &mut self.rng);
                }
            }
            Ev::Off { id } => {
                for v in self
                    .voices
                    .iter_mut()
                    .filter(|v| v.active && v.held && v.id == id)
                {
                    if self.ch[(v.ch & 15) as usize].sustain {
                        v.held = false;
                        v.pedal = true;
                    } else {
                        v.release();
                    }
                }
            }
            Ev::Ctl(c) => self.control(c),
        }
    }

    fn control(&mut self, c: Control) {
        let n = (c.ch & 15) as usize;
        let ch = &mut self.ch[n];
        match c.kind {
            ControlKind::Program => ch.program = c.a & 127,
            ControlKind::Bend => ch.bend = (c.a.min(127) as f32 - 64.0) / 64.0 * 200.0,
            ControlKind::Volume => ch.vol = c.a.min(127),
            ControlKind::Pan => ch.pan = c.a.min(127),
            ControlKind::Cc => {
                let v = c.b.min(127);
                match c.a {
                    1 => ch.modw = v,
                    7 => ch.vol = v,
                    10 => ch.pan = v,
                    11 => ch.expr = v,
                    64 => {
                        let on = v >= 64;
                        ch.sustain = on;
                        if !on {
                            for vo in self
                                .voices
                                .iter_mut()
                                .filter(|vo| vo.active && vo.pedal && (vo.ch as usize) == n)
                            {
                                vo.pedal = false;
                                vo.release();
                            }
                        }
                    }
                    91 => ch.rev = v,
                    93 => ch.cho = v,
                    120 | 123 => {
                        ch.sustain = false;
                        for vo in self
                            .voices
                            .iter_mut()
                            .filter(|vo| vo.active && (vo.ch as usize) == n)
                        {
                            vo.pedal = false;
                            vo.release();
                        }
                    }
                    121 => {
                        ch.expr = 127;
                        ch.bend = 0.0;
                        ch.modw = 0;
                        ch.sustain = false;
                    }
                    _ => {}
                }
            }
        }
    }

    fn alloc_voice(&mut self) -> usize {
        let sr = self.sr as f32;
        let sounding = self
            .voices
            .iter()
            .filter(|v| v.active && !v.killing())
            .count();
        if sounding >= POLYPHONY {
            // steal: the quietest releasing voice, else the oldest one
            let mut best: Option<(usize, (u8, f32))> = None;
            for (i, v) in self.voices.iter().enumerate() {
                if !v.active || v.killing() {
                    continue;
                }
                let key = if v.releasing() {
                    (0u8, v.level())
                } else {
                    (1u8, v.age as f32)
                };
                if best.is_none_or(|(_, b)| key.0 < b.0 || (key.0 == b.0 && key.1 < b.1)) {
                    best = Some((i, key));
                }
            }
            if let Some((i, _)) = best {
                self.voices[i].kill(0.006, sr);
            }
        }
        if let Some(i) = self.voices.iter().position(|v| !v.active) {
            return i;
        }
        // every slot busy fading: reuse the quietest
        (0..self.voices.len())
            .min_by(|&a, &b| self.voices[a].level().total_cmp(&self.voices[b].level()))
            .unwrap_or(0)
    }
}

/// Vocal formants (F1–F3), fixed in frequency so they do not move with pitch.
fn apply_formant(x: &mut [f32; CHUNK], f: &mut [Svf; 3], kind: Formant, sr: f32) {
    let (fr, amp): ([f32; 3], [f32; 3]) = match kind {
        Formant::Ah => ([730.0, 1150.0, 2650.0], [1.0, 0.55, 0.3]),
        Formant::Oo => ([330.0, 830.0, 2300.0], [1.0, 0.35, 0.12]),
        Formant::None => return,
    };
    for k in 0..3 {
        let q = fr[k] / if k == 0 { 110.0 } else { 160.0 };
        f[k].set(fr[k].min(0.45 * sr), q, sr);
    }
    for s in x.iter_mut() {
        let v = *s;
        *s = 0.12 * v + amp[0] * f[0].bp(v) + amp[1] * f[1].bp(v) + amp[2] * f[2].bp(v);
    }
    for s in f.iter_mut() {
        s.flush();
    }
}
