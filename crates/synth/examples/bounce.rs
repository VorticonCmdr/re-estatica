//! Bounce single notes of every GM program (key 60, velocity 100, held 2 s, dry) and every
//! drum key to `re/work/music/patches/` for offline analysis (`re/work/music/analyze.py`).
//! `cargo run -p ecstatica-synth --release --example bounce`
use ecstatica_formats::music::{Control, ControlKind, Note, Tune};
use ecstatica_synth::MusicPlayer;
use std::collections::BTreeMap;
use std::io::Write;

const RATE: u32 = 48000;

fn one(ch: u8, program: u8, key: u8, dry: bool) -> Vec<f32> {
    let c = |kind, a, b| Control {
        t: 0,
        ch,
        kind,
        a,
        b,
    };
    let tune = Tune {
        ppq: 96,
        tempo: 125, // 5 ms per tick
        ticks: 700,
        seconds: 3.5,
        loops: false,
        notes: vec![Note {
            t: 1,
            d: 400,
            ch,
            key,
            vel: 100,
            track: 0,
        }],
        controls: vec![
            c(ControlKind::Program, program, 0),
            c(ControlKind::Volume, 127, 0),
            c(ControlKind::Cc, 91, 127),
        ],
        tracks: vec![],
        bytes: 0,
        unknown: BTreeMap::new(),
    };
    let mut p = MusicPlayer::new();
    p.set_dry_only(dry);
    p.play(tune, false);
    let mut out = vec![0f32; RATE as usize * 7 / 2 * 2];
    p.render(&mut out, RATE);
    out
}

fn main() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../re/work/music/patches");
    std::fs::create_dir_all(dir).unwrap();
    for prog in 0..128u8 {
        write_wav(
            &format!("{dir}/p{prog:03}.wav"),
            &one(0, prog, 60, true),
            RATE,
        )
        .unwrap();
    }
    for prog in [48u8, 52, 91, 101, 102, 19, 115, 127] {
        write_wav(
            &format!("{dir}/wet_p{prog:03}.wav"),
            &one(0, prog, 60, false),
            RATE,
        )
        .unwrap();
    }
    for kit in [0u8, 48] {
        for key in 27..=88u8 {
            write_wav(
                &format!("{dir}/d{kit:02}_{key:02}.wav"),
                &one(9, kit, key, true),
                RATE,
            )
            .unwrap();
        }
    }
    println!("wrote {dir}");
}

fn write_wav(path: &str, s: &[f32], rate: u32) -> std::io::Result<()> {
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    let data = (s.len() * 2) as u32;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    for v in [1u16, 2] {
        f.write_all(&v.to_le_bytes())?;
    }
    f.write_all(&rate.to_le_bytes())?;
    f.write_all(&(rate * 4).to_le_bytes())?;
    for v in [4u16, 16] {
        f.write_all(&v.to_le_bytes())?;
    }
    f.write_all(b"data")?;
    f.write_all(&data.to_le_bytes())?;
    for x in s {
        f.write_all(&((x.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes())?;
    }
    f.flush()
}
