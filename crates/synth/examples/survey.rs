//! Render every tune of a device and report level / CPU statistics:
//! `cargo run -p ecstatica-synth --release --example survey -- [device] [seconds] [rate]`
use ecstatica_formats::disc::music_slot;
use ecstatica_formats::music::parse_tune;
use ecstatica_formats::{ChunkKind, Game};
use ecstatica_synth::MusicPlayer;
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let device: usize = a.first().and_then(|s| s.parse().ok()).unwrap_or(0);
    let secs: f64 = a.get(1).and_then(|s| s.parse().ok()).unwrap_or(30.0);
    let rate: u32 = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(48000);
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../game/ecstatica.iso"
    ))
    .unwrap();
    let g = Game::new(&bytes[..]).unwrap();
    let (mut worst_cpu, mut worst_peak) = (0f64, -200f32);
    let mut rms_all = Vec::new();
    for t in 1..=75 {
        let Some(c) = g.chunk_bytes(ChunkKind::Music, music_slot(device, t - 1)) else {
            continue;
        };
        let tune = parse_tune(c);
        let mut p = MusicPlayer::new();
        let l = tune.loops;
        p.play(tune, l);
        let frames = (secs * rate as f64) as usize;
        let mut out = vec![0f32; frames * 2];
        let t0 = Instant::now();
        for b in out.chunks_mut(1024) {
            p.render(b, rate);
        }
        let cpu = 100.0 * t0.elapsed().as_secs_f64() / secs;
        let peak = 20.0
            * out
                .iter()
                .fold(0f32, |m, x| m.max(x.abs()))
                .max(1e-9)
                .log10();
        // RMS over the audible part (blocks of 100 ms above −60 dBFS)
        let win = rate as usize / 10 * 2;
        let (mut e, mut n) = (0f64, 0usize);
        for w in out.chunks(win) {
            let ew = w.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / w.len() as f64;
            if ew > 1e-6 {
                e += ew;
                n += 1;
            }
        }
        let rms = if n > 0 {
            10.0 * (e / n as f64).log10()
        } else {
            -200.0
        };
        let lim = 20.0 * p.take_min_limiter_gain().log10();
        println!("tune {t:2}: peak {peak:6.2} dBFS  rms {rms:6.1} dBFS  limiter {lim:6.2} dB  cpu {cpu:5.2} %");
        worst_cpu = worst_cpu.max(cpu);
        worst_peak = worst_peak.max(peak);
        rms_all.push(rms);
    }
    rms_all.sort_by(|a, b| a.total_cmp(b));
    println!(
        "worst peak {worst_peak:.2} dBFS, worst cpu {worst_cpu:.2} %, median rms {:.1} dBFS",
        rms_all[rms_all.len() / 2]
    );
}
