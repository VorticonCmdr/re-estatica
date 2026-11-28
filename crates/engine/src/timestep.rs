//! Fixed-timestep accumulator.
//!
//! The original advances `dt = 3 × BIOS ticks` per frame, i.e. one game tick is
//! 1/(3·18.2065 Hz) ≈ 18.31 ms (docs/re/04-actions.md, "Time base"). The clock hands out game
//! ticks; the game runs one GameFrame with dt = 3 every third tick (once per BIOS tick, like the
//! original on a fast machine), see `Game::step`.

/// Game ticks per second.
pub const TICK_HZ: f64 = 3.0 * 18.2065;
pub const TICK_MS: f64 = 1000.0 / TICK_HZ;
/// Never simulate more than this many ticks per call (spiral-of-death guard; ≈ 180 ms).
pub const MAX_STEPS: u32 = 10;

#[derive(Clone, Copy, Debug, Default)]
pub struct Clock {
    pub(crate) acc: f64,
    pub ticks: u64,
}

impl Clock {
    /// Add `dt_ms` of real time; returns how many ticks to simulate now (the caller counts them
    /// into `ticks` as it simulates them).
    pub fn advance(&mut self, dt_ms: u32) -> u32 {
        self.acc += dt_ms.min(1000) as f64;
        let mut n = 0;
        while self.acc >= TICK_MS && n < MAX_STEPS {
            self.acc -= TICK_MS;
            n += 1;
        }
        if n == MAX_STEPS && self.acc > TICK_MS {
            self.acc = 0.0; // drop the backlog
        }
        n
    }

    /// Fraction (0..1) of the current GameFrame period (3 ticks) that has elapsed since the
    /// last GameFrame ran: ticks past it plus the unspent accumulator. The presentation α of
    /// SmoothAnimation (`crate::anim`).
    pub fn frame_phase(&self) -> f64 {
        (((self.ticks % 3) as f64 * TICK_MS + self.acc) / (3.0 * TICK_MS)).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn steady_rate() {
        let mut c = Clock::default();
        let mut total = 0;
        for i in 0..600 {
            total += c.advance(if i % 3 == 0 { 17 } else { 16 }); // ~60 fps for 10 s
        }
        let expect = (600.0 * 16.333 / TICK_MS) as i64;
        assert!((total as i64 - expect).abs() <= 2, "{total} vs {expect}");
    }
    #[test]
    fn irregular_and_capped() {
        let mut c = Clock::default();
        assert_eq!(c.advance(5), 0);
        assert_eq!(c.advance(14), 1);
        assert_eq!(c.advance(100), 5);
        assert_eq!(c.advance(60_000), MAX_STEPS);
        assert_eq!(c.advance(0), 0);
    }
}
