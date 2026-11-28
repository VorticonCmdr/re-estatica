//! Monotone piecewise-cubic Hermite interpolation (three-point tangents with the Fritsch–Carlson clamp)
//! through the corners of the original's piecewise-linear trajectories.
//!
//! * passes through every corner at its time (same key values at the same key times);
//! * C1 wherever neighbouring segments exist; tangent 0 at local extrema and where a channel
//!   holds, so the curve never leaves the range of the two corners of a segment (no overshoot
//!   through floors or joint limits);
//! * reproduces straight lines: collinear corners keep the linear motion (planted IK feet stay
//!   planted);
//! * zero-length segments (two corners at one time = a jump in the original) break the curve:
//!   the tangents next to them are one-sided.

/// Segments shorter than this (game ticks) are jumps.
const EPS: f64 = 1e-6;

/// Where `t` falls in a corner list: shared by all channels of one thing.
#[derive(Clone, Copy, Debug)]
pub enum Seg {
    /// Before the first / after the last corner (or a single corner): value of corner `i`.
    Hold(usize),
    /// Inside segment `s` → `s + 1` at fraction `u`; `h` segment length, `hl` / `hr` the
    /// neighbouring segments' lengths (`None` = no neighbour or a jump).
    In { s: usize, u: f64, h: f64, hl: Option<f64>, hr: Option<f64> },
}

pub fn locate(ts: &[f64], t: f64) -> Seg {
    let n = ts.len();
    if n == 0 {
        return Seg::Hold(0);
    }
    if t <= ts[0] {
        return Seg::Hold(0);
    }
    if t >= ts[n - 1] {
        return Seg::Hold(n - 1);
    }
    let mut s = None;
    for i in 0..n - 1 {
        if ts[i] <= t && t < ts[i + 1] && ts[i + 1] - ts[i] > EPS {
            s = Some(i);
        }
    }
    let Some(s) = s else {
        return Seg::Hold(n - 1);
    };
    let h = ts[s + 1] - ts[s];
    let hl = (s >= 1).then(|| ts[s] - ts[s - 1]).filter(|&x| x > EPS);
    let hr = (s + 2 < n).then(|| ts[s + 2] - ts[s + 1]).filter(|&x| x > EPS);
    Seg::In { s, u: (t - ts[s]) / h, h, hl, hr }
}

/// Tangent at a corner between slopes `d0` (segment length `h0`) and `d1` (`h1`): the
/// non-uniform three-point (Catmull-Rom style) derivative, zero at extrema / holds and clamped
/// to 3·min(|d0|, |d1|) — the Fritsch–Carlson condition that keeps both neighbouring segments
/// monotone (no overshoot).
fn tangent(d0: f64, h0: f64, d1: f64, h1: f64) -> f64 {
    if d0 * d1 <= 0.0 {
        return 0.0;
    }
    let m = (h1 * d0 + h0 * d1) / (h0 + h1);
    let lim = 3.0 * d0.abs().min(d1.abs());
    m.clamp(-lim, lim)
}

/// Evaluate one channel whose corner values are `v(i)`.
pub fn eval(seg: &Seg, v: impl Fn(usize) -> f32) -> f32 {
    eval_d(seg, v).0
}

/// Value and time derivative (per game tick) of one channel.
pub fn eval_d(seg: &Seg, v: impl Fn(usize) -> f32) -> (f32, f32) {
    match *seg {
        Seg::Hold(i) => (v(i), 0.0),
        Seg::In { s, u, h, hl, hr } => {
            let (v0, v1) = (v(s) as f64, v(s + 1) as f64);
            let d = (v1 - v0) / h;
            let m0 = match hl {
                Some(h0) => tangent((v0 - v(s - 1) as f64) / h0, h0, d, h),
                None => d,
            };
            let m1 = match hr {
                Some(h1) => tangent(d, h, (v(s + 2) as f64 - v1) / h1, h1),
                None => d,
            };
            let u2 = u * u;
            let (h00, h10, h01, h11) = (2.0 * u2 * u - 3.0 * u2 + 1.0, u2 * u - 2.0 * u2 + u, -2.0 * u2 * u + 3.0 * u2, u2 * u - u2);
            let (d00, d10, d01, d11) = (6.0 * u2 - 6.0 * u, 3.0 * u2 - 4.0 * u + 1.0, -6.0 * u2 + 6.0 * u, 3.0 * u2 - 2.0 * u);
            let val = h00 * v0 + h10 * h * m0 + h01 * v1 + h11 * h * m1;
            let der = (d00 * v0 + d10 * h * m0 + d01 * v1 + d11 * h * m1) / h;
            (val as f32, der as f32)
        }
    }
}

/// The original's linear value (the polyline through the corners) at the same place.
pub fn eval_linear(seg: &Seg, v: impl Fn(usize) -> f32) -> f32 {
    match *seg {
        Seg::Hold(i) => v(i),
        Seg::In { s, u, .. } => {
            let (v0, v1) = (v(s) as f64, v(s + 1) as f64);
            (v0 + (v1 - v0) * u) as f32
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolates_corners_and_lines() {
        let ts = [0.0, 10.0, 25.0, 30.0];
        let vs = [0.0f32, 10.0, 25.0, 30.0];
        for k in 0..=300 {
            let t = k as f64 * 0.1;
            let y = eval(&locate(&ts, t), |i| vs[i]);
            assert!((y as f64 - t).abs() < 1e-3, "line kept: {t} {y}");
        }
        let vs = [0.0f32, 100.0, 40.0, 40.0];
        for (i, &t) in ts.iter().enumerate() {
            assert!((eval(&locate(&ts, t), |i| vs[i]) - vs[i]).abs() < 1e-3);
        }
    }

    #[test]
    fn monotone_no_overshoot_and_c1() {
        let ts = [0.0, 3.0, 4.0, 12.0, 15.0];
        let vs = [0.0f32, 90.0, 100.0, 100.0, 0.0];
        let f = |t: f64| eval(&locate(&ts, t), |i| vs[i]) as f64;
        let mut prev_d: Option<f64> = None;
        let dt = 1e-3;
        let mut max_jump: f64 = 0.0;
        let mut t = 0.0;
        while t < 15.0 - 2.0 * dt {
            let y = f(t);
            assert!((-1e-3..=100.0 + 1e-3).contains(&y), "overshoot at {t}: {y}");
            let d = (f(t + dt) - y) / dt;
            if let Some(p) = prev_d {
                max_jump = max_jump.max((d - p).abs());
            }
            prev_d = Some(d);
            t += dt;
        }
        // velocity continuous (only O(dt) changes between samples)
        assert!(max_jump < 1.0, "{max_jump}");
    }

    #[test]
    fn jumps_break_the_curve() {
        let ts = [0.0, 10.0, 10.0, 20.0];
        let vs = [0.0f32, 10.0, 50.0, 60.0];
        assert!((eval(&locate(&ts, 5.0), |i| vs[i]) - 5.0).abs() < 1e-3);
        assert!((eval(&locate(&ts, 15.0), |i| vs[i]) - 55.0).abs() < 1e-3);
    }
}
