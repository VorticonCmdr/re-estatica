//! WebAssembly CPU benchmark (built as a cdylib, driven by `re/work/music/wasm_bench.mjs`):
//!   DUMP_CHUNK=1 cargo run -p ecstatica-synth --release --example render -- 1 0 1   (and 20, 21)
//!   cargo build -p ecstatica-synth --release --example wasm_bench --target wasm32-unknown-unknown
//!   node re/work/music/wasm_bench.mjs
//! JavaScript feeds a music chunk byte by byte (`push`), then calls `start()` and times `run`.
use ecstatica_formats::music::parse_tune;
use ecstatica_synth::MusicPlayer;
use std::cell::RefCell;

struct State {
    player: MusicPlayer,
    chunk: Vec<u8>,
    buf: Vec<f32>,
}

thread_local! {
    static S: RefCell<State> = RefCell::new(State { player: MusicPlayer::new(), chunk: Vec::new(), buf: vec![0.0; 256] });
}

#[no_mangle]
pub extern "C" fn push(byte: u32) {
    S.with(|s| s.borrow_mut().chunk.push(byte as u8));
}

/// Parse the pushed chunk and start playing it (looping if the tune loops).
#[no_mangle]
pub extern "C" fn start() -> u32 {
    S.with(|s| {
        let s = &mut *s.borrow_mut();
        let t = parse_tune(&std::mem::take(&mut s.chunk));
        let n = t.notes.len() as u32;
        let l = t.loops;
        s.player.play(t, l);
        n
    })
}

/// Render `frames` frames in 128-frame blocks (an AudioWorklet quantum); returns the peak.
#[no_mangle]
pub extern "C" fn run(frames: u32, rate: u32) -> f32 {
    S.with(|s| {
        let State { player, buf, .. } = &mut *s.borrow_mut();
        let mut peak = 0f32;
        let mut left = frames as usize;
        while left > 0 {
            let n = left.min(128);
            let b = &mut buf[..n * 2];
            b.fill(0.0);
            player.render(b, rate);
            peak = b.iter().fold(peak, |m, x| m.max(x.abs()));
            left -= n;
        }
        peak
    })
}
