//! Small f32 vector / matrix helpers and the game's 16-bit angle trigonometry.

pub type V3 = [f32; 3];
/// Row-major 3×3, column vectors (`v' = M·v`).
pub type M3 = [[f32; 3]; 3];

pub const I3: M3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// Angle quantisation of the original: trig tables have 256 entries indexed by `angle >> 8`
/// (docs/re/03-skeleton-ik.md, "Fixed-point conventions").
#[inline]
pub fn sin_cos16(a: i32) -> (f32, f32) {
    let q = (a as u16 >> 8) as f32;
    let t = q * (core::f32::consts::TAU / 256.0);
    t.sin_cos()
}

/// Unquantised variant for smooth interpolation (angles as f32 16-bit units).
#[inline]
pub fn sin_cos16f(a: f32) -> (f32, f32) {
    (a * (core::f32::consts::TAU / 65536.0)).sin_cos()
}

#[inline]
pub fn rx(s: f32, c: f32) -> M3 {
    [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]]
}
#[inline]
pub fn ry(s: f32, c: f32) -> M3 {
    [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]]
}
#[inline]
pub fn rz(s: f32, c: f32) -> M3 {
    [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]]
}

#[inline]
pub fn mul(a: &M3, b: &M3) -> M3 {
    let mut r = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            r[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j];
        }
    }
    r
}

#[inline]
pub fn xf(m: &M3, v: V3) -> V3 {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

/// `Mᵀ·v`.
#[inline]
pub fn xft(m: &M3, v: V3) -> V3 {
    [
        m[0][0] * v[0] + m[1][0] * v[1] + m[2][0] * v[2],
        m[0][1] * v[0] + m[1][1] * v[1] + m[2][1] * v[2],
        m[0][2] * v[0] + m[1][2] * v[1] + m[2][2] * v[2],
    ]
}

#[inline]
pub fn transpose(m: &M3) -> M3 {
    [
        [m[0][0], m[1][0], m[2][0]],
        [m[0][1], m[1][1], m[2][1]],
        [m[0][2], m[1][2], m[2][2]],
    ]
}

#[inline]
pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
#[inline]
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
#[inline]
pub fn scale(a: V3, k: f32) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
#[inline]
pub fn len(a: V3) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

/// `R = Ry(ay)·Rx(ax)·Rz(az)` from 16-bit angles (f32, unquantised).
pub fn rot_yxz(a: V3) -> M3 {
    let (sx, cx) = sin_cos16f(a[0]);
    let (sy, cy) = sin_cos16f(a[1]);
    let (sz, cz) = sin_cos16f(a[2]);
    mul(&mul(&ry(sy, cy), &rx(sx, cx)), &rz(sz, cz))
}

/// Game `Atan2(a, b)`: angle whose sine ∝ a and cosine ∝ b, in 16-bit units (f32, unquantised).
#[inline]
pub fn atan2_16(a: f32, b: f32) -> f32 {
    if a == 0.0 && b == 0.0 {
        return 0.0;
    }
    a.atan2(b) * (65536.0 / core::f32::consts::TAU)
}

/// Wrap a 16-bit angle difference into [-32768, 32768).
#[inline]
pub fn wrap16(d: f32) -> f32 {
    let mut x = (d + 32768.0) % 65536.0;
    if x < 0.0 {
        x += 65536.0;
    }
    x - 32768.0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rot_matches_formats() {
        let a = [3000.0, -12000.0, 777.0];
        let m = rot_yxz(a);
        let f = ecstatica_formats::actor::rot_from_angles([3000.0, -12000.0, 777.0]);
        for i in 0..3 {
            for j in 0..3 {
                assert!((m[i][j] as f64 - f[i * 3 + j]).abs() < 1e-5);
            }
        }
    }
    #[test]
    fn wrap() {
        assert_eq!(wrap16(40000.0), 40000.0 - 65536.0);
        assert_eq!(wrap16(-40000.0), -40000.0 + 65536.0);
        assert_eq!(wrap16(5.0), 5.0);
    }
}
