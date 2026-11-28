//! Audio regression. `*_LINEAR_HASH` were recorded from the mixer before the audio enhancements
//! (linear interpolation); SampleInterpolation = 1 alone must stay byte-identical to it.
//! `*_ORIG_HASH` pin the default (all enhancements 0 = the original driver's nearest-sample
//! stepping on its 22050 Hz grid).
use ecstatica_engine::assets::SoundData;
use ecstatica_engine::audio::{Mixer, Modes};
use ecstatica_engine::{key, Game, Input};
use std::rc::Rc;

fn fnv(h: &mut u64, xs: &[f32]) {
    for x in xs {
        for b in x.to_bits().to_le_bytes() {
            *h ^= b as u64;
            *h = h.wrapping_mul(0x100_0000_01b3);
        }
    }
}

fn synth_sound(rate: u32, n: usize, seed: u32) -> Rc<SoundData> {
    let mut s = seed;
    let samples = (0..n)
        .map(|i| {
            s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let noise = ((s >> 16) & 0xff) as i32 - 128;
            let tone = ((i as f32 * 0.07).sin() * 90.0) as i32;
            (((noise / 3 + tone).clamp(-128, 127)) as f32) / 128.0
        })
        .collect();
    Rc::new(SoundData { rate, samples, volume: 100 })
}

/// Scripted mixer sequence: plays at several rates / gains / pans, voice overflow, odd block
/// sizes, both output rates.
pub fn mixer_sequence(blocks: &[usize], interp: i32) -> u64 {
    let mut m = Mixer::new();
    m.modes = Modes { interp, ..Modes::default() };
    let sounds = [
        synth_sound(11000, 5000, 1),
        synth_sound(11025, 20000, 2),
        synth_sound(22050, 9000, 3),
        synth_sound(16000, 300, 4),
    ];
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut out = vec![0.0f32; 8192 * 2];
    for step in 0..60usize {
        if step % 3 == 0 {
            let k = step % sounds.len();
            let pan = ((step as f32) * 0.37).sin();
            m.play(sounds[k].clone(), 0.2 + (step % 5) as f32 * 0.3, pan);
        }
        if step == 30 {
            for k in 0..20 {
                m.play(sounds[k % 4].clone(), 1.0, -1.0 + k as f32 * 0.1);
            }
        }
        let frames = blocks[step % blocks.len()];
        let rate = if step < 40 { 48000 } else { 44100 };
        let o = &mut out[..frames * 2];
        m.mix_unclipped(o, rate);
        fnv(&mut h, o);
    }
    h
}

const BLOCKS: [usize; 6] = [816, 128, 8192, 1, 735, 2048];

#[test]
fn mixer_linear_identical_to_pre_enhancement() {
    let h = mixer_sequence(&BLOCKS, 1);
    assert_eq!(h, MIXER_LINEAR_HASH, "linear mixer output changed: {h:#x}");
}

#[test]
fn mixer_defaults_identical() {
    let h = mixer_sequence(&BLOCKS, 0);
    assert_eq!(h, MIXER_ORIG_HASH, "default mixer output changed: {h:#x}");
}

const MIXER_LINEAR_HASH: u64 = 0xb50b8eac5bc0eaaf;
const MIXER_ORIG_HASH: u64 = 0x477f84967b882ee5;

/// Boot, skip the intro, walk, turn, attack; mix 816 frames at 48 kHz per 17 ms tick.
pub fn game_sequence(g: &mut Game, frames_per_tick: usize, sink: impl FnMut(&[f32])) {
    game_sequence_blocks(g, frames_per_tick, frames_per_tick, sink)
}

/// As [`game_sequence`], each tick's audio rendered in blocks of at most `block` frames.
pub fn game_sequence_blocks(g: &mut Game, frames_per_tick: usize, block: usize, mut sink: impl FnMut(&[f32])) {
    let mut out = vec![0.0f32; frames_per_tick * 2];
    let mut step = |g: &mut Game, k: u32, n: usize, sink: &mut dyn FnMut(&[f32])| {
        for _ in 0..n {
            g.tick(Input { keys: k }, 17);
            for c in out.chunks_mut(block * 2) {
                g.mix_audio(c, 48000);
            }
            sink(&out);
        }
    };
    step(g, 0, 120, &mut sink);
    step(g, key::ACTION1, 1, &mut sink);
    step(g, 0, 200, &mut sink);
    step(g, key::UP, 240, &mut sink);
    step(g, key::LEFT, 30, &mut sink);
    step(g, key::UP, 200, &mut sink);
    step(g, key::KP9, 20, &mut sink);
    step(g, key::KP7, 20, &mut sink);
    step(g, key::RIGHT | key::UP, 120, &mut sink);
}

fn game_hash(interp: i32) -> Option<u64> {
    let iso = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../game/ecstatica.iso")).ok()?;
    let mut g = Game::new(iso).expect("boot");
    g.set_enhancement(ecstatica_engine::enhance::Setting::SampleInterpolation as u32, interp);
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut energy = 0.0f64;
    game_sequence(&mut g, 816, |o| {
        fnv(&mut h, o);
        energy += o.iter().map(|&x| (x * x) as f64).sum::<f64>();
    });
    println!("game hash {h:#x} energy {energy} last sounds {:?}", g.last_sounds);
    assert!(energy > 0.0);
    Some(h)
}

#[test]
fn game_mix_linear_identical_to_pre_enhancement() {
    if let Some(h) = game_hash(1) {
        assert_eq!(h, GAME_LINEAR_HASH, "linear mix_audio output changed: {h:#x}");
    }
}

#[test]
fn game_mix_defaults_identical() {
    if let Some(h) = game_hash(0) {
        assert_eq!(h, GAME_ORIG_HASH, "default mix_audio output changed: {h:#x}");
    }
}

const GAME_LINEAR_HASH: u64 = 0x6ca63c9af186b8b0;
const GAME_ORIG_HASH: u64 = 0x347f4fbabcb77db4;

fn iso() -> Option<Vec<u8>> {
    std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../game/ecstatica.iso")).ok()
}

fn enhanced(g: &mut Game, pos: i32, rev: i32, interp: i32) {
    use ecstatica_engine::enhance::Setting;
    g.set_enhancement(Setting::PositionalAudio as u32, pos);
    g.set_enhancement(Setting::Reverb as u32, rev);
    g.set_enhancement(Setting::SampleInterpolation as u32, interp);
}

/// Enhanced audio: 128-frame blocks give the same output as one block per tick, and the audio
/// settings do not change the gameplay (RNG, hero position).
#[test]
fn enhanced_block_size_independent_and_no_gameplay_effect() {
    let Some(iso) = iso() else { return };
    let mut runs = Vec::new();
    for &(block, on) in &[(816usize, true), (128, true), (816, false)] {
        let mut g = Game::new(iso.clone()).expect("boot");
        if on {
            enhanced(&mut g, 1, 2, 2);
        }
        let mut all = Vec::new();
        game_sequence_blocks(&mut g, 816, block, |o| all.extend_from_slice(o));
        let hero = g.hero_thing().map(|h| h.actor.pos);
        runs.push((all, g.rng_state(), hero));
    }
    let (a, b) = (&runs[0].0, &runs[1].0);
    assert_eq!(a.len(), b.len());
    let max = a.iter().zip(b.iter()).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
    assert!(max < 1e-5, "block-size difference {max}");
    assert!(a.iter().any(|&x| x != 0.0));
    assert_eq!(runs[0].1, runs[2].1, "audio settings changed the RNG");
    assert_eq!(runs[0].2, runs[2].2, "audio settings changed the gameplay");
    // the enhanced output differs from the original but is comparable in level
    let rms = |v: &[f32]| (v.iter().map(|&x| (x * x) as f64).sum::<f64>() / v.len() as f64).sqrt();
    let (re, ro) = (rms(a), rms(&runs[2].0));
    println!("rms enhanced {re:.4} original {ro:.4}");
    assert!(re > ro * 0.6 && re < ro * 1.6);
}
