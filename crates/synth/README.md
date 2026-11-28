# ecstatica-synth

The software synthesiser that plays Ecstatica's "Sound Images" music. It is written in pure Rust,
has no dependencies and no `unsafe`, and builds for `wasm32-unknown-unknown`. It is aimed at the
General MIDI / Roland SCC-1 arrangement (device 0, slot = `0 * 75 + tune - 1`).

```rust
let mut p = MusicPlayer::new();          // builds the shared wavetables (~1 MB, a few ms)
p.play(tune, tune.loops);                // replaces whatever is playing (old voices fade in 12 ms)
p.render(&mut out, 48_000);              // ADDS interleaved stereo f32, any block size, any rate
p.fade_out(2.0); p.stop(); p.set_volume(0.8); p.is_playing();
```

There are a few extras: `with_seed`, `play_ref`, `set_tempo_scale` (seconds per tick =
`60 / (tempo · ppq) / scale`), `position_seconds`, `loop_count`, `active_voices`, `take_peak` and
`take_min_limiter_gain`.

## Design

* **Timing.** All processing runs in fixed 32-frame chunks on a global sample grid. `render` copies
  whole or partial chunks out of a one-chunk buffer, so the output is bit-identical for any block
  size (this is tested with blocks of 1, 7, 128, 333, 8192 and one big block). Note-offs, controls
  and note-ons are merged into one sorted event list (offs first, then controls, then ons within a
  tick). Each event takes effect at its exact sample, `ceil(tick · samples_per_tick)`, by splitting
  the chunk. Looping tunes wrap at `tune.ticks` (all tracks of every looping tune have the same
  length). Voices that are still ringing carry over the wrap, and channel state is not reset, so
  there is no click.
* **Oscillators.** Band-limited wavetables are built once by inverse FFT: 11 waveforms (sine,
  triangle, saw, square, 25 % pulse, drawbar organ, principal pipe, double reed, clarinet,
  1/h² "soft", 1/h^0.75 "bright"), with one mip level per octave. Each is played with
  linear-interpolation reads. Inharmonic power stays below −60 dB up to 5.5 kHz, against −9 to −26 dB
  for a naive saw (`tables::tests::no_aliasing`). There are also 2-operator FM operators (bells,
  electric piano, mallets, "Echo Drops") with a decaying index clamped below Nyquist, plus white
  noise from a seedable xorshift generator.
* **Voices.** Each voice has up to 4 oscillators, two amplitude ADSRs (for example a percussive
  layer over a pad), a filter envelope, a TPT state-variable low-pass (12 dB/oct, or 24 dB/oct for
  sung, bowed, brass and pad sounds), key and velocity tracking of the cutoff, delayed vibrato,
  tremolo, a pitch envelope and pitch bend (±2 semitones, 0x40 = centre, about 4 ms of smoothing).
  There are 32 voices (the SCC-1 had 24). A stolen voice (the quietest releasing one, otherwise the
  oldest) fades out over 6 ms in one of 8 extra slots.
* **Patches.** All 128 GM programs are covered by family builders plus per-program voicings, tuned
  towards the GS sounds the score uses most: strings 48/49, choir 52/91 (with pitch-independent
  vocal formants per channel), Echo Drops 102, Goblin 101, Soundtrack 97, Polysynth 90, fretless
  bass 35, Fifths 86 and church organ 19. Per-program loudness trims are measured by
  `examples/calibrate.rs` so that every program plays a held note at the same short-term RMS.
* **Drums.** Channel 10 always plays drums. Program 48 selects the GS Orchestra kit (concert bass
  drum and snare, pitched timpani on keys 41–53, concert cymbals, castanets, applause), which is the
  only kit the game's GM tunes select besides Standard. Everything else uses a GM Standard kit
  synthesised from up to 3 swept partials plus filtered noise, with choke groups (hi-hat, triangle,
  surdo) and per-instrument panning.
* **Channels.** Program, volume (CC7 and `Volume`), expression (CC11), pan (constant power), bend,
  modulation (CC1, vibrato), sustain (CC64), reverb send (CC91), chorus send (CC93), and CC120,
  CC121 and CC123 are all handled. Gains ramp across each chunk, so volume sweeps don't zipper.
* **Bus.** Effects are an 8-line FDN reverb (Hadamard mixing, damping, slowly modulated delays,
  diffusers; T60 ≈ 2.5 s), a quadrature stereo chorus and a damped ping-pong echo (used by Echo
  Drops and the other FX patches). These are followed by a 28 Hz high-pass, a gentle RMS
  compressor (−20 dBFS, 2.5:1), a 1.5 ms look-ahead peak limiter (threshold −4 dBFS) and a tanh
  soft clip that cannot exceed −3 dBFS. Master volume and fade are applied after the limiter.
* **Idle.** When nothing is sequenced, no voice sounds and the tails have decayed below −140 dBFS,
  the player clears its state and `render` returns at once without touching the buffer.
  Denormals are flushed in every feedback path.

## Measured cost and levels (Apple Silicon, release build, 48 kHz)

| | native | wasm32 (Node 25, 128-frame blocks) |
|---|---|---|
| tune 1 (1543 notes, 10 channels incl. drums) | 2.5 % of one core | 2.8 % |
| tune 20 (1423 notes, 13 channels) | 2.2 % | 2.6 % |
| tune 21 (2961 notes, 12 channels) | 1.6 % | 2.4 % |
| worst of all 75 device-0 tunes | 2.9 % | |

These are well inside the 15 % budget. The numbers come from `examples/survey.rs`, `examples/render.rs`
and `re/work/music/wasm_bench.mjs`.

Levels for the first 30 s of each of the 75 device-0 tunes (`examples/survey.rs`):

* The worst peak is −3.99 dBFS, and the limiter reduces gain by at most 2.2 dB.
* The median RMS of the audible parts is −23 dBFS. It ranges from −18 dBFS (dense orchestral
  tunes) to −32 dBFS (sparse ambient ones), as written.

## Verification

* `cargo test -p ecstatica-synth` runs 18 tests. The tests that need the game data skip if
  `game/ecstatica.iso` is absent. The suite covers:
  * silence when idle, stopped or faded;
  * one-shot end;
  * block-size independence (synthetic and disc);
  * determinism and seeding;
  * sample-accurate onsets (±1 sample against `ceil(tick · spt)`);
  * tempo scale;
  * voice limit and stealing;
  * volume;
  * 8–96 kHz rates;
  * loop continuity (disc tune 45 and a synthetic one);
  * all 75 tunes × 20 s being finite, free of subnormals and at or below −3 dBFS;
  * aliasing.
* `re/work/music/analyze.py` (numpy) reports the spectral centroid, envelope shape and harmonicity
  per program and family, the drum kit, the reverb tail (T60 2.5 s, no modal peaks beyond noise
  statistics), and the onset timing of rendered tunes against their note lists. The onset curve
  lags the notes by 0 ± 3 ms for percussive tunes, and by the attack time for string pads. Its
  output is in `re/work/music/analysis.txt`.

## Tools

```sh
cargo run -p ecstatica-synth --release --example render -- <tune 1..75> [device] [seconds] [rate]
                                    # → re/work/music/tune_NN_devD.wav (+ .notes.csv; DUMP_CHUNK=1 → .bin)
cargo run -p ecstatica-synth --release --example survey -- [device] [seconds]   # levels + CPU, all tunes
cargo run -p ecstatica-synth --release --example calibrate                      # regenerate patches::TRIM
cargo run -p ecstatica-synth --release --example bounce                         # per-program WAVs for analyze.py
cargo run -p ecstatica-synth --example inspect -- [device]                      # programs / channels / polyphony
cargo build -p ecstatica-synth --release --example wasm_bench --target wasm32-unknown-unknown \
  && node re/work/music/wasm_bench.mjs
```
