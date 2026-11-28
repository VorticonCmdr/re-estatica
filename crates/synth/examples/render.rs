//! Render a tune to a 16-bit stereo WAV:
//! `cargo run -p ecstatica-synth --release --example render -- <tune 1..75> [device] [seconds] [rate]`
//! → `re/work/music/tune_<dd>_dev<d>.wav`. Prints CPU cost and levels.
use ecstatica_formats::disc::music_slot;
use ecstatica_formats::music::parse_tune;
use ecstatica_formats::{ChunkKind, Game};
use ecstatica_synth::MusicPlayer;
use std::io::Write;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let tune_no: usize = args
        .first()
        .and_then(|s| s.parse().ok())
        .filter(|t| (1..=75).contains(t))
        .unwrap_or_else(|| {
            eprintln!("usage: render <tune 1..75> [device 0..4] [seconds] [rate]");
            std::process::exit(2)
        });
    let device: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let rate: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(48000);
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let bytes =
        std::fs::read(format!("{root}/game/ecstatica.iso")).expect("read game/ecstatica.iso");
    let game = Game::new(&bytes[..]).expect("parse disc");
    let chunk = game
        .chunk_bytes(ChunkKind::Music, music_slot(device, tune_no - 1))
        .expect("empty music slot");
    let tune = parse_tune(chunk);
    if std::env::var_os("DUMP_CHUNK").is_some() {
        let dir = format!("{root}/re/work/music");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(format!("{dir}/tune_{tune_no:02}_dev{device}.bin"), chunk).unwrap();
    }
    let notes_csv: String = {
        let mut prog = [0u8; 16];
        let mut ci = 0;
        let mut s = String::from("t_seconds,ch,key,vel,program,dur_seconds\n");
        for n in &tune.notes {
            while ci < tune.controls.len() && tune.controls[ci].t <= n.t {
                let c = tune.controls[ci];
                if c.kind == ecstatica_formats::music::ControlKind::Program {
                    prog[(c.ch & 15) as usize] = c.a;
                }
                ci += 1;
            }
            let ts = tune.tick_seconds();
            s += &format!(
                "{:.6},{},{},{},{},{:.6}\n",
                n.t as f64 * ts,
                n.ch,
                n.key,
                n.vel,
                prog[(n.ch & 15) as usize],
                n.d as f64 * ts
            );
        }
        s
    };
    let seconds: f64 = args
        .get(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(if tune.loops {
            tune.seconds.min(120.0)
        } else {
            tune.seconds + 4.0
        });
    println!(
        "tune {tune_no} device {device}: {} notes, tempo {} ppq {}, {:.1} s, loops {} → rendering {seconds:.1} s at {rate} Hz",
        tune.notes.len(),
        tune.tempo,
        tune.ppq,
        tune.seconds,
        tune.loops
    );
    let mut p = MusicPlayer::new();
    let loops = tune.loops;
    p.play(tune, loops);
    let frames = (seconds * rate as f64) as usize;
    let mut out = vec![0f32; frames * 2];
    let block = 512;
    let t0 = Instant::now();
    let mut max_voices = 0;
    for c in out.chunks_mut(block * 2) {
        p.render(c, rate);
        max_voices = max_voices.max(p.active_voices());
    }
    let el = t0.elapsed().as_secs_f64();
    let peak = out.iter().fold(0f32, |m, x| m.max(x.abs()));
    let rms =
        (out.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / out.len().max(1) as f64).sqrt();
    println!(
        "CPU {:.2} % of one core ({:.1} ms per second of audio), peak {:.2} dBFS, RMS {:.1} dBFS, max voices {max_voices}, min limiter gain {:.2} dB",
        100.0 * el / seconds,
        1000.0 * el / seconds,
        20.0 * peak.max(1e-9).log10(),
        20.0 * rms.max(1e-12).log10(),
        20.0 * p.take_min_limiter_gain().log10()
    );
    let dir = format!("{root}/re/work/music");
    std::fs::create_dir_all(&dir).unwrap();
    let path = format!("{dir}/tune_{tune_no:02}_dev{device}.wav");
    write_wav(&path, &out, rate).unwrap();
    std::fs::write(
        format!("{dir}/tune_{tune_no:02}_dev{device}.notes.csv"),
        notes_csv,
    )
    .unwrap();
    println!("wrote {path}");
}

fn write_wav(path: &str, s: &[f32], rate: u32) -> std::io::Result<()> {
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    let data = (s.len() * 2) as u32;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&2u16.to_le_bytes())?;
    f.write_all(&rate.to_le_bytes())?;
    f.write_all(&(rate * 4).to_le_bytes())?;
    f.write_all(&4u16.to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&data.to_le_bytes())?;
    for x in s {
        let v = (x.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        f.write_all(&v.to_le_bytes())?;
    }
    f.flush()
}
