//! Print a summary of every tune of a device: `cargo run -p ecstatica-synth --example inspect -- [device]`.
use ecstatica_formats::disc::music_slot;
use ecstatica_formats::music::{parse_tune, ControlKind};
use ecstatica_formats::{ChunkKind, Game};
use std::collections::BTreeMap;

fn main() {
    let dev: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../game/ecstatica.iso");
    let bytes = std::fs::read(path).expect("read iso");
    let g = Game::new(&bytes[..]).expect("parse iso");
    let mut progs: BTreeMap<u8, usize> = BTreeMap::new();
    let mut ccs: BTreeMap<u8, usize> = BTreeMap::new();
    for t in 1..=75 {
        let Some(c) = g.chunk_bytes(ChunkKind::Music, music_slot(dev, t - 1)) else {
            println!("{t}: empty");
            continue;
        };
        let tune = parse_tune(c);
        // max polyphony
        let mut ev: Vec<(u32, i32)> = tune
            .notes
            .iter()
            .flat_map(|n| [(n.t, 1), (n.t + n.d, -1)])
            .collect();
        ev.sort();
        let (mut cur, mut mx) = (0, 0);
        for (_, d) in ev {
            cur += d;
            mx = mx.max(cur);
        }
        let mut chprog: BTreeMap<u8, Vec<u8>> = BTreeMap::new();
        for c in &tune.controls {
            match c.kind {
                ControlKind::Program => {
                    *progs.entry(c.a).or_default() += 1;
                    let v = chprog.entry(c.ch).or_default();
                    if !v.contains(&c.a) {
                        v.push(c.a)
                    }
                }
                ControlKind::Cc => *ccs.entry(c.a).or_default() += 1,
                _ => {}
            }
        }
        let chans: std::collections::BTreeSet<u8> = tune.notes.iter().map(|n| n.ch).collect();
        let bends = tune
            .controls
            .iter()
            .filter(|c| c.kind == ControlKind::Bend)
            .count();
        println!("{t:2}: ppq {} tempo {} ticks {} {:.1}s loops {} notes {} poly {} ch {:?} progs {:?} bends {} unk {:?}",
            tune.ppq, tune.tempo, tune.ticks, tune.seconds, tune.loops, tune.notes.len(), mx, chans, chprog, bends, tune.unknown);
    }
    println!("programs: {progs:?}\nccs: {ccs:?}");
}
