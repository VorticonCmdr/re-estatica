//! Behavioural tests. Tests marked "disc" use `game/ecstatica.iso` and are skipped without it.
use ecstatica_formats::disc::music_slot;
use ecstatica_formats::music::{parse_tune, Control, ControlKind, Note, Tune};
use ecstatica_formats::{ChunkKind, Game};
use ecstatica_synth::{MusicPlayer, CEILING};
use std::collections::BTreeMap;
use std::sync::OnceLock;

fn iso() -> Option<&'static [u8]> {
    static B: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    B.get_or_init(|| {
        std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../game/ecstatica.iso"
        ))
        .ok()
    })
    .as_deref()
}

/// Device-0 (General MIDI) tune 1..=75.
fn disc_tune(n: usize) -> Option<Tune> {
    let g = Game::new(iso()?).ok()?;
    g.chunk_bytes(ChunkKind::Music, music_slot(0, n - 1))
        .map(parse_tune)
}

fn all_tunes() -> Option<Vec<Tune>> {
    let g = Game::new(iso()?).ok()?;
    Some(
        (1..=75)
            .map(|n| {
                parse_tune(
                    g.chunk_bytes(ChunkKind::Music, music_slot(0, n - 1))
                        .unwrap_or(&[]),
                )
            })
            .collect(),
    )
}

macro_rules! or_skip {
    ($e:expr) => {
        match $e {
            Some(v) => v,
            None => {
                eprintln!("skipping: game/ecstatica.iso not available");
                return;
            }
        }
    };
}

/// A small synthetic tune: `notes` as (tick, ch, key, vel, dur); ppq 96, tempo 120.
fn synth_tune(program: u8, notes: &[(u32, u8, u8, u8, u32)], ticks: u32, loops: bool) -> Tune {
    let mut controls = Vec::new();
    for ch in 0..16u8 {
        controls.push(Control {
            t: 0,
            ch,
            kind: ControlKind::Program,
            a: program,
            b: 0,
        });
    }
    Tune {
        ppq: 96,
        tempo: 120,
        ticks,
        seconds: ticks as f64 * 60.0 / (120.0 * 96.0),
        loops,
        notes: notes
            .iter()
            .map(|&(t, ch, key, vel, d)| Note {
                t,
                d,
                ch,
                key,
                vel,
                track: 0,
            })
            .collect(),
        controls,
        tracks: vec![],
        bytes: 0,
        unknown: BTreeMap::new(),
    }
}

fn render(p: &mut MusicPlayer, seconds: f64, rate: u32, block: usize) -> Vec<f32> {
    let mut out = vec![0f32; (seconds * rate as f64) as usize * 2];
    for b in out.chunks_mut(block * 2) {
        p.render(b, rate);
    }
    out
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0f32, |m, v| m.max(v.abs()))
}

#[test]
fn silent_and_untouched_when_nothing_plays() {
    let mut p = MusicPlayer::new();
    assert!(!p.is_playing());
    let mut buf = vec![0.25f32; 4096];
    p.render(&mut buf, 48000);
    assert!(
        buf.iter().all(|&x| x == 0.25),
        "render must add nothing when idle"
    );
}

#[test]
fn stop_silences_and_goes_idle() {
    let mut p = MusicPlayer::new();
    let t = synth_tune(
        48,
        &[
            (0, 0, 60, 110, 2000),
            (0, 1, 64, 110, 2000),
            (0, 9, 38, 120, 10),
        ],
        2000,
        true,
    );
    p.play(t, true);
    let a = render(&mut p, 1.0, 48000, 256);
    assert!(peak(&a) > 0.01, "should be audible");
    assert!(p.is_playing());
    p.stop();
    assert!(!p.is_playing());
    let _ramp = render(&mut p, 0.02, 48000, 256);
    let after = render(&mut p, 0.5, 48000, 256);
    assert!(
        after.iter().all(|&x| x == 0.0),
        "silence after stop (including reverb)"
    );
    assert_eq!(p.active_voices(), 0);
}

#[test]
fn fade_out_reaches_silence() {
    let mut p = MusicPlayer::new();
    p.play(synth_tune(52, &[(0, 0, 60, 120, 4000)], 4000, true), true);
    let a = render(&mut p, 1.0, 44100, 512);
    let level = peak(&a[a.len() - 4410..]);
    p.fade_out(1.0);
    assert!(p.is_playing(), "still playing while fading");
    let f = render(&mut p, 1.0, 44100, 512);
    // monotone-ish decrease: last 100 ms much quieter than the first 100 ms of the fade
    assert!(peak(&f[f.len() - 8820..]) < 0.2 * level.max(peak(&f[..8820])));
    // the fade starts at the next 32-frame chunk, so allow that many frames of overlap
    let after = render(&mut p, 0.3, 44100, 512);
    assert!(after[64..].iter().all(|&x| x == 0.0));
    assert!(!p.is_playing());
}

#[test]
fn one_shot_ends_and_is_playing_turns_false() {
    let mut p = MusicPlayer::new();
    let t = synth_tune(0, &[(0, 0, 60, 100, 48)], 96, false); // 0.5 s
    p.play(t, true); // the tune does not loop: `looping` cannot force it
    render(&mut p, 0.4, 48000, 128);
    assert!(p.is_playing());
    render(&mut p, 0.2, 48000, 128);
    assert!(!p.is_playing());
    // tails ring out, then the player goes idle and adds nothing
    render(&mut p, 12.0, 48000, 1024);
    let mut buf = vec![0.5f32; 2048];
    p.render(&mut buf, 48000);
    assert!(buf.iter().all(|&x| x == 0.5));
}

#[test]
fn block_size_independent() {
    let notes: Vec<_> = (0..40u32)
        .map(|i| {
            (
                i * 37 % 700,
                (i % 5) as u8,
                48 + (i * 7 % 30) as u8,
                60 + (i * 13 % 60) as u8,
                20 + i * 11 % 200,
            )
        })
        .collect();
    let mut t = synth_tune(0, &notes, 768, true);
    // a mix of programs, drums, bends and volume moves
    for (ch, prog) in [(0u8, 48u8), (1, 102), (2, 52), (3, 9), (4, 101)] {
        t.controls.push(Control {
            t: 0,
            ch,
            kind: ControlKind::Program,
            a: prog,
            b: 0,
        });
    }
    t.controls.push(Control {
        t: 100,
        ch: 0,
        kind: ControlKind::Bend,
        a: 20,
        b: 0,
    });
    t.controls.push(Control {
        t: 300,
        ch: 1,
        kind: ControlKind::Volume,
        a: 40,
        b: 0,
    });
    t.controls.sort_by_key(|c| c.t);
    t.notes.push(Note {
        t: 5,
        d: 30,
        ch: 9,
        key: 38,
        vel: 100,
        track: 0,
    });
    t.notes.sort_by_key(|n| n.t);
    let full = {
        let mut p = MusicPlayer::new();
        p.play(t.clone(), true);
        render(&mut p, 6.0, 48000, 6 * 48000)
    };
    for block in [128usize, 1, 7, 333, 8192] {
        let mut p = MusicPlayer::new();
        p.play(t.clone(), true);
        let b = render(&mut p, 6.0, 48000, block);
        assert!(full == b, "block size {block} changes the output");
    }
}

#[test]
fn block_size_independent_disc() {
    let t = or_skip!(disc_tune(1));
    let mut a = MusicPlayer::new();
    a.play(t.clone(), true);
    let x = render(&mut a, 8.0, 48000, 8 * 48000);
    let mut b = MusicPlayer::new();
    b.play(t, true);
    let y = render(&mut b, 8.0, 48000, 128);
    assert!(x == y);
}

#[test]
fn deterministic_and_seedable() {
    let t = synth_tune(122, &[(0, 0, 60, 100, 300)], 400, false); // seashore: pure noise
    let r = |seed| {
        let mut p = MusicPlayer::with_seed(seed);
        p.play(t.clone(), false);
        render(&mut p, 1.0, 48000, 512)
    };
    assert!(r(1) == r(1));
    assert!(r(1) != r(2));
    // replaying on the same player restarts the noise generator too
    let mut p = MusicPlayer::with_seed(9);
    p.play(t.clone(), false);
    let a = render(&mut p, 1.0, 48000, 512);
    p.stop();
    render(&mut p, 0.1, 48000, 512);
    p.play(t.clone(), false);
    let b = render(&mut p, 1.0, 48000, 512);
    let first = (0..a.len()).find(|&i| a[i] != b[i]);
    assert!(
        first.is_none(),
        "replay differs from sample {first:?}: {:?} vs {:?}",
        first.map(|i| a[i]),
        first.map(|i| b[i])
    );
}

/// Onset of note `k` = first sample where rendering notes[..=k] differs from notes[..k].
#[test]
fn sample_accurate_scheduling() {
    let rate = 44100u32;
    let ticks_at = [0u32, 1, 7, 50, 97, 191];
    let base: Vec<_> = ticks_at
        .iter()
        .map(|&t| (t, 0u8, 60u8, 100u8, 3u32))
        .collect();
    let spt = rate as f64 * 60.0 / (120.0 * 96.0); // samples per tick
    let render_n = |n: usize| {
        let mut p = MusicPlayer::new();
        p.set_dry_only(true);
        p.play(synth_tune(127, &base[..n], 400, false), false);
        render(&mut p, 1.2, rate, 100)
    };
    let mut onsets = Vec::new();
    let mut prev = render_n(0);
    for k in 0..ticks_at.len() {
        let cur = render_n(k + 1);
        let first = (0..cur.len() / 2)
            .find(|&i| cur[2 * i] != prev[2 * i] || cur[2 * i + 1] != prev[2 * i + 1])
            .unwrap_or_else(|| panic!("note {k} inaudible"));
        onsets.push(first as i64);
        prev = cur;
    }
    let latency = onsets[0]; // constant bus latency (limiter look-ahead)
    for (k, &t) in ticks_at.iter().enumerate() {
        let expect = (t as f64 * spt).ceil() as i64 + latency;
        assert!(
            (onsets[k] - expect).abs() <= 1,
            "note at tick {t}: onset {} expected {expect}",
            onsets[k]
        );
    }
}

#[test]
fn tempo_scale_changes_speed() {
    // woodblock hits one beat apart (0.5 s at tempo 120)
    let t = synth_tune(115, &[(0, 0, 72, 120, 2), (96, 0, 72, 120, 2)], 400, false);
    let onset2 = |scale: f64| {
        let mut p = MusicPlayer::new();
        p.set_dry_only(true);
        p.set_tempo_scale(scale);
        p.play(t.clone(), false);
        let x = render(&mut p, 1.2, 48000, 64);
        let first = peak(&x[..9600]);
        // second hit: first loud sample once the first hit has decayed
        (7200..x.len() / 2)
            .find(|&i| x[2 * i].abs() > 0.3 * first)
            .unwrap() as f64
            / 48000.0
    };
    let a = onset2(1.0);
    let b = onset2(2.0);
    assert!((a - 0.5).abs() < 0.01, "{a}");
    assert!((b - 0.25).abs() < 0.01, "{b}");
}

#[test]
fn voice_limit_and_stealing() {
    // 80 overlapping sustained notes: never more than the polyphony limit (+ fading voices)
    let notes: Vec<_> = (0..80u32)
        .map(|i| (i, (i % 8) as u8, 30 + i as u8, 100, 2000))
        .collect();
    let mut p = MusicPlayer::new();
    p.play(synth_tune(48, &notes, 2100, false), false);
    let x = render(&mut p, 1.5, 48000, 256);
    assert!(p.active_voices() <= ecstatica_synth::POLYPHONY + 8);
    assert!(x.iter().all(|v| v.is_finite()));
    assert!(peak(&x) <= CEILING + 1e-6);
}

#[test]
fn volume_scales_output() {
    let t = synth_tune(19, &[(0, 0, 60, 100, 400)], 400, false);
    let lvl = |v: f32| {
        let mut p = MusicPlayer::new();
        p.set_volume(v);
        p.play(t.clone(), false);
        let x = render(&mut p, 1.0, 48000, 512);
        peak(&x[48000..])
    };
    let (a, b) = (lvl(1.0), lvl(0.5));
    assert!((b / a - 0.5).abs() < 0.02, "{a} {b}");
    assert_eq!(lvl(0.0), 0.0);
}

#[test]
fn any_sample_rate() {
    let t = synth_tune(
        102,
        &[
            (0, 0, 72, 120, 200),
            (10, 1, 36, 120, 200),
            (20, 9, 36, 127, 5),
        ],
        400,
        false,
    );
    for rate in [8000u32, 11025, 22050, 32000, 44100, 48000, 96000] {
        let mut p = MusicPlayer::new();
        p.play(t.clone(), false);
        let x = render(&mut p, 1.0, rate, 1000);
        assert!(x.iter().all(|v| v.is_finite()), "{rate}");
        let pk = peak(&x);
        assert!(pk > 0.01 && pk <= CEILING + 1e-6, "{rate}: {pk}");
    }
}

#[test]
fn loop_wraps_without_click_disc() {
    // tune 45 loops every 10.7 s; locate the wrap and compare the local slope to the tune's own
    let t = or_skip!(disc_tune(45));
    assert!(t.loops);
    let mut p = MusicPlayer::new();
    p.play(t, true);
    let rate = 48000;
    let mut out = Vec::new();
    let mut wrap = None;
    let mut buf = vec![0f32; 64];
    for i in 0..(25 * rate / 32) as usize {
        buf.fill(0.0);
        let before = p.loop_count();
        p.render(&mut buf, rate);
        if wrap.is_none() && p.loop_count() > before {
            wrap = Some(i * 32);
        }
        out.extend_from_slice(&buf);
    }
    assert!(p.loop_count() >= 2, "two wraps in 25 s");
    assert!(p.is_playing());
    let w = wrap.unwrap();
    let diff = |a: usize, b: usize| {
        (a.max(1)..b)
            .map(|i| {
                (out[2 * i] - out[2 * i - 2])
                    .abs()
                    .max((out[2 * i + 1] - out[2 * i - 1]).abs())
            })
            .fold(0f32, f32::max)
    };
    let around = diff(w.saturating_sub(4800), w + 4800);
    let overall = diff(rate as usize, w.saturating_sub(4800));
    assert!(
        around <= overall * 1.5 + 1e-3,
        "slope near the loop point {around} vs elsewhere {overall}"
    );
    // the music goes on after the wrap
    let rms = |a: usize, b: usize| {
        ((a..b).map(|i| out[2 * i] * out[2 * i]).sum::<f32>() / (b - a) as f32).sqrt()
    };
    assert!(rms(w + 4800, w + 4 * 48000) > 1e-3);
}

#[test]
fn loop_wraps_without_click_synthetic() {
    // a note held across the loop point is released at the end and re-struck at tick 0
    let t = synth_tune(19, &[(0, 0, 60, 100, 192), (0, 1, 67, 100, 192)], 192, true);
    let mut p = MusicPlayer::new();
    p.play(t, true);
    let x = render(&mut p, 3.2, 48000, 100);
    assert!(p.loop_count() >= 3);
    let maxd = (1..x.len() / 2)
        .map(|i| (x[2 * i] - x[2 * i - 2]).abs())
        .fold(0f32, f32::max);
    assert!(maxd < 0.08, "largest sample step {maxd}");
}

/// Every device-0 tune, ≥ 20 s each: finite, no subnormals, peaks ≤ −3 dBFS, never clipped.
#[test]
fn all_tunes_bounded_disc() {
    let tunes = or_skip!(all_tunes());
    let rate = 44100u32;
    let secs = 20.0;
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(16);
    let results: Vec<(usize, f32, bool, bool)> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..threads)
            .map(|k| {
                let tunes = &tunes;
                s.spawn(move || {
                    let mut r = Vec::new();
                    for (i, t) in tunes.iter().enumerate().filter(|(i, _)| i % threads == k) {
                        let mut p = MusicPlayer::new();
                        p.play(t.clone(), t.loops);
                        let x = render(&mut p, secs, rate, 735);
                        let finite = x.iter().all(|v| v.is_finite());
                        let normal = x.iter().all(|v| *v == 0.0 || v.abs() >= f32::MIN_POSITIVE);
                        r.push((i + 1, peak(&x), finite, normal));
                    }
                    r
                })
            })
            .collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    assert_eq!(results.len(), 75);
    let mut worst = 0f32;
    for (n, pk, finite, normal) in results {
        assert!(finite, "tune {n}: non-finite output");
        assert!(normal, "tune {n}: subnormal output");
        assert!(pk <= CEILING + 1e-6, "tune {n}: peak {pk} above −3 dBFS");
        worst = worst.max(pk);
    }
    eprintln!("worst peak over 75 tunes: {:.2} dBFS", 20.0 * worst.log10());
}

#[test]
fn player_is_send() {
    fn assert_send<T: Send + 'static>() {}
    assert_send::<MusicPlayer>();
}
