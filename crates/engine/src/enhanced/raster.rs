//! Analytic surfaces and their rasterisation into a two-layer G-buffer.
//!
//! Output pixel `(ox, oy)` at scale `s` samples the original screen position
//! `X = (ox + ½)/s, Y = (oy + ½)/s` (original pixel `c` covers `[c, c+1)`). The camera model is
//! docs/re/01: `X = 160 + x·K/z`, `Y = 100 + y·Ky/z` with `K = f/4`, `Ky = 7/8·K`.
//!
//! **Ellipsoids.** A part is `P = c + A·u, |u| ≤ 1` in camera space (`A = V·M·diag(half)`). Each
//! output pixel casts a ray `P(t) = o + t·d` that is affine in the pixel coordinates:
//! * weak perspective (default; what the original approximates in EllipseSetup): parallel rays
//!   along the eye→centre direction `d = c/c.z`, starting on the plane `z = c.z` at the pixel's
//!   position scaled by `c.z/K` — the silhouette is the original's oblique projection scaled by
//!   `f/(4·c.z)`, the depth is the true depth of the ellipsoid along that ray;
//! * true perspective: `o = 0`, `d = ((X−160)/K, (Y−100)/Ky, 1)`.
//!
//! In the ellipsoid's unit-sphere space (`l = A⁻¹·(P − c)`) the ray is `lo + t·ld`; the squared
//! closest approach `e = |lo|² − (lo·ld)²/|ld|²` is < 1 inside the silhouette, and
//! `(1 − e)/|∇e|` is the signed distance to the silhouette in output pixels, which gives the
//! analytic anti-aliasing coverage.
//!
//! **G-buffer.** Per output pixel: front surface (id, depth, coverage), the surface behind it
//! (id, depth, coverage, for blending partially covered silhouettes) and the lighten amount.
//! Surface id 0 is the backdrop, whose depth seeds both layers; a fragment is visible if its
//! depth is ≤ the stored depth (the original's test).
//!
//! **Per row** the band test `q`, the discriminant `disc = b² − a(cc − 1)` and `a` are quadratic
//! polynomials in (x, y) and `b` is linear (both ray models), precomputed once per part: the
//! row's span comes from the roots of `q`, and the pixel loop only forward-differences `disc`,
//! `a` and `b` (f64) over zipped row slices of the G-buffer. Surfaces are drawn front to back
//! by nearest depth, and a pixel already covered by a nearer opaque surface is skipped before
//! the square root.
use super::backdrop::{BackdropCache, LightRig, FAR};
use super::shade::Tables;
use super::{dot, inv3, mv, norm, vadd, vmul, vsub, Cfg, DrawList, Inputs};
use crate::math::{M3, V3};
use crate::{HEIGHT, WIDTH};

pub const NEAR_Z: f32 = 128.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Ellipsoid,
    Triangle,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Surf {
    pub kind: Kind,
    pub colour: u8,
    pub lighten: bool,
    pub thing: u16,
    /// Output-pixel rectangle, x0 ≤ x < x1, y0 ≤ y < y1 (clipped to the frame).
    pub bbox: [i32; 4],
    /// Nearest camera depth of the surface (early depth rejection).
    pub zmin: f32,
    // ── ellipsoid ──
    /// Camera-space centre.
    pub c: V3,
    /// Camera → unit-sphere space.
    pub ai: M3,
    pub rmax: f32,
    /// Geometric-mean radius (sphere stand-in for AO).
    pub rgeo: f32,
    pub rmin: f32,
    pub persp: bool,
    /// Camera-space ray at output pixel: o = o0 + ox·odx + oy·ody, d = d0 + ox·ddx + oy·ddy.
    pub o0: V3,
    pub odx: V3,
    pub ody: V3,
    pub d0: V3,
    pub ddx: V3,
    pub ddy: V3,
    /// The same in unit-sphere space.
    pub lo0: V3,
    pub lox: V3,
    pub loy: V3,
    pub ld0: V3,
    pub ldx: V3,
    pub ldy: V3,
    /// Half-width of the anti-aliasing band in units of e.
    pub band: f32,
    /// a = |ld|², b = lo·ld, cc = |lo|², q = b² − a·(cc − 1 − band) as polynomials in (ox, oy).
    pub pa: Poly2,
    pub pb: Poly2,
    pub pc: Poly2,
    pub pq: Poly2,
    /// disc = b² − a·(cc − 1) (≥ 0 inside the silhouette).
    pub pd: Poly2,
    /// Original screen ellipse in output pixels (SHADEMAP mapping): centre, rx, shear, ry.
    pub sx: f32,
    pub sy: f32,
    pub rx: f32,
    pub sh: f32,
    pub ry: f32,
    pub irx: f32,
    pub iry: f32,
    /// Neighbour lists in [`Surfaces::lists`]: blend [l0,l1), ao [l1,l2), shadow [l2,l3).
    pub lists: [u32; 4],
    /// Things whose shadow volume can reach this surface (bit t; all set beyond 64 things).
    pub shadowed_by: u64,
    // ── triangle ──
    /// z = tz[0] + ox·tz[1] + oy·tz[2].
    pub tz: [f32; 3],
    /// Edge functions (a, b, c): a·ox + b·oy + c = signed distance in output pixels (> 0 inside).
    pub edges: [[f32; 3]; 3],
    /// Bit k: edge k is a silhouette edge (anti-aliased).
    pub aa: u8,
    /// Camera-space face normal (towards the camera) and the original's flat shade.
    pub n: V3,
    pub s_flat: f32,
}

/// Quadratic polynomial `xx·x² + xy·x·y + yy·y² + x·x + y·y + c` (f64).
#[derive(Clone, Copy, Debug, Default)]
pub struct Poly2 {
    pub xx: f64,
    pub xy: f64,
    pub yy: f64,
    pub x: f64,
    pub y: f64,
    pub c: f64,
}

impl Poly2 {
    /// U·V for U = u0 + x·ux + y·uy, V likewise.
    fn dot(u0: V3, ux: V3, uy: V3, v0: V3, vx: V3, vy: V3) -> Poly2 {
        let d = |a: V3, b: V3| a[0] as f64 * b[0] as f64 + a[1] as f64 * b[1] as f64 + a[2] as f64 * b[2] as f64;
        Poly2 {
            xx: d(ux, vx),
            xy: d(ux, vy) + d(uy, vx),
            yy: d(uy, vy),
            x: d(u0, vx) + d(ux, v0),
            y: d(u0, vy) + d(uy, v0),
            c: d(u0, v0),
        }
    }
    /// Product, keeping terms up to degree 2 (exact when the true product has no higher terms).
    fn mul2(a: &Poly2, b: &Poly2) -> Poly2 {
        Poly2 {
            xx: a.xx * b.c + a.x * b.x + a.c * b.xx,
            xy: a.xy * b.c + a.c * b.xy + a.x * b.y + a.y * b.x,
            yy: a.yy * b.c + a.y * b.y + a.c * b.yy,
            x: a.x * b.c + a.c * b.x,
            y: a.y * b.c + a.c * b.y,
            c: a.c * b.c,
        }
    }
    /// Along row y: (A, B, C) of A·x² + B·x + C.
    #[inline]
    pub fn row(&self, y: f64) -> (f64, f64, f64) {
        (self.xx, self.xy * y + self.x, (self.yy * y + self.y) * y + self.c)
    }
}

/// Per-thing bounds.
#[derive(Clone, Copy, Debug, Default)]
pub struct ThingB {
    /// Camera-space bounding sphere.
    pub c: V3,
    pub r: f32,
    /// World-space foot point (lowest point under the bounding box centre) and blob radius.
    pub foot: V3,
    pub foot_r: f32,
    /// Foot point in camera space.
    pub foot_c: V3,
    pub parts: u32,
}

#[derive(Default)]
pub struct Surfaces {
    /// Index 0 unused (id 0 = backdrop).
    pub v: Vec<Surf>,
    pub lists: Vec<u16>,
    pub things: Vec<ThingB>,
    pub rig: Option<LightRig>,
    pub s: usize,
    pub k: f32,
    pub ky: f32,
    box_scratch: Vec<([V3; 3], [usize; 3], bool)>,
    order: Vec<u16>,
    range: Vec<(usize, usize)>,
    cand: Vec<(f32, u16)>,
    world_lo: Vec<[f32; 4]>,
}

/// Screen projection of a camera-space point in output-pixel-centre coordinates.
#[inline]
fn proj(k: f32, ky: f32, s: f32, v: V3) -> (f32, f32) {
    ((160.0 + v[0] * k / v[2]) * s - 0.5, (100.0 + v[1] * ky / v[2]) * s - 0.5)
}

impl Surfaces {
    pub fn rig(&self) -> LightRig {
        self.rig.expect("rig")
    }

    pub fn foot_cam(&self, t: usize) -> V3 {
        self.things[t].foot_c
    }

    pub fn build(&mut self, inp: &Inputs, list: &DrawList, cfg: &Cfg, bd: &BackdropCache, tabs: &Tables) {
        let view = inp.view;
        self.s = cfg.s;
        self.k = view.f / 4.0;
        self.ky = self.k * 7.0 / 8.0;
        self.rig = Some(bd.rig());
        self.v.clear();
        self.v.push(Surf::default());
        self.lists.clear();
        self.things.clear();
        self.things.resize(list.things as usize, ThingB::default());
        self.world_lo.clear();
        self.world_lo.resize(list.things as usize, [f32::MAX, f32::MIN, f32::MAX, f32::MIN]);
        let mut foot_y = vec![f32::MIN; 0];
        foot_y.resize(list.things as usize, f32::MIN);
        let (w, h) = ((WIDTH * cfg.s) as i32, (HEIGHT * cfg.s) as i32);
        for p in &list.parts {
            if p.flags & 0x0400 != 0 || self.v.len() >= u16::MAX as usize - 16 {
                continue;
            }
            if p.flags & 1 != 0 {
                self.push_box(view, p, cfg, tabs, w, h);
                continue;
            }
            let Some(sf) = self.ellipsoid(view, p, cfg, w, h) else { continue };
            // world bounds for the blob / foot point
            let t = p.thing as usize;
            if t < self.things.len() && !sf.lighten {
                let ey = (0..3).map(|k| (p.m[1][k] * p.half[k]).powi(2)).sum::<f32>().sqrt();
                foot_y[t] = foot_y[t].max(p.centre[1] + ey);
                let lo = &mut self.world_lo[t];
                lo[0] = lo[0].min(p.centre[0] - sf.rgeo);
                lo[1] = lo[1].max(p.centre[0] + sf.rgeo);
                lo[2] = lo[2].min(p.centre[2] - sf.rgeo);
                lo[3] = lo[3].max(p.centre[2] + sf.rgeo);
            }
            self.v.push(sf);
        }
        self.push_tris(view, list, cfg, tabs, w, h);
        // thing bounds
        let mut acc: Vec<(V3, V3)> = Vec::new();
        acc.resize(self.things.len(), ([f32::MAX; 3], [f32::MIN; 3]));
        for sf in self.v.iter().skip(1).filter(|s| s.kind == Kind::Ellipsoid && !s.lighten) {
            let a = &mut acc[sf.thing as usize];
            for k in 0..3 {
                a.0[k] = a.0[k].min(sf.c[k] - sf.rmax);
                a.1[k] = a.1[k].max(sf.c[k] + sf.rmax);
            }
        }
        for (t, tb) in self.things.iter_mut().enumerate() {
            let (lo, hi) = acc[t];
            if lo[0] > hi[0] {
                continue;
            }
            tb.c = vmul(vadd(lo, hi), 0.5);
            tb.r = 0.5 * dot(vsub(hi, lo), vsub(hi, lo)).sqrt();
            let wl = self.world_lo[t];
            tb.foot = [(wl[0] + wl[1]) * 0.5, foot_y[t], (wl[2] + wl[3]) * 0.5];
            tb.foot_r = (0.5 * (wl[1] - wl[0]).max(wl[3] - wl[2])).clamp(0.25 * tb.r, 0.7 * tb.r);
            tb.foot_c = view.to_cam(tb.foot);
        }
        for sf in self.v.iter().skip(1) {
            if sf.kind == Kind::Ellipsoid && !sf.lighten {
                self.things[sf.thing as usize].parts += 1;
            }
        }
        self.build_lists(cfg);
    }

    fn ellipsoid(&self, view: &crate::camera::View, p: &super::DrawPart, cfg: &Cfg, w: i32, h: i32) -> Option<Surf> {
        let c = view.to_cam(p.centre);
        if !(c[2] >= NEAR_Z) || !c.iter().all(|v| v.is_finite()) {
            return None;
        }
        let (k, ky, s) = (self.k, self.ky, cfg.s as f32);
        // the original's projection overflow cull (|X16| ≥ 0x7fff)
        if (c[0] * k / c[2] * 16.0).abs() >= 32767.0 || (c[1] * ky / c[2] * 16.0).abs() >= 32767.0 {
            return None;
        }
        let half = p.half.map(|v| v.abs());
        let rmax = half[0].max(half[1]).max(half[2]);
        if rmax <= 0.0 || !rmax.is_finite() {
            return None;
        }
        let hh = half.map(|v| v.max(rmax * 1e-3).max(0.05));
        let r = crate::math::mul(&view.m, &p.m);
        let a: M3 = [
            [r[0][0] * hh[0], r[0][1] * hh[1], r[0][2] * hh[2]],
            [r[1][0] * hh[0], r[1][1] * hh[1], r[1][2] * hh[2]],
            [r[2][0] * hh[0], r[2][1] * hh[1], r[2][2] * hh[2]],
        ];
        let ai = inv3(&a)?;
        let (a0, a1, a2) = (a[0], a[1], a[2]);
        // weak-perspective screen ellipse (original px): rows of B = k/z·(A_i − d_i·A_2)
        let (dx, dy) = (c[0] / c[2], c[1] / c[2]);
        let kx = k / c[2];
        let kyz = ky / c[2];
        let b0 = vmul(vsub(a0, vmul(a2, dx)), kx);
        let b1 = vmul(vsub(a1, vmul(a2, dy)), kyz);
        let (s00, s01, s11) = (dot(b0, b0), dot(b0, b1), dot(b1, b1));
        let rx = s00.sqrt();
        if rx < 1e-4 {
            return None;
        }
        let sh = s01 / rx;
        let ry = (s11 - sh * sh).max(1e-8).sqrt();
        let (sxc, syc) = (160.0 + k * dx, 100.0 + ky * dy);
        let tr = (s00 + s11) * 0.5;
        let lmin = (tr - (((s00 - s11) * 0.5).powi(2) + s01 * s01).sqrt()).max(1e-8);
        let rmin_px = lmin.sqrt() * s;
        // original culls ellipses narrower than ¼ px (rx, ry < 4 sixteenths)
        if rx * 16.0 < 4.0 || ry * 16.0 < 4.0 {
            return None;
        }
        let ext_x = s00.sqrt();
        let ext_y = s11.sqrt();
        let mut bb = [(sxc - ext_x) * s - 2.0, (syc - ext_y) * s - 2.0, (sxc + ext_x) * s + 2.0, (syc + ext_y) * s + 2.0];
        if cfg.persp {
            let solve = |ci: f32, ai_: V3, scale: f32, centre: f32| -> Option<(f32, f32)> {
                let qa = c[2] * c[2] - dot(a2, a2);
                let qb = -2.0 * (ci * c[2] - dot(ai_, a2));
                let qc = ci * ci - dot(ai_, ai_);
                if qa <= 1e-3 * c[2] * c[2] {
                    return None;
                }
                let disc = qb * qb - 4.0 * qa * qc;
                if disc < 0.0 {
                    return None;
                }
                let sq = disc.sqrt();
                let (t1, t2) = ((-qb - sq) / (2.0 * qa), (-qb + sq) / (2.0 * qa));
                Some(((centre + scale * t1.min(t2)) * s, (centre + scale * t1.max(t2)) * s))
            };
            match (solve(c[0], a0, k, 160.0), solve(c[1], a1, ky, 100.0)) {
                (Some((x0, x1)), Some((y0, y1))) => bb = [x0 - 2.0, y0 - 2.0, x1 + 2.0, y1 + 2.0],
                _ => bb = [0.0, 0.0, w as f32, h as f32],
            }
        }
        let bbox = [
            (bb[0].floor() as i32).clamp(0, w),
            (bb[1].floor() as i32).clamp(0, h),
            (bb[2].ceil() as i32).clamp(0, w),
            (bb[3].ceil() as i32).clamp(0, h),
        ];
        if bbox[0] >= bbox[2] || bbox[1] >= bbox[3] {
            return None;
        }
        // perspective ray through output pixel (ox, oy)
        let pd0 = [(0.5 / s - 160.0) / k, (0.5 / s - 100.0) / ky, 1.0];
        let pdx = [1.0 / (s * k), 0.0, 0.0];
        let pdy = [0.0, 1.0 / (s * ky), 0.0];
        let (o0, odx, ody, d0, ddx, ddy) = if cfg.persp {
            ([0.0; 3], [0.0; 3], [0.0; 3], pd0, pdx, pdy)
        } else {
            (vmul(pd0, c[2]), vmul(pdx, c[2]), vmul(pdy, c[2]), [dx, dy, 1.0], [0.0; 3], [0.0; 3])
        };
        let band = (1.6 / rmin_px.max(0.05)).min(4.0) * if cfg.persp { 1.3 } else { 1.0 };
        let (lo0, lox, loy) = (mv(&ai, vsub(o0, c)), mv(&ai, odx), mv(&ai, ody));
        let (ld0, ldx, ldy) = (mv(&ai, d0), mv(&ai, ddx), mv(&ai, ddy));
        let pa = Poly2::dot(ld0, ldx, ldy, ld0, ldx, ldy);
        let pb = Poly2::dot(lo0, lox, loy, ld0, ldx, ldy);
        let pc = Poly2::dot(lo0, lox, loy, lo0, lox, loy);
        let mut cm = pc;
        cm.c -= 1.0 + band as f64;
        let bb = Poly2::mul2(&pb, &pb);
        let ac = Poly2::mul2(&pa, &cm);
        let pq = Poly2 { xx: bb.xx - ac.xx, xy: bb.xy - ac.xy, yy: bb.yy - ac.yy, x: bb.x - ac.x, y: bb.y - ac.y, c: bb.c - ac.c };
        let bd = band as f64;
        let pd = Poly2 { xx: pq.xx - bd * pa.xx, xy: pq.xy - bd * pa.xy, yy: pq.yy - bd * pa.yy, x: pq.x - bd * pa.x, y: pq.y - bd * pa.y, c: pq.c - bd * pa.c };
        Some(Surf {
            zmin: c[2] - dot(a2, a2).sqrt(),
            pa,
            pb,
            pc,
            pq,
            pd,
            kind: Kind::Ellipsoid,
            colour: p.colour & 15,
            lighten: p.flags & 2 != 0,
            thing: p.thing,
            bbox,
            c,
            ai,
            rmax,
            rgeo: (hh[0] * hh[1] * hh[2]).cbrt(),
            rmin: hh[0].min(hh[1]).min(hh[2]),
            persp: cfg.persp,
            o0,
            odx,
            ody,
            d0,
            ddx,
            ddy,
            lo0,
            lox,
            loy,
            ld0,
            ldx,
            ldy,
            band,
            sx: sxc * s - 0.5,
            sy: syc * s - 0.5,
            rx: rx * s,
            sh: sh * s,
            ry: ry * s,
            irx: 1.0 / (rx * s),
            iry: 1.0 / (ry * s),
            ..Surf::default()
        })
    }

    /// DrawBox counterpart: the 12 single-sided triangles of the cuboid.
    fn push_box(&mut self, view: &crate::camera::View, p: &super::DrawPart, cfg: &Cfg, tabs: &Tables, w: i32, h: i32) {
        let [dx, dy, dz] = p.half;
        let corners = [[dx, dy, dz], [-dx, dy, dz], [dx, -dy, dz], [-dx, -dy, dz], [dx, dy, -dz], [-dx, dy, -dz], [dx, -dy, -dz], [-dx, -dy, -dz]];
        let cw: Vec<V3> = corners.iter().map(|c| vadd(mv(&p.m, *c), p.centre)).collect();
        const T0: [usize; 12] = [0, 3, 4, 7, 4, 2, 5, 0, 7, 2, 7, 1];
        const T1: [usize; 12] = [2, 1, 5, 6, 6, 0, 4, 1, 3, 6, 5, 3];
        const T2: [usize; 12] = [1, 2, 6, 5, 0, 6, 1, 4, 6, 3, 3, 5];
        let mut tris = std::mem::take(&mut self.box_scratch);
        tris.clear();
        for k in 0..12 {
            let ids = [T0[k], T1[k], T2[k]];
            tris.push(([cw[ids[0]], cw[ids[1]], cw[ids[2]]], ids, false));
        }
        self.push_group(view, &mut tris, 0, p.colour, p.colour, p.thing, cfg, tabs, w, h);
        self.box_scratch = tris;
    }

    fn push_tris(&mut self, view: &crate::camera::View, list: &DrawList, cfg: &Cfg, tabs: &Tables, w: i32, h: i32) {
        let mut i = 0;
        let mut tris = std::mem::take(&mut self.box_scratch);
        while i < list.tris.len() {
            // group consecutive triangles of one thing (shared edges are not anti-aliased)
            let th = list.tris[i].thing;
            let mut j = i;
            while j < list.tris.len() && list.tris[j].thing == th {
                j += 1;
            }
            // per triangle: own colours / flags, so push one by one but with group adjacency
            tris.clear();
            let mut meta = Vec::new();
            for t in &list.tris[i..j] {
                if let [Some(a), Some(b), Some(c)] = t.p {
                    tris.push(([a, b, c], [0, 0, 0], false));
                    meta.push((t.flags, t.front, t.back));
                }
            }
            self.push_group_meta(view, &mut tris, &meta, th, cfg, tabs, w, h);
            i = j;
        }
        self.box_scratch = tris;
    }

    #[allow(clippy::too_many_arguments)]
    fn push_group(&mut self, view: &crate::camera::View, tris: &mut [([V3; 3], [usize; 3], bool)], flags: u16, front: u8, back: u8, thing: u16, cfg: &Cfg, tabs: &Tables, w: i32, h: i32) {
        let meta: Vec<(u16, u8, u8)> = vec![(flags, front, back); tris.len()];
        self.push_group_meta(view, tris, &meta, thing, cfg, tabs, w, h);
    }

    #[allow(clippy::too_many_arguments)]
    fn push_group_meta(&mut self, view: &crate::camera::View, tris: &mut [([V3; 3], [usize; 3], bool)], meta: &[(u16, u8, u8)], thing: u16, cfg: &Cfg, tabs: &Tables, w: i32, h: i32) {
        let (k, ky, s) = (self.k, self.ky, cfg.s as f32);
        // camera space + facing
        let mut cam: Vec<Option<([V3; 3], bool)>> = Vec::with_capacity(tris.len());
        for (t, m) in tris.iter_mut().zip(meta) {
            let v = t.0.map(|p| view.to_cam(p));
            if v.iter().any(|p| !(p[2] >= NEAR_Z)) {
                cam.push(None);
                continue;
            }
            let q = v.map(|p| proj(k, ky, s, p));
            let (d1, d2) = ((q[0].0 - q[2].0, q[0].1 - q[2].1), (q[1].0 - q[2].0, q[1].1 - q[2].1));
            let nz = d1.0 * d2.1 - d2.0 * d1.1;
            let front = nz > 0.0;
            if !front && m.0 & 1 == 0 || nz == 0.0 {
                cam.push(None);
                continue;
            }
            t.2 = front;
            cam.push(Some((v, front)));
        }
        for (ti, t) in tris.iter().enumerate() {
            let Some((v, front)) = cam[ti] else { continue };
            let (flags, fc, bc) = meta[ti];
            let _ = flags;
            let colour = if front { fc } else { bc };
            let q = v.map(|p| proj(k, ky, s, p));
            // silhouette edges: not shared with another drawn triangle of the group
            let mut aa = 0u8;
            for e in 0..3 {
                let (pa, pb) = (t.0[e], t.0[(e + 1) % 3]);
                let shared = tris.iter().enumerate().any(|(tj, u)| {
                    tj != ti && cam[tj].is_some() && (0..3).any(|f| (u.0[f] == pa && u.0[(f + 1) % 3] == pb) || (u.0[f] == pb && u.0[(f + 1) % 3] == pa))
                });
                if !shared {
                    aa |= 1 << e;
                }
            }
            // edge functions, oriented so the inside is positive
            let area = (q[1].0 - q[0].0) * (q[2].1 - q[0].1) - (q[2].0 - q[0].0) * (q[1].1 - q[0].1);
            let sg = if area > 0.0 { 1.0 } else { -1.0 };
            let mut edges = [[0.0f32; 3]; 3];
            for e in 0..3 {
                let (a, b) = (q[e], q[(e + 1) % 3]);
                let (ex, ey) = (b.0 - a.0, b.1 - a.1);
                let l = (ex * ex + ey * ey).sqrt().max(1e-6);
                // distance of p from line a→b: ((p − a) × (b − a)) ... inside = sign(area)
                let (na, nb) = (-ey * sg / l, ex * sg / l);
                edges[e] = [na, nb, -(na * a.0 + nb * a.1)];
            }
            // depth plane (screen-linear z, as the original interpolates)
            let det = (q[1].0 - q[0].0) * (q[2].1 - q[0].1) - (q[2].0 - q[0].0) * (q[1].1 - q[0].1);
            if det.abs() < 1e-6 {
                continue;
            }
            let (z0, z1, z2) = (v[0][2], v[1][2], v[2][2]);
            let bz = ((z1 - z0) * (q[2].1 - q[0].1) - (z2 - z0) * (q[1].1 - q[0].1)) / det;
            let cz = ((z2 - z0) * (q[1].0 - q[0].0) - (z1 - z0) * (q[2].0 - q[0].0)) / det;
            let tz = [z0 - bz * q[0].0 - cz * q[0].1, bz, cz];
            // the original's flat shade: normal in (X16, Y16, z) screen space
            let p16 = v.map(|p| [p[0] * k / p[2] * 16.0, p[1] * ky / p[2] * 16.0, p[2]]);
            let (e1, e2) = (vsub(p16[0], p16[2]), vsub(p16[1], p16[2]));
            let mut n16 = [e1[1] * e2[2] - e1[2] * e2[1], -(e1[0] * e2[2] - e2[0] * e1[2]), e1[0] * e2[1] - e2[0] * e1[1]];
            if !front {
                n16 = vmul(n16, -1.0);
            }
            let n16 = norm(n16);
            let uu = ((-n16[0]) * 64.0 + 64.0).clamp(0.0, 127.0) as usize;
            let vv = ((-n16[1]) * 64.0 + 64.0).clamp(0.0, 127.0) as usize;
            let s_flat = tabs.shade_at_index(vv * 128 + uu);
            let mut n = norm(super::cross(vsub(v[1], v[0]), vsub(v[2], v[0])));
            if dot(n, v[0]) > 0.0 {
                n = vmul(n, -1.0);
            }
            let xs = [q[0].0, q[1].0, q[2].0];
            let ys = [q[0].1, q[1].1, q[2].1];
            let bbox = [
                ((xs.iter().cloned().fold(f32::MAX, f32::min) - 1.5).floor() as i32).clamp(0, w),
                ((ys.iter().cloned().fold(f32::MAX, f32::min) - 1.5).floor() as i32).clamp(0, h),
                ((xs.iter().cloned().fold(f32::MIN, f32::max) + 2.5).ceil() as i32).clamp(0, w),
                ((ys.iter().cloned().fold(f32::MIN, f32::max) + 2.5).ceil() as i32).clamp(0, h),
            ];
            if bbox[0] >= bbox[2] || bbox[1] >= bbox[3] || self.v.len() >= u16::MAX as usize - 16 {
                continue;
            }
            let zmin = v[0][2].min(v[1][2]).min(v[2][2]);
            self.v.push(Surf { kind: Kind::Triangle, colour: colour & 15, thing, bbox, zmin, tz, edges, aa, n, s_flat, c: v[0], ..Surf::default() });
        }
    }

    fn build_lists(&mut self, cfg: &Cfg) {
        let rig = self.rig();
        let n = self.v.len();
        let want_blend = cfg.blend > 0;
        let want_ao = cfg.ao;
        let want_sh = false;
        let blend_k = if cfg.blend >= 2 { 0.55 } else { 0.25 };
        let mut cand = std::mem::take(&mut self.cand);
        // index range of each thing's ellipsoids (they are pushed contiguously per thing)
        let mut range = std::mem::take(&mut self.range);
        range.clear();
        range.resize(self.things.len(), (usize::MAX, 0));
        for (i, sf) in self.v.iter().enumerate().skip(1) {
            if sf.kind == Kind::Ellipsoid {
                if let Some(r) = range.get_mut(sf.thing as usize) {
                    *r = (r.0.min(i), r.1.max(i + 1));
                }
            }
        }
        for i in 1..n {
            let si = self.v[i];
            let start = self.lists.len() as u32;
            let mut l = [start; 4];
            if si.kind == Kind::Ellipsoid {
                if want_blend {
                    cand.clear();
                    let (ja, jb) = range.get(si.thing as usize).copied().unwrap_or((1, 1));
                    for j in ja..jb.max(ja) {
                        let sj = &self.v[j];
                        if j == i || sj.kind != Kind::Ellipsoid || sj.thing != si.thing || sj.lighten {
                            continue;
                        }
                        let kk = blend_k * si.rgeo.min(sj.rgeo);
                        let d = dot(vsub(sj.c, si.c), vsub(sj.c, si.c)).sqrt();
                        let gap = d - si.rmax - sj.rmax;
                        if gap < kk {
                            cand.push((gap, j as u16));
                        }
                    }
                    cand.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                    self.lists.extend(cand.iter().take(3).map(|c| c.1));
                }
                l[1] = self.lists.len() as u32;
                if want_ao {
                    cand.clear();
                    let (ja, jb) = range.get(si.thing as usize).copied().unwrap_or((1, 1));
                    for j in ja..jb.max(ja) {
                        let sj = &self.v[j];
                        if j == i || sj.kind != Kind::Ellipsoid || sj.thing != si.thing || sj.lighten {
                            continue;
                        }
                        let d = dot(vsub(sj.c, si.c), vsub(sj.c, si.c)).sqrt();
                        let gap = d - si.rmax - sj.rgeo;
                        if gap < 1.5 * sj.rgeo {
                            cand.push((gap / sj.rgeo.max(1.0), j as u16));
                        }
                    }
                    cand.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                    self.lists.extend(cand.iter().take(6).map(|c| c.1));
                }
                l[2] = self.lists.len() as u32;
                if want_sh {
                    cand.clear();
                    for j in 1..n {
                        let sj = &self.v[j];
                        if j == i || sj.kind != Kind::Ellipsoid || sj.lighten {
                            continue;
                        }
                        let wv = vsub(sj.c, si.c);
                        let t = dot(wv, rig.l);
                        if t < -sj.rmax {
                            continue;
                        }
                        let perp = vsub(wv, vmul(rig.l, t));
                        let reach = si.rmax + sj.rmax * 1.2 + t.max(0.0) * rig.penumbra * 2.0;
                        if dot(perp, perp) < reach * reach {
                            cand.push((t, j as u16));
                        }
                    }
                    cand.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                    self.lists.extend(cand.iter().take(8).map(|c| c.1));
                }
                l[3] = self.lists.len() as u32;
            }
            self.v[i].lists = l;
            // shadow-casting things (Shadows 2): the thing lies towards the light within reach
            let mut mask = 0u64;
            if cfg.shadows >= 2 {
                if self.things.len() > 64 {
                    mask = u64::MAX;
                } else {
                    for (t, tb) in self.things.iter().enumerate() {
                        if tb.r <= 0.0 {
                            continue;
                        }
                        let wv = vsub(tb.c, si.c);
                        let along = dot(wv, rig.l);
                        if along < -(tb.r + si.rmax) {
                            continue;
                        }
                        let perp = vsub(wv, vmul(rig.l, along));
                        let reach = tb.r * 1.2 + si.rmax + along.max(0.0) * rig.penumbra * 2.0 + 8.0;
                        if dot(perp, perp) < reach * reach {
                            mask |= 1 << t;
                        }
                    }
                }
            }
            self.v[i].shadowed_by = mask;
        }
        self.cand = cand;
        self.range = range;
    }

    /// Rasterise every surface into the G-buffer. Opaque surfaces go front to back by their
    /// nearest depth (the depth test makes the result order-independent up to exact ties, and
    /// most hidden pixels are then rejected before the intersection is solved); lighten parts
    /// follow in list order. Approximation: a lighten part is no longer covered by a nearer
    /// part that the original draws after it.
    pub fn rasterise(&mut self, gb: &mut GBuf, _cfg: &Cfg) {
        let mut order = std::mem::take(&mut self.order);
        order.clear();
        order.extend((1..self.v.len() as u16).filter(|&i| !self.v[i as usize].lighten));
        order.sort_by(|&a, &b| self.v[a as usize].zmin.total_cmp(&self.v[b as usize].zmin).then(a.cmp(&b)));
        order.extend((1..self.v.len() as u16).filter(|&i| self.v[i as usize].lighten));
        for &id in &order {
            let sf = &self.v[id as usize];
            match sf.kind {
                Kind::Ellipsoid => raster_ellipsoid(gb, sf, id),
                Kind::Triangle => raster_triangle(gb, sf, id),
            }
        }
        self.order = order;
    }
}

/// Ray / ellipsoid at an output pixel: (t, unit-sphere hit, e, coverage∈0..1) or None.
#[inline]
pub fn hit(sf: &Surf, ox: f32, oy: f32) -> Option<(f32, V3, f32)> {
    let lo = vadd(sf.lo0, vadd(vmul(sf.lox, ox), vmul(sf.loy, oy)));
    let ld = vadd(sf.ld0, vadd(vmul(sf.ldx, ox), vmul(sf.ldy, oy)));
    let a = dot(ld, ld);
    let b = dot(lo, ld);
    let cc = dot(lo, lo);
    let e = cc - b * b / a;
    if e >= 1.0 + sf.band {
        return None;
    }
    let t = if e <= 1.0 { (-b - (b * b - a * (cc - 1.0)).max(0.0).sqrt()) / a } else { -b / a };
    let mut hp = vadd(lo, vmul(ld, t));
    if e > 1.0 {
        hp = norm(hp);
    }
    Some((t, hp, e))
}


/// Row span of an ellipsoid: `q(x) = b² − a·(cc − 1 − band)` (≥ 0 within the anti-aliasing band)
/// is exactly quadratic in (x, y) for both ray models (weak: `a` constant; perspective: `lo`
/// constant).
#[inline]
fn row_span(sf: &Surf, fy: f64, x0: i32, x1: i32) -> Option<(i32, i32)> {
    let (qa, qb, qc) = sf.pq.row(fy);
    if qa >= -1e-15 {
        return Some((x0, x1));
    }
    let disc = qb * qb - 4.0 * qa * qc;
    if disc < 0.0 {
        return None;
    }
    let sq = disc.sqrt();
    let (r1, r2) = ((-qb + sq) / (2.0 * qa), (-qb - sq) / (2.0 * qa));
    let a = ((r1.min(r2)).floor() as i32 - 1).max(x0);
    let b = ((r1.max(r2)).ceil() as i32 + 2).min(x1);
    (a < b).then_some((a, b))
}

fn raster_ellipsoid(gb: &mut GBuf, sf: &Surf, id: u16) {
    let [bx0, y0, bx1, y1] = sf.bbox;
    let w = gb.w;
    let band = sf.band as f64;
    let weak = !sf.persp;
    let zmin = sf.zmin;
    let cz = sf.c[2];
    let lighten = sf.lighten;
    // weak perspective: a = |ld|² is constant over the part
    let inv_a_w = (1.0 / sf.pa.c) as f32;
    // value, first and second forward difference of a row polynomial at x0
    let fd = |p: &Poly2, y: f64, x0: f64| {
        let (qa, qb, qc) = p.row(y);
        ((qa * x0 + qb) * x0 + qc, 2.0 * qa * x0 + qa + qb, 2.0 * qa)
    };
    for oy in y0..y1 {
        let Some((x0, x1)) = row_span(sf, oy as f64, bx0, bx1) else { continue };
        let fy = oy as f64;
        // disc and a are quadratic in x, b is linear (both ray models): forward differences.
        // Depth: z = c.z + t (weak: rays start on z = c.z with d.z = 1) or z = t (perspective).
        let (mut disc, mut dd, d2) = fd(&sf.pd, fy, x0 as f64);
        let (mut a, mut da, a2) = fd(&sf.pa, fy, x0 as f64);
        let (mut b, db, _) = fd(&sf.pb, fy, x0 as f64);
        let (mut rx0, mut rx1) = (i32::MAX, i32::MIN);
        let (r0, r1) = (oy as usize * w + x0 as usize, oy as usize * w + x1 as usize);
        // zipped row slices: no bounds checks in the pixel loop
        let px = gb.m1[r0..r1].iter_mut().zip(gb.z1[r0..r1].iter_mut()).zip(gb.m2[r0..r1].iter_mut().zip(gb.z2[r0..r1].iter_mut())).zip(gb.bz[r0..r1].iter());
        for (ox, (((m1, z1), (m2, z2)), bz)) in (x0..x1).zip(px) {
            // within the anti-aliasing band: disc > −band·a; fully inside: disc > band·a
            let ba = band * a;
            if disc > -ba && !(opaque_z(*m1, *z1) < zmin) {
                let inv_a = if weak { inv_a_w } else { (1.0 / a) as f32 };
                let t = if disc >= 0.0 { (-(b as f32) - (disc as f32).sqrt()) * inv_a } else { -(b as f32) * inv_a };
                let z = if weak { cz + t } else { t };
                if z >= 16.0 {
                    let cov = if disc > ba {
                        255
                    } else {
                        // e = 1 − disc/a; ∇e = −(∇disc·a − disc·∇a)/a²
                        let (x, y) = (ox as f64, oy as f64);
                        let gx = |p: &Poly2| 2.0 * p.xx * x + p.xy * y + p.x;
                        let gy = |p: &Poly2| 2.0 * p.yy * y + p.xy * x + p.y;
                        let ia2 = 1.0 / (a * a);
                        let ex = (gx(&sf.pd) * a - disc * gx(&sf.pa)) * ia2;
                        let ey = (gy(&sf.pd) * a - disc * gy(&sf.pa)) * ia2;
                        let gl = (ex * ex + ey * ey).sqrt().max(1e-9);
                        let c = ((0.5 + disc / a / gl) as f32).clamp(0.0, 1.0);
                        (c * 255.0 + 0.5) as u8
                    };
                    if cov > 0 {
                        insert_px(m1, z1, m2, z2, bz, id, z, cov, lighten);
                        rx0 = rx0.min(ox);
                        rx1 = rx1.max(ox + 1);
                    }
                }
            }
            disc += dd;
            dd += d2;
            a += da;
            da += a2;
            b += db;
        }
        if rx0 < rx1 {
            let r = &mut gb.rows[oy as usize];
            r.0 = r.0.min(rx0);
            r.1 = r.1.max(rx1);
        }
    }
}

fn raster_triangle(gb: &mut GBuf, sf: &Surf, id: u16) {
    let [x0, y0, x1, y1] = sf.bbox;
    let w = gb.w;
    for oy in y0..y1 {
        let fy = oy as f32;
        let (mut rx0, mut rx1) = (i32::MAX, i32::MIN);
        // row span: every edge function ≥ −½ (anti-aliased fringe) / ≥ 0
        // x interval where every edge function ≥ its margin (−½ / +½ for anti-aliased edges)
        let span = |aa_margin: f32| -> (f32, f32) {
            let (mut lo, mut hi) = (x0 as f32, (x1 - 1) as f32);
            for (k, e) in sf.edges.iter().enumerate() {
                let m = if sf.aa & (1 << k) != 0 { aa_margin } else { 0.0 };
                let r = m - e[1] * fy - e[2];
                if e[0] > 1e-6 {
                    lo = lo.max(r / e[0]);
                } else if e[0] < -1e-6 {
                    hi = hi.min(r / e[0]);
                } else if r > 0.0 {
                    hi = lo - 1.0;
                }
            }
            (lo, hi)
        };
        let (lo, hi) = span(-0.5);
        if lo > hi {
            continue;
        }
        let (sx0, sx1) = ((lo.floor() as i32).max(x0), (hi.ceil() as i32 + 1).min(x1));
        // fully covered interior: no per-edge work
        let (ilo, ihi) = span(0.5);
        let (ix0, ix1) = if ilo <= ihi { ((ilo.ceil() as i32 + 1).max(sx0), (ihi.floor() as i32).min(sx1)) } else { (sx1, sx1) };
        let row = oy as usize * w;
        for ox in sx0..sx1 {
            let fx = ox as f32;
            if ox >= ix0 && ox < ix1 {
                let z = sf.tz[0] + sf.tz[1] * fx + sf.tz[2] * fy;
                gb.insert(row + ox as usize, id, z, 255, false);
                rx0 = rx0.min(ox);
                rx1 = rx1.max(ox + 1);
                continue;
            }
            let mut cov = 1.0f32;
            for (k, e) in sf.edges.iter().enumerate() {
                let d = e[0] * fx + e[1] * fy + e[2];
                if sf.aa & (1 << k) != 0 {
                    cov *= (0.5 + d).clamp(0.0, 1.0);
                } else if d < 0.0 {
                    cov = 0.0;
                }
                if cov <= 0.0 {
                    break;
                }
            }
            if cov <= 0.0 {
                continue;
            }
            let z = sf.tz[0] + sf.tz[1] * fx + sf.tz[2] * fy;
            gb.insert(oy as usize * w + ox as usize, id, z, (cov * 255.0 + 0.5) as u8, false);
            rx0 = rx0.min(ox);
            rx1 = rx1.max(ox + 1);
        }
        if rx0 < rx1 {
            let r = &mut gb.rows[oy as usize];
            r.0 = r.0.min(rx0);
            r.1 = r.1.max(rx1);
        }
    }
}

/// Two-layer G-buffer (see the module docs), packed: per pixel two metadata words and two
/// depths. `m1` = front id (bits 0..15) | coverage (16..23) | lighten amount / 2 (24..30) |
/// depth-valid (31); `m2` = back id | coverage << 16. A depth is only stored when its word says
/// so; otherwise the backdrop depth applies, so the per-frame reset is two word fills.
#[derive(Default)]
pub struct GBuf {
    pub w: usize,
    pub h: usize,
    m1: Vec<u32>,
    z1: Vec<f32>,
    m2: Vec<u32>,
    z2: Vec<f32>,
    /// Backdrop depth (copy of the cache's upscaled depth).
    bz: Vec<f32>,
    /// Per row: touched x range [x0, x1) this frame.
    pub rows: Vec<(i32, i32)>,
    bd_gen: usize,
}

const VALID: u32 = 1 << 31;

impl GBuf {
    pub fn begin(&mut self, w: usize, h: usize, bd: &BackdropCache) {
        let n = w * h;
        if self.w != w || self.h != h || self.bd_gen != bd.generation() || self.m1.len() != n {
            self.w = w;
            self.h = h;
            self.bd_gen = bd.generation();
            self.m1.clear();
            self.m1.resize(n, 0);
            self.m2.clear();
            self.m2.resize(n, 0);
            self.z2.resize(n, 0.0);
            self.bz.clear();
            self.bz.extend_from_slice(&bd.depth);
            self.z1.clear();
            self.z1.extend_from_slice(&bd.depth);
            self.rows.clear();
            self.rows.resize(h, (i32::MAX, i32::MIN));
            return;
        }
        for (y, r) in self.rows.iter_mut().enumerate() {
            if r.0 < r.1 {
                let (a, b) = (y * w + r.0 as usize, y * w + r.1 as usize);
                self.m1[a..b].fill(0);
                self.m2[a..b].fill(0);
                self.z1[a..b].copy_from_slice(&self.bz[a..b]);
            }
            *r = (i32::MAX, i32::MIN);
        }
    }

    #[inline]
    pub fn id1(&self, i: usize) -> u16 {
        self.m1[i] as u16
    }
    #[inline]
    pub fn c1(&self, i: usize) -> u8 {
        let m = self.m1[i];
        if m & VALID == 0 || m as u16 == 0 && m & 0x00ff_0000 == 0 {
            255
        } else {
            (m >> 16) as u8
        }
    }
    #[inline]
    pub fn lit(&self, i: usize) -> u8 {
        (((self.m1[i] >> 24) & 0x7f) * 2 + ((self.m1[i] >> 24) & 1)) as u8
    }
    /// Front depth (the backdrop depth where nothing was drawn).
    #[inline]
    pub fn z1(&self, i: usize) -> f32 {
        self.z1[i]
    }
    #[inline]
    pub fn id2(&self, i: usize) -> u16 {
        self.m2[i] as u16
    }
    #[inline]
    pub fn c2(&self, i: usize) -> u8 {
        (self.m2[i] >> 16) as u8
    }
    #[inline]
    pub fn z2(&self, i: usize) -> f32 {
        if self.m2[i] as u16 != 0 {
            self.z2[i]
        } else {
            self.bz[i]
        }
    }
    /// Depth of the front surface if it covers the pixel fully, else +∞.
    #[inline]
    pub fn opaque_z(&self, i: usize) -> f32 {
        opaque_z(self.m1[i], self.z1[i])
    }

    #[inline]
    pub fn insert(&mut self, i: usize, id: u16, z: f32, cov: u8, lighten: bool) {
        insert_px(&mut self.m1[i], &mut self.z1[i], &mut self.m2[i], &mut self.z2[i], &self.bz[i], id, z, cov, lighten);
    }

    /// Row slices (m1, z1, m2, z2, bz) of [a, b).
    #[inline]
    pub fn row(&self, a: usize, b: usize) -> (&[u32], &[f32], &[u32], &[f32], &[f32]) {
        (&self.m1[a..b], &self.z1[a..b], &self.m2[a..b], &self.z2[a..b], &self.bz[a..b])
    }
}

/// [`GBuf::opaque_z`] on a pixel's words (`z1` is always valid: the backdrop depth when empty).
#[inline(always)]
pub fn opaque_z(m: u32, z1: f32) -> f32 {
    // empty (backdrop) or fully covered front
    if m & VALID == 0 || m & 0x00ff_0000 == 0x00ff_0000 {
        z1
    } else {
        f32::INFINITY
    }
}

/// Depth-test and insert a fragment into one pixel's G-buffer words (see [`GBuf`]).
#[inline(always)]
#[allow(clippy::too_many_arguments)]
pub fn insert_px(m1: &mut u32, z1: &mut f32, m2: &mut u32, z2: &mut f32, bz: &f32, id: u16, z: f32, cov: u8, lighten: bool) {
    let m = *m1;
    let zf = *z1;
    let id1 = m as u16;
    let c1 = if m & VALID == 0 || id1 == 0 { 255 } else { (m >> 16) & 0xff };
    if lighten {
        if z <= zf {
            let lit = ((m >> 24) & 0x7f).max(cov as u32 >> 1);
            let mut nm = (m & 0x00ff_ffff) | lit << 24;
            if cov == 255 {
                // nothing drawn later can cover it (the original writes depth 0)
                if m & VALID == 0 {
                    nm = (nm & !0x00ff_0000) | (255 << 16);
                }
                nm |= VALID;
                *z1 = 0.0;
            }
            *m1 = nm;
        }
        return;
    }
    if z > zf {
        let zb = if *m2 as u16 != 0 { *z2 } else { *bz };
        if c1 < 255 && z <= zb {
            *m2 = id as u32 | (cov as u32) << 16;
            *z2 = z;
        }
        return;
    }
    if cov < 255 {
        *m2 = if id1 == 0 { 0 } else { id1 as u32 | c1 << 16 };
        *z2 = zf;
    }
    *m1 = id as u32 | (cov as u32) << 16 | (m & 0x7f00_0000) | VALID;
    *z1 = z;
}

/// Backdrop depth at an output pixel ([`FAR`] if none).
#[inline]
pub fn bd_depth(bd: &BackdropCache, i: usize) -> f32 {
    bd.depth.get(i).copied().unwrap_or(FAR)
}

