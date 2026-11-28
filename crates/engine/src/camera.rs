//! Fixed cameras and the world → screen projection (docs/re/01-projection.md).
//!
//! `V = Rz(az)·Rx(ax)·Ry(ay)`, `v = V·(p − cam)`, camera space x right, y down, z forward;
//! `sx = 160 + x·f/(4z)`, `sy = 100 + y·(7/8)·f/(4z)`; the view depth plane stores the same z.
use crate::math::*;
use ecstatica_formats::fant::Camera;

/// Near limit: points with view z below this are not drawn (0x80 in the original).
pub const NEAR_Z: f32 = 128.0;
pub const CX: f32 = 160.0;
pub const CY: f32 = 100.0;
/// Vertical pixel aspect factor applied to y (k − k>>3).
pub const ASPECT_Y: f32 = 7.0 / 8.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub pos: V3,
    /// World → camera rotation.
    pub m: M3,
    /// Focal value from the camera record.
    pub f: f32,
}

impl View {
    pub fn from_camera(c: &Camera) -> View {
        let (sx, cx) = sin_cos16(c.ax as i32);
        let (sy, cy) = sin_cos16(c.ay as i32);
        let (sz, cz) = sin_cos16(c.az as i32);
        let m = mul(&mul(&rz(sz, cz), &rx(sx, cx)), &ry(sy, cy));
        View {
            pos: [c.x as f32, c.y as f32, c.z as f32],
            m,
            f: (c.f as f32).max(1.0),
        }
    }

    /// World point → camera space.
    #[inline]
    pub fn to_cam(&self, p: V3) -> V3 {
        xf(&self.m, sub(p, self.pos))
    }

    /// Camera-space direction → world direction.
    #[inline]
    pub fn dir_to_world(&self, v: V3) -> V3 {
        xft(&self.m, v)
    }

    /// Pixels per world unit horizontally at depth `z`.
    #[inline]
    pub fn kx(&self, z: f32) -> f32 {
        self.f / (4.0 * z)
    }

    /// Camera-space point → (sx, sy, z) in pixels; `None` behind the near limit.
    #[inline]
    pub fn project_cam(&self, v: V3) -> Option<[f32; 3]> {
        if v[2] < NEAR_Z {
            return None;
        }
        let k = self.kx(v[2]);
        Some([CX + v[0] * k, CY + v[1] * k * ASPECT_Y, v[2]])
    }

    /// World point → (sx, sy, z).
    #[inline]
    pub fn project(&self, p: V3) -> Option<[f32; 3]> {
        self.project_cam(self.to_cam(p))
    }

    /// Screen pixel + camera depth → world point (inverse of [`View::project`]).
    pub fn unproject(&self, sx: f32, sy: f32, z: f32) -> V3 {
        let k = self.kx(z.max(1.0));
        let v = [(sx - CX) / k, (sy - CY) / (k * ASPECT_Y), z];
        add(self.dir_to_world(v), self.pos)
    }

    /// Camera forward direction in the world x/z plane (normalised).
    pub fn forward_xz(&self) -> [f32; 2] {
        let f = self.dir_to_world([0.0, 0.0, 1.0]);
        let l = (f[0] * f[0] + f[2] * f[2]).sqrt().max(1e-6);
        [f[0] / l, f[2] / l]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam() -> Camera {
        Camera {
            x: 15028,
            y: -1696,
            z: -5384,
            ax: 4352,
            ay: 22016,
            az: 256,
            f: 741,
        }
    }

    #[test]
    fn round_trip() {
        let v = View::from_camera(&cam());
        for &(sx, sy, z) in &[
            (10.0, 20.0, 900.0),
            (160.0, 100.0, 3000.0),
            (300.5, 190.25, 12000.0),
        ] {
            let p = v.unproject(sx, sy, z);
            let q = v.project(p).unwrap();
            assert!(
                (q[0] - sx).abs() < 1e-2 && (q[1] - sy).abs() < 1e-2 && (q[2] - z).abs() < 0.5,
                "{q:?}"
            );
        }
    }

    #[test]
    fn forward_matches_yaw() {
        // forward in the map plane is (−sin yaw, cos yaw)
        let c = Camera {
            x: 0,
            y: 0,
            z: 0,
            ax: 0,
            ay: 16384,
            az: 0,
            f: 800,
        };
        let f = View::from_camera(&c).forward_xz();
        assert!((f[0] + 1.0).abs() < 1e-4 && f[1].abs() < 1e-4, "{f:?}");
        // a point straight ahead projects to the centre
        let v = View::from_camera(&c);
        let p = v.project([-1000.0, 0.0, 0.0]).unwrap();
        assert!((p[0] - CX).abs() < 1e-3 && (p[1] - CY).abs() < 1e-3);
        assert!(v.project([1000.0, 0.0, 0.0]).is_none());
    }

    #[test]
    fn pixel_scale() {
        let c = Camera {
            x: 0,
            y: 0,
            z: 0,
            ax: 0,
            ay: 0,
            az: 0,
            f: 800,
        };
        let v = View::from_camera(&c);
        let p = v.project([100.0, 100.0, 2000.0]).unwrap();
        assert!((p[0] - (160.0 + 10.0)).abs() < 1e-3);
        assert!((p[1] - (100.0 + 8.75)).abs() < 1e-3);
    }
}
