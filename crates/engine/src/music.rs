//! Music: `StartTune n` / `StopTune` / `FadeOutTune` (docs/re/06 keywords 0x25, 0x32) driving
//! `ecstatica_synth::MusicPlayer`. Tune slot = device·75 + (n − 1) with device 0.
use ecstatica_formats::disc::music_slot;
use ecstatica_formats::music::parse_tune;
use ecstatica_formats::ChunkKind;
use ecstatica_synth::MusicPlayer;

/// Sound card section used for the tunes.
pub const DEVICE: usize = 0;
/// FadeOutTune: driver fn 0x0f with CX = 50 = a linear fade of the music master volume over 50
/// driver ticks = BIOS ticks (1/18.2065 s), then stop (docs/re/08 rev 5).
pub const FADE_SECONDS: f32 = 50.0 / 18.2065;
/// Gain of the music relative to the effects before the final soft clip (headroom: effects are
/// mixed at the mixer's master 0.6, music at 0.45, so a full-scale tune plus a few voices stays
/// mostly below the clip knee).
pub const MUSIC_GAIN: f32 = 0.45;

pub struct Music {
    player: MusicPlayer,
    /// Tune number (1-based, as in the script) last started.
    pub current: Option<i32>,
    pub started: u32,
    pub missing: u32,
    scratch: Vec<f32>,
}

impl Default for Music {
    fn default() -> Self {
        Music {
            player: MusicPlayer::new(),
            current: None,
            started: 0,
            missing: 0,
            scratch: Vec::new(),
        }
    }
}

impl Music {
    /// Slot of tune `n` (1-based) in the music section, `None` if out of range.
    pub fn slot(n: i32) -> Option<usize> {
        let n = usize::try_from(n).ok()?.checked_sub(1)?;
        (n < ecstatica_formats::disc::TUNES_PER_DEVICE).then(|| music_slot(DEVICE, n))
    }

    pub fn start(&mut self, disc: &ecstatica_formats::Game<Vec<u8>>, n: i32) {
        let Some(bytes) = Music::slot(n).and_then(|s| disc.chunk_bytes(ChunkKind::Music, s)) else {
            self.missing += 1;
            return;
        };
        if bytes.is_empty() {
            self.missing += 1;
            return;
        }
        let tune = parse_tune(bytes);
        let looping = tune.loops;
        self.player.play(tune, looping);
        self.current = Some(n);
        self.started += 1;
    }

    pub fn stop(&mut self) {
        self.player.stop();
        self.current = None;
    }

    /// StopTune (fn 7 only): stops the music but keeps the current-tune number, so a later
    /// StartTune of the same number is ignored (faithful quirk, docs/re/08 rev 5).
    pub fn halt(&mut self) {
        self.player.stop();
    }

    pub fn fade_out(&mut self) {
        self.player.fade_out(FADE_SECONDS);
    }

    pub fn is_playing(&self) -> bool {
        self.player.is_playing()
    }

    /// Add the music (scaled by [`MUSIC_GAIN`]) into `out`.
    pub fn render_add(&mut self, out: &mut [f32], rate: u32) {
        self.scratch.clear();
        self.scratch.resize(out.len(), 0.0);
        self.player.render(&mut self.scratch, rate);
        for (o, &m) in out.iter_mut().zip(self.scratch.iter()) {
            if m.is_finite() {
                *o += m * MUSIC_GAIN;
            }
        }
    }
}
