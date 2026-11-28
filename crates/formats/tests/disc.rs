//! Integration tests against the real disc image at `game/ecstatica.iso` (skipped if absent).
use ecstatica_formats::actor::*;
use ecstatica_formats::disc::music_slot;
use ecstatica_formats::fant::NameKind;
use ecstatica_formats::image::{decode_mhwanh, decode_view, is_mhwanh};
use ecstatica_formats::music::{parse_tune, TrackEnd};
use ecstatica_formats::{ChunkKind, Game};
use std::sync::OnceLock;

fn iso_bytes() -> Option<&'static [u8]> {
    static BYTES: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    BYTES
        .get_or_init(|| {
            let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../game/ecstatica.iso");
            match std::fs::read(path) {
                Ok(b) => Some(b),
                Err(e) => {
                    eprintln!("skipping disc tests: cannot read {path}: {e}");
                    None
                }
            }
        })
        .as_deref()
}

fn game() -> Option<Game<&'static [u8]>> {
    iso_bytes().map(|b| Game::new(b).expect("disc parses"))
}

macro_rules! game_or_skip {
    () => {
        match game() {
            Some(g) => g,
            None => return,
        }
    };
}

fn near(a: Vec3, b: Vec3, tol: f64) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() <= tol)
}

#[test]
fn iso_entries() {
    let g = game_or_skip!();
    let files = g.iso.entries().iter().filter(|e| !e.dir).count();
    let dirs = g.iso.entries().iter().filter(|e| e.dir).count();
    assert_eq!(files, 258);
    assert_eq!(dirs, 5);
    assert!(g.iso.has("views/0002.raw"));
    assert!(g.iso.file("VIEWS").is_none(), "directories are not files");
    assert!(g.iso.file("NOPE.TXT").is_none());
    let root: Vec<_> = g.iso.list("").iter().map(|e| e.path.clone()).collect();
    assert!(root.contains(&"CODE".to_string()) && root.contains(&"OFFSETS".to_string()));
    assert!(g.iso.list("code").iter().any(|e| e.path == "CODE/ECSTATIC.FAN"));
    // TS order (localeCompare): '_' sorts before letters.
    let paths: Vec<_> = g.iso.entries().iter().map(|e| e.path.as_str()).collect();
    let a = paths.iter().position(|p| *p == "E_CONFIG").unwrap();
    let b = paths.iter().position(|p| *p == "ECST4MEG.EXE").unwrap();
    assert!(a < b);
}

#[test]
fn main_fan() {
    let g = game_or_skip!();
    let m = &g.main;
    assert!(!m.compact);
    assert_eq!(m.codes.len(), 1405);
    assert!(m.codes.iter().any(|c| !c.lines.is_empty() && !c.tokens.is_empty()));
    let w = m.world.as_ref().expect("world block");
    assert_eq!(w.cameras.len(), 250);
    assert_eq!(w.section_count, 24034);
    assert_eq!(w.sections.len(), 24034 * 10);
    assert_eq!(w.map_areas.len(), 74);
    assert_eq!(w.sector_map.len(), 128 * 128);
    assert!(w.section(24033).is_some() && w.section(24034).is_none());
    let covered = (0..128 * 128).filter(|&s| !w.sector_cameras(s).is_empty()).count();
    assert!(covered > 0);
    for s in 0..128 * 128 {
        let r = w.sector_range(s).unwrap();
        assert!(r.start <= r.end && r.end <= w.section_count);
    }
}

#[test]
fn slots() {
    let g = game_or_skip!();
    assert_eq!(g.offsets.len(), 3525);
    let n = |k| g.indices(k).len();
    assert_eq!(n(ChunkKind::Scene), 732);
    assert_eq!(n(ChunkKind::Actor), 323);
    assert_eq!(n(ChunkKind::Action), 669);
    assert_eq!(n(ChunkKind::Rep), 105);
    assert_eq!(n(ChunkKind::Sound), 339);
    assert_eq!(n(ChunkKind::Music), 363);
    for k in [ChunkKind::Scene, ChunkKind::Actor, ChunkKind::Action, ChunkKind::Rep, ChunkKind::Sound] {
        for i in g.indices(k) {
            let f = g.chunk(k, i).unwrap().unwrap();
            assert!(f.compact);
            assert!(g.chunk_size(k, i) > 0);
        }
    }
    assert!(g.chunk(ChunkKind::Actor, 499).unwrap().is_none() || g.chunk_offset(ChunkKind::Actor, 499).is_some());
    assert_eq!(g.chunk_offset(ChunkKind::Actor, 500), None);
    assert_eq!(g.palette.len(), 768);
}

#[test]
fn view_0002() {
    let g = game_or_skip!();
    let p = g.view_path(2).unwrap();
    let b = g.iso.file(&p).unwrap();
    let v = decode_view(b).unwrap();
    assert_eq!(v.colour.len(), 64000);
    assert_eq!(v.depth.len(), 64000);
    assert_eq!(v.colour_bytes, 44222);
    assert_eq!(v.depth_bytes, 43709);
    assert_eq!(v.trailer.len() as i64, v.tail_bytes(b.len()));
    for p in g.view_paths() {
        decode_view(g.iso.file(&p).unwrap()).unwrap();
    }
}

#[test]
fn images() {
    let g = game_or_skip!();
    let paths = g.image_paths();
    assert!(!paths.is_empty());
    for p in paths {
        let b = g.iso.file(&p).unwrap();
        assert!(is_mhwanh(b));
        let img = decode_mhwanh(b).unwrap();
        assert_eq!(img.palette.len(), 768);
        assert_eq!(img.pixels.len() as u32, img.width * img.height);
    }
}

#[test]
fn sound_0() {
    let g = game_or_skip!();
    assert_eq!(g.name(NameKind::Sound, 0), "bats");
    let s = g.sound(0).unwrap();
    assert_eq!(s.rate, 11000);
    assert_eq!(s.pcm.len(), 7177);
    for i in g.indices(ChunkKind::Sound) {
        assert!(g.sound(i).is_some_and(|s| s.rate > 0));
    }
}

#[test]
fn subtitles() {
    let g = game_or_skip!();
    let de = g.subtitles("GERMAN.TXT");
    let fr = g.subtitles("FRENCH.TXT");
    assert!(!de.is_empty() && !fr.is_empty());
    // Latin-1 vs CP850 heuristic: both files should decode to real accented letters.
    assert!(de.iter().any(|s| s.text.contains(['ä', 'ö', 'ü', 'ß', 'Ä', 'Ö', 'Ü'])));
    assert!(fr.iter().any(|s| s.text.contains(['é', 'è', 'à', 'ç', 'ê'])));
    assert!(g.subtitles("MISSING.TXT").is_empty());
}

#[test]
fn actor_0_rest_pose() {
    let g = game_or_skip!();
    let a = build_actor(0, &g.name(NameKind::Actor, 0), &g.actor_events(0), |i| g.name(NameKind::Part, i));
    assert_eq!(a.name, "fdinhe");
    assert_eq!(a.parts.len(), 43);
    assert_eq!(a.limbs.len(), 4);
    let pose = base_pose(&a);
    let s = solve_pose(&a, &pose, true);
    let joint = |name: &str| {
        let id = a.parts.values().find(|p| p.name == name).unwrap_or_else(|| panic!("part {name}")).id;
        s[&id].t
    };
    assert!(near(joint("Body"), [-8.0, -384.0, 40.0], 0.2));
    assert!(near(joint("Left shin"), [-43.9, -192.8, 60.5], 0.2));
    assert!(near(joint("Left foot"), [-37.0, -17.0, 0.0], 0.2));
    assert!(near(joint("Left hand"), [-138.0, -393.0, 17.0], 0.2));
    assert!(near(joint("Head"), [-8.0, -621.1, 47.9], 0.2));
}

#[test]
fn every_actor_solves_finite() {
    let g = game_or_skip!();
    for i in g.indices(ChunkKind::Actor) {
        let a = build_actor(i as i32, "", &g.actor_events(i), |i| i.to_string());
        let pose = base_pose(&a);
        for ik in [true, false] {
            let s = solve_pose(&a, &pose, ik);
            assert_eq!(s.len(), a.parts.len(), "actor {i}");
            for v in s.values() {
                assert!(v.t.iter().chain(&v.c).chain(&v.r).all(|x| x.is_finite()), "actor {i}");
            }
        }
    }
}

#[test]
fn action_7() {
    let g = game_or_skip!();
    let act = build_action(7, &g.name(NameKind::Action, 7), &g.action_events(7));
    assert_eq!(act.duration, 70);
    assert_eq!(act.key_times.len(), 10);
    assert_eq!(act.tracks.len(), 21);
    assert!(act.key_times.iter().all(|&k| k <= 65535));
    // Sampling on actor 0 stays finite, also placed in the world.
    let a = build_actor(0, "", &g.actor_events(0), |i| i.to_string());
    let base = base_pose(&a);
    for t in [0.0, 10000.0, 32768.0, 65535.0] {
        let mut s = solve_pose(&a, &sample_action(&base, &act, t, true), true);
        place_in_world(&mut s, [100.0, 0.0, -50.0], [0.0, 16384.0, 0.0]);
        assert!(s.values().all(|v| v.c.iter().all(|x| x.is_finite())));
    }
}

#[test]
fn actions_and_scenes_build() {
    let g = game_or_skip!();
    for i in g.indices(ChunkKind::Action) {
        let act = build_action(i as i32, "", &g.action_events(i));
        assert!(act.duration >= 1);
    }
    let mut cues = 0;
    for i in g.indices(ChunkKind::Scene) {
        let sc = build_scene(i as i32, "", &g.scene_events(i));
        assert!(sc.length >= 1);
        cues += sc.tracks.iter().map(|t| t.cues.len()).sum::<usize>();
    }
    assert!(cues > 0);
}

#[test]
fn music() {
    let g = game_or_skip!();
    let (mut unequal_loop_tunes, mut unequal_stop_tunes) = (0, 0);
    for i in g.indices(ChunkKind::Music) {
        let t = parse_tune(g.chunk_bytes(ChunkKind::Music, i).unwrap());
        assert!(!t.tracks.is_empty(), "slot {i}");
        // Looping tracks always share the tune length. (Not true for every track: 43 slots have
        // 'stop' tracks that end early, and slots 77/78 contain an empty 0-tick track — the TS
        // parser reports exactly the same.)
        let looping: Vec<_> = t.tracks.iter().filter(|tr| tr.ends == TrackEnd::Loop).collect();
        assert!(looping.iter().all(|tr| tr.ticks == t.ticks), "slot {i}: unequal looping track lengths");
        assert_eq!(t.loops, !looping.is_empty());
        if t.loops {
            unequal_loop_tunes += t.tracks.iter().any(|tr| tr.ticks != t.ticks && tr.ticks != 0) as usize;
        } else {
            unequal_stop_tunes += t.tracks.iter().any(|tr| tr.ticks != t.ticks) as usize;
        }
        assert!(t.notes.iter().all(|n| n.d >= 1));
    }
    assert_eq!(unequal_loop_tunes, 0);
    assert_eq!(unequal_stop_tunes, 41);
    let t = parse_tune(g.chunk_bytes(ChunkKind::Music, music_slot(0, 0)).unwrap());
    assert_eq!(t.tempo, 80);
    assert_eq!(t.ppq, 96);
    assert_eq!(t.ticks, 12288);
    assert_eq!(t.tracks.len(), 10);
    assert_eq!(t.notes.len(), 1543);
    assert!(t.loops);
}

/// Truncated / corrupted inputs must never panic.
#[test]
fn corrupted_chunks_do_not_panic() {
    let g = game_or_skip!();
    let archive = g.archive();
    let mut seed = 0x1234_5678u32;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for k in [ChunkKind::Actor, ChunkKind::Action, ChunkKind::Scene, ChunkKind::Sound, ChunkKind::Music] {
        for i in g.indices(k).into_iter().step_by(31) {
            let raw = g.chunk_bytes(k, i).unwrap();
            for cut in [0, 1, 4, 10, 33, raw.len() / 2, raw.len().saturating_sub(1)] {
                let mut b = raw[..cut.min(raw.len())].to_vec();
                let _ = ecstatica_formats::Fant::parse(&b, 0);
                let _ = parse_tune(&b);
                let _ = decode_view(&b);
                let _ = decode_mhwanh(&b);
                if !b.is_empty() {
                    for _ in 0..8 {
                        let n = b.len();
                        b[rnd() as usize % n] = rnd() as u8;
                    }
                    if let Ok(f) = ecstatica_formats::Fant::parse(&b, 0) {
                        let a = build_actor(0, "", &f.actor, |i| i.to_string());
                        let _ = solve_pose(&a, &base_pose(&a), true);
                        let _ = build_action(0, "", &f.action);
                        let _ = build_scene(0, "", &f.scene);
                    }
                    let _ = parse_tune(&b);
                    let _ = decode_view(&b);
                }
            }
        }
    }
    let _ = archive;
    let _ = ecstatica_formats::Iso::new(&archive[..archive.len().min(40000)]);
}
