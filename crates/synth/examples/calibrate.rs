//! Measure every GM program's loudness (max 100 ms RMS of a held note at keys 48 and 67, dry,
//! velocity 100, volume 127) and print a new `TRIM` table that equalises them.
//! `cargo run -p ecstatica-synth --release --example calibrate`
use ecstatica_formats::music::{Control, ControlKind, Note, Tune};
use ecstatica_synth::{patches, MusicPlayer};
use std::collections::BTreeMap;

const RATE: u32 = 48000;

fn tune(program: u8, key: u8) -> Tune {
    tune_on(0, program, key)
}

fn tune_on(ch: u8, program: u8, key: u8) -> Tune {
    let c = |kind, a, b| Control {
        t: 0,
        ch,
        kind,
        a,
        b,
    };
    // ppq 96, tempo 125 → 5 ms per tick; note held 2.5 s, then 1.5 s release
    Tune {
        ppq: 96,
        tempo: 125,
        ticks: 800,
        seconds: 4.0,
        loops: false,
        notes: vec![Note {
            t: 1,
            d: 500,
            ch,
            key,
            vel: 100,
            track: 0,
        }],
        controls: vec![
            c(ControlKind::Program, program, 0),
            c(ControlKind::Volume, 127, 0),
            c(ControlKind::Pan, 64, 0),
        ],
        tracks: vec![],
        bytes: 0,
        unknown: BTreeMap::new(),
    }
}

pub fn loudness(program: u8, key: u8) -> f32 {
    loudness_of(tune(program, key))
}

fn loudness_of(t: Tune) -> f32 {
    let mut p = MusicPlayer::new();
    p.set_dry_only(true);
    p.play(t, false);
    let mut out = vec![0f32; RATE as usize * 4 * 2];
    p.render(&mut out, RATE);
    let win = RATE as usize / 10;
    let mut best = 0f64;
    for w in out.chunks(win * 2) {
        let e = w.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / w.len() as f64;
        best = best.max(e);
    }
    (10.0 * best.max(1e-20).log10()) as f32
}

fn main() {
    let target = -20.0f32;
    if std::env::args().nth(1).as_deref() == Some("drums") {
        for kit in [0u8, 48] {
            for key in 27..=88u8 {
                if patches::drum(patches::Kit::from_program(kit), key).is_some() {
                    eprintln!(
                        "kit {kit:2} key {key}: {:6.1} dB",
                        loudness_of(tune_on(9, kit, key))
                    );
                }
            }
        }
        return;
    }
    let mut trims = Vec::new();
    for prog in 0..128u8 {
        let keys: &[u8] = match prog {
            32..=39 | 43 | 58 => &[36, 48],
            47 => &[41, 53],
            119..=127 => &[60],
            _ => &[48, 67],
        };
        let db: f32 = keys.iter().map(|&k| loudness(prog, k)).sum::<f32>() / keys.len() as f32;
        let t = patches::trim(prog) * 10f32.powf((target - db) / 20.0);
        eprintln!(
            "{prog:3} {:<22} {db:6.1} dB → trim {t:.3}",
            NAMES[prog as usize]
        );
        trims.push(t.clamp(0.05, 20.0));
    }
    println!("const TRIM: [f32; 128] = [");
    for row in trims.chunks(8) {
        println!(
            "    {},",
            row.iter()
                .map(|t| format!("{t:.3}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    println!("];");
}

const NAMES: [&str; 128] = [
    "Acoustic Grand Piano",
    "Bright Piano",
    "Electric Grand",
    "Honky-tonk",
    "Electric Piano 1",
    "Electric Piano 2",
    "Harpsichord",
    "Clavinet",
    "Celesta",
    "Glockenspiel",
    "Music Box",
    "Vibraphone",
    "Marimba",
    "Xylophone",
    "Tubular Bells",
    "Dulcimer",
    "Drawbar Organ",
    "Percussive Organ",
    "Rock Organ",
    "Church Organ",
    "Reed Organ",
    "Accordion",
    "Harmonica",
    "Tango Accordion",
    "Nylon Guitar",
    "Steel Guitar",
    "Jazz Guitar",
    "Clean Guitar",
    "Muted Guitar",
    "Overdrive Guitar",
    "Distortion Guitar",
    "Guitar Harmonics",
    "Acoustic Bass",
    "Finger Bass",
    "Pick Bass",
    "Fretless Bass",
    "Slap Bass 1",
    "Slap Bass 2",
    "Synth Bass 1",
    "Synth Bass 2",
    "Violin",
    "Viola",
    "Cello",
    "Contrabass",
    "Tremolo Strings",
    "Pizzicato Strings",
    "Harp",
    "Timpani",
    "String Ensemble 1",
    "String Ensemble 2",
    "Synth Strings 1",
    "Synth Strings 2",
    "Choir Aahs",
    "Voice Oohs",
    "Synth Voice",
    "Orchestra Hit",
    "Trumpet",
    "Trombone",
    "Tuba",
    "Muted Trumpet",
    "French Horn",
    "Brass Section",
    "Synth Brass 1",
    "Synth Brass 2",
    "Soprano Sax",
    "Alto Sax",
    "Tenor Sax",
    "Baritone Sax",
    "Oboe",
    "English Horn",
    "Bassoon",
    "Clarinet",
    "Piccolo",
    "Flute",
    "Recorder",
    "Pan Flute",
    "Blown Bottle",
    "Shakuhachi",
    "Whistle",
    "Ocarina",
    "Square Lead",
    "Saw Lead",
    "Calliope",
    "Chiff Lead",
    "Charang",
    "Voice Lead",
    "Fifths Lead",
    "Bass + Lead",
    "New Age Pad",
    "Warm Pad",
    "Polysynth",
    "Choir Pad",
    "Bowed Pad",
    "Metallic Pad",
    "Halo Pad",
    "Sweep Pad",
    "Rain",
    "Soundtrack",
    "Crystal",
    "Atmosphere",
    "Brightness",
    "Goblins",
    "Echoes",
    "Sci-Fi",
    "Sitar",
    "Banjo",
    "Shamisen",
    "Koto",
    "Kalimba",
    "Bagpipe",
    "Fiddle",
    "Shanai",
    "Tinkle Bell",
    "Agogo",
    "Steel Drums",
    "Woodblock",
    "Taiko",
    "Melodic Tom",
    "Synth Drum",
    "Reverse Cymbal",
    "Fret Noise",
    "Breath Noise",
    "Seashore",
    "Bird Tweet",
    "Telephone",
    "Helicopter",
    "Applause",
    "Gunshot",
];
