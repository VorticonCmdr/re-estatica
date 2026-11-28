//! Render the audio of a short scripted gameplay segment to a WAV for listening / analysis.
//!
//! `cargo run -p ecstatica-engine --release --example audio_render -- <name> <pos> <reverb> <interp> [music] [block]`
//!
//! Writes `re/work/audio/<name>.wav` (48 kHz stereo 16-bit) and `re/work/audio/<name>.csv`
//! (one line per tick: time, camera, cuts, sounds started, hero x/z, phase). Music is off unless
//! `music` is given so the effects can be judged alone. `block` (default 816 = one 17 ms tick)
//! is the mix block size. Segment: boot like the original, skip the intro, walk with footsteps
//! until a camera cut and on, turn, walk back, then find an enemy and fight it.
//! Also prints the CPU time of the effects path (music off).
//! Other modes: `ir <outdoor> <size> <mode>` (reverb impulse response WAV), `bench` (worst-case CPU).
use ecstatica_engine::enhance::Setting;
use ecstatica_engine::thing::mode;
use ecstatica_engine::{key, Game, Input};
use std::io::Write;
use std::time::{Duration, Instant};

const RATE: u32 = 48000;
const FRAMES: usize = 816; // 17 ms at 48 kHz

fn nearest_enemy(g: &Game, range: f32) -> Option<(f32, f32, usize)> {
    let h = g.hero_thing()?;
    let hp = h.actor.pos;
    g.world_order()
        .into_iter()
        .filter(|&i| i != g.hero_idx)
        .filter_map(|i| g.things[i].as_ref().map(|t| (i, t)))
        .filter(|(_, t)| t.rep_action(34) >= 0 && t.mode != mode::DEAD && t.mode != mode::DYING && t.held_by.is_none())
        .map(|(i, t)| {
            let (dx, dz) = (t.actor.pos[0] - hp[0], t.actor.pos[2] - hp[2]);
            let ang = ecstatica_engine::math::atan2_16(dx, dz);
            (ecstatica_engine::math::wrap16(h.actor.ang[1] - ang), (dx * dx + dz * dz).sqrt(), i)
        })
        .filter(|&(_, d, _)| d < range)
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

struct Rec {
    g: Game,
    pcm: Vec<f32>,
    csv: String,
    block: usize,
    out: Vec<f32>,
    mix_time: Duration,
    phase: &'static str,
    nsounds: usize,
}

impl Rec {
    fn tick(&mut self, keys: u32) {
        let before = self.g.last_sounds.clone();
        self.g.tick(Input { keys }, 17);
        let t0 = Instant::now();
        for c in self.out.chunks_mut(self.block * 2) {
            self.g.mix_audio(c, RATE);
        }
        self.mix_time += t0.elapsed();
        self.pcm.extend_from_slice(&self.out);
        // new cues = suffix of last_sounds that changed (approximate: count differences)
        let new = if self.g.last_sounds != before { self.g.last_sounds.last().copied() } else { None };
        if new.is_some() {
            self.nsounds += 1;
        }
        let h = self.g.hero().pos;
        let t = self.pcm.len() as f32 / 2.0 / RATE as f32;
        self.csv += &format!(
            "{t:.3},{},{},{},{:.0},{:.0},{}\n",
            self.g.cam,
            self.g.cuts,
            new.map_or(String::new(), |s| s.to_string()),
            h[0],
            h[2],
            self.phase
        );
    }
}

/// `ir <outdoor> <size> <mode>`: impulse response of the effects reverb for a room, written to
/// `re/work/audio/ir_<outdoor>_<size>_<mode>.wav` (4 s).
fn impulse_response(a: &[String]) {
    use ecstatica_engine::audio::{Mixer, Modes, Room};
    let f = |i: usize| a.get(i).and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
    let (outdoor, size, mode) = (f(2), f(3), f(4) as i32);
    let mut m = Mixer::new();
    m.master = 1.0;
    m.modes = Modes { interp: 1, positional: false, reverb: mode.max(1) };
    m.set_room(1, Room { outdoor, size });
    let mut imp = vec![0.0f32; 2];
    imp[0] = 1.0;
    m.play(std::rc::Rc::new(ecstatica_engine::assets::SoundData { rate: RATE, samples: imp, volume: 100 }), 1.0, 0.0);
    let mut pcm = vec![0.0f32; RATE as usize * 4 * 2];
    for c in pcm.chunks_mut(FRAMES * 2) {
        m.mix_unclipped(c, RATE);
    }
    // the dry impulse is sample 0; scale so the tail is visible in 16 bits
    pcm[0] = 0.0;
    pcm[1] = 0.0;
    let path = format!("re/work/audio/ir_{outdoor}_{size}_{mode}.wav");
    write_wav(&path, &pcm.iter().map(|x| x * 4.0).collect::<Vec<_>>());
    eprintln!("wrote {path} (×4, dry impulse removed)");
}

fn write_wav(path: &str, pcm: &[f32]) {
    std::fs::create_dir_all("re/work/audio").unwrap();
    let mut f = std::fs::File::create(path).unwrap();
    let data_len = (pcm.len() * 2) as u32;
    let mut hdr = Vec::new();
    hdr.extend_from_slice(b"RIFF");
    hdr.extend_from_slice(&(36 + data_len).to_le_bytes());
    hdr.extend_from_slice(b"WAVEfmt ");
    hdr.extend_from_slice(&16u32.to_le_bytes());
    hdr.extend_from_slice(&1u16.to_le_bytes());
    hdr.extend_from_slice(&2u16.to_le_bytes());
    hdr.extend_from_slice(&RATE.to_le_bytes());
    hdr.extend_from_slice(&(RATE * 4).to_le_bytes());
    hdr.extend_from_slice(&4u16.to_le_bytes());
    hdr.extend_from_slice(&16u16.to_le_bytes());
    hdr.extend_from_slice(b"data");
    hdr.extend_from_slice(&data_len.to_le_bytes());
    f.write_all(&hdr).unwrap();
    let bytes: Vec<u8> = pcm
        .iter()
        .flat_map(|&x| ((x.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes())
        .collect();
    f.write_all(&bytes).unwrap();
}

/// `bench`: worst-case CPU of the effects path — 16 voices (11 kHz) all the time, 60 s at
/// 48 kHz in 128-frame blocks, for each setting combination.
fn bench() {
    use ecstatica_engine::audio::{Mixer, Modes, Room, MAX_VOICES};
    let snd = std::rc::Rc::new(ecstatica_engine::assets::SoundData {
        rate: 11025,
        samples: (0..11025 * 70).map(|i| ((i * 7919 % 255) as f32 - 127.0) / 128.0).collect(),
        volume: 100,
    });
    for (interp, positional, reverb) in [(0, false, 0), (1, false, 0), (2, false, 0), (0, true, 0), (0, false, 2), (2, true, 2)] {
        let mut m = Mixer::new();
        m.modes = Modes { interp, positional, reverb };
        m.set_room(1, Room { outdoor: 0.0, size: 0.6 });
        for k in 0..MAX_VOICES {
            m.play(snd.clone(), 0.5, k as f32 / 8.0 - 1.0);
        }
        let mut out = vec![0.0f32; 128 * 2];
        let blocks = 60 * RATE as usize / 128;
        let t0 = Instant::now();
        let mut acc = 0.0f32;
        for _ in 0..blocks {
            m.mix_unclipped(&mut out, RATE);
            acc += out[0];
        }
        let dt = t0.elapsed().as_secs_f64();
        println!(
            "interp {interp} positional {positional:5} reverb {reverb}: {:.3} % of one core (16 voices, 128-frame blocks){}",
            dt / 60.0 * 100.0,
            if acc.is_nan() { " NaN" } else { "" }
        );
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.get(1).is_some_and(|s| s == "ir") {
        return impulse_response(&a);
    }
    if a.get(1).is_some_and(|s| s == "bench") {
        return bench();
    }
    let name = a.get(1).cloned().unwrap_or_else(|| "segment".into());
    let arg = |i: usize| a.get(i).and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
    let (pos, rev, interp) = (arg(2), arg(3), arg(4));
    let music = a.iter().any(|s| s == "music");
    let block = a.iter().skip(5).filter_map(|s| s.parse::<usize>().ok()).next().unwrap_or(FRAMES);
    let iso = std::fs::read("game/ecstatica.iso").expect("game/ecstatica.iso");
    let mut g = Game::new(iso).expect("boot");
    let mut o = g.options();
    o.music = music;
    g.set_options(o);
    g.set_enhancement(Setting::PositionalAudio as u32, pos);
    g.set_enhancement(Setting::Reverb as u32, rev);
    g.set_enhancement(Setting::SampleInterpolation as u32, interp);
    let mut r = Rec {
        g,
        pcm: Vec::new(),
        csv: "t,cam,cuts,sound,hx,hz,phase\n".into(),
        block,
        out: vec![0.0; FRAMES * 2],
        mix_time: Duration::ZERO,
        phase: "intro",
        nsounds: 0,
    };
    for _ in 0..120 {
        r.tick(0);
    }
    r.tick(key::ACTION1);
    for _ in 0..300 {
        r.tick(0);
        if r.g.hero_has_control() {
            break;
        }
    }
    // walk until a camera cut, then on for 1.5 s
    r.phase = "walk";
    let cuts0 = r.g.cuts;
    let cam0 = r.g.cam;
    let mut n = 0;
    while n < 900 && r.g.cam == cam0 {
        r.tick(key::UP);
        n += 1;
    }
    eprintln!("cut after {n} ticks: cam {cam0} -> {} (cuts {} -> {})", r.g.cam, cuts0, r.g.cuts);
    for _ in 0..90 {
        r.tick(key::UP);
    }
    r.phase = "turn";
    for _ in 0..45 {
        r.tick(key::LEFT);
    }
    r.phase = "back";
    for _ in 0..200 {
        r.tick(key::UP);
    }
    r.phase = "rest";
    for _ in 0..40 {
        r.tick(0);
    }
    // fight: the rampant knight (scene x_ramp, thing 400, view 106 — as in tests/m4.rs)
    r.phase = "fight";
    if let Some(sc) = r.g.scene_by_name("x_ramp") {
        r.g.start_scene(sc, ecstatica_engine::scene::Start::Repeat);
        for _ in 0..10 {
            r.tick(0);
        }
        if let Some(kp) = r.g.things.get(400).and_then(|t| t.as_ref()).map(|t| t.actor.pos) {
            r.g.place_hero(106, [kp[0] + 600.0, kp[1], kp[2]], 49152.0, None, 0);
        }
    }
    let mut attack = key::KP9;
    for f in 0..1200u32 {
        let keys = match nearest_enemy(&r.g, 6000.0) {
            Some((dturn, d, _)) => {
                if dturn.abs() > 3000.0 {
                    if dturn > 0.0 { key::LEFT } else { key::RIGHT }
                } else if d > 330.0 {
                    key::UP
                } else {
                    if f % 60 == 1 {
                        attack = [key::KP7, key::KP9, key::KP5, key::KP7][(f / 60 % 4) as usize];
                    }
                    attack
                }
            }
            None => 0,
        };
        if r.g.menu_open() {
            break;
        }
        r.tick(keys);
    }
    r.phase = "end";
    for _ in 0..120 {
        r.tick(0);
    }
    let secs = r.pcm.len() as f64 / 2.0 / RATE as f64;
    eprintln!(
        "{name}: {:.1} s audio, {} cue ticks, mix CPU {:.2} ms per s of audio ({:.3} % of a core)",
        secs,
        r.nsounds,
        r.mix_time.as_secs_f64() * 1000.0 / secs,
        r.mix_time.as_secs_f64() / secs * 100.0
    );
    let path = format!("re/work/audio/{name}.wav");
    write_wav(&path, &r.pcm);
    std::fs::write(format!("re/work/audio/{name}.csv"), &r.csv).unwrap();
    eprintln!("wrote {path}");
}
