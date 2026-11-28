//! Shadows and contact AO received by the backdrop.
//!
//! Computed on the original 320×200 grid inside screen regions bounded per actor (evaluated
//! every 2 pixels, every 4 for large regions except around the feet, filled bilinearly from
//! same-depth samples, and only within the rectangle of samples that actually darken), from the
//! backdrop depth: the receiving point is `P = ((X+½−160)·z/K, (Y+½−100)·z/Ky, z)` in camera space
//! and its normal comes from the depth of the neighbours (the side with the smaller depth step,
//! so occluder edges do not tilt it). The resulting darkening factor is upsampled to the output
//! with bilinear weights that ignore taps at a different depth (no bleeding across steps).
//! * Shadows 1: a soft blob under each actor: horizontal distance (perpendicular to world up) to
//!   the actor's foot point against the actor's footprint radius, faded with the height
//!   difference and with how much the receiver faces up — so it lies on floors, stairs and
//!   slopes but not on walls behind the actor.
//! * Shadows 2: every ellipsoid of the actor is a soft occluder of the ray from `P` towards the
//!   view's light (see [`super::shade::soft_shadow`]), faded on receivers facing away from the
//!   light; plus a lighter contact blob.
//! * AmbientOcclusion: sphere-to-point occlusion of the receiver by the actor's parts.
use super::backdrop::BackdropCache;
use super::raster::{Kind, Surfaces};
use super::{dot, norm, smoothstep, vsub, Cfg};
use crate::math::V3;
use crate::{HEIGHT, PIXELS, WIDTH};

#[derive(Default)]
pub struct Receivers {
    /// Darkening factor per original pixel (1 = unchanged).
    pub f: Vec<f32>,
    rects: Vec<[i32; 4]>,
    tparts: Vec<u16>,
    tstart: Vec<u32>,
    near: Vec<u16>,
    mask: Vec<u8>,
    tmp: Vec<f32>,
    /// Per thing light-space maps (Shadows 2).
    pub maps: Vec<LightMap>,
}

impl Receivers {
    pub fn clear(&mut self) {
        if self.f.len() != PIXELS {
            self.f.clear();
            self.f.resize(PIXELS, 1.0);
        }
        for r in self.rects.drain(..) {
            for y in r[1]..r[3] {
                self.f[y as usize * WIDTH + r[0] as usize..y as usize * WIDTH + r[2] as usize].fill(1.0);
            }
        }
    }

    pub fn compute(&mut self, surfs: &Surfaces, bd: &mut BackdropCache, cfg: &Cfg, f: f32) {
        bd.ensure_geometry(f);
        let bd = &*bd;
        self.clear();
        let rig = surfs.rig();
        let (k, ky) = (surfs.k, surfs.ky);
        let nt = surfs.things.len();
        // parts per thing
        self.tstart.clear();
        self.tparts.clear();
        for t in 0..nt {
            self.tstart.push(self.tparts.len() as u32);
            for (i, sf) in surfs.v.iter().enumerate().skip(1) {
                if sf.kind == Kind::Ellipsoid && !sf.lighten && sf.thing as usize == t {
                    self.tparts.push(i as u16);
                }
            }
        }
        self.tstart.push(self.tparts.len() as u32);
        if cfg.shadows >= 2 {
            self.maps.resize(nt, LightMap::default());
            for t in 0..nt {
                let tb = surfs.things[t];
                let parts = &self.tparts[self.tstart[t] as usize..self.tstart[t + 1] as usize];
                self.maps[t].build(surfs, parts, tb.c, tb.r.max(1.0), rig.l);
            }
        }
        let screen_box = |q: V3, r: f32| -> Option<[f32; 4]> {
            if q[2] < 64.0 {
                return Some([0.0, 0.0, WIDTH as f32, HEIGHT as f32]);
            }
            let (x, y) = (160.0 + q[0] * k / q[2], 100.0 + q[1] * ky / q[2]);
            let rp = r * k / q[2];
            Some([x - rp, y - rp, x + rp, y + rp])
        };
        for t in 0..nt {
            let tb = surfs.things[t];
            let parts = &self.tparts[self.tstart[t] as usize..self.tstart[t + 1] as usize];
            if parts.is_empty() || tb.r <= 0.0 {
                continue;
            }
            let foot = surfs.foot_cam(t);
            let mut bx = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
            let mut grow = |b: Option<[f32; 4]>| {
                if let Some(b) = b {
                    bx = [bx[0].min(b[0]), bx[1].min(b[1]), bx[2].max(b[2]), bx[3].max(b[3])];
                }
            };
            if cfg.shadows >= 1 {
                grow(screen_box(foot, tb.foot_r * 1.4 + 8.0));
            }
            if cfg.shadows >= 2 {
                // along −L down to half a radius below the floor under the actor
                let up_l = dot(rig.l, rig.up).max(0.25);
                let reach = ((dot(vsub(tb.c, foot), rig.up) + tb.r * 1.5) / up_l).max(tb.r);
                for step in 0..=4 {
                    let d = reach * step as f32 / 4.0;
                    grow(screen_box(vsub(tb.c, super::vmul(rig.l, d)), tb.r * 1.15 + d * rig.penumbra * 2.0));
                }
            }
            // contact AO: only parts close to the floor contribute
            self.near.clear();
            if cfg.ao {
                for &j in parts {
                    let sj = &surfs.v[j as usize];
                    if dot(vsub(sj.c, foot), rig.up) - sj.rmax < 0.2 * tb.r {
                        self.near.push(j);
                    }
                }
                if !self.near.is_empty() {
                    grow(screen_box(foot, tb.foot_r * 1.8 + 8.0));
                }
            }
            let x0 = (bx[0].floor() as i32).clamp(0, WIDTH as i32);
            let y0 = (bx[1].floor() as i32).clamp(0, HEIGHT as i32);
            let x1 = (bx[2].ceil() as i32 + 1).clamp(0, WIDTH as i32);
            let y1 = (bx[3].ceil() as i32 + 1).clamp(0, HEIGHT as i32);
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            let (blob_k, blob_on) = match cfg.shadows {
                1 => (0.50, true),
                2 => (0.28, true),
                _ => (0.0, false),
            };
            let near = &self.near;
            let maps = &self.maps;
            let eval = |x: usize, y: usize| -> f32 {
                    let i = y * WIDTH + x;
                    if !bd.ook[i] {
                        return 1.0;
                    }
                    let p = bd.opos[i];
                    // candidate terms without the receiver normal first (cheap rejects)
                    let mut blob = 0.0f32;
                    if blob_on {
                        let dv = vsub(p, foot);
                        let up = dot(dv, rig.up);
                        let hz = vsub(dv, super::vmul(rig.up, up));
                        let hd2 = dot(hz, hz) / (tb.foot_r * tb.foot_r).max(1.0);
                        if hd2 < 1.15 * 1.15 {
                            blob = (1.0 - smoothstep(0.3, 1.15, hd2.sqrt())) * (1.0 - smoothstep(0.08 * tb.r, 0.4 * tb.r + 20.0, up.abs()));
                        }
                    }
                    let mut sh = 0.0f32;
                    if cfg.shadows >= 2 {
                        let m = &maps[t];
                        sh = m.lookup(p, rig.l, rig.penumbra, m.cell);
                    }
                    let mut ao_on = false;
                    if !self.near.is_empty() {
                        let dc = vsub(foot, p);
                        let reach = tb.foot_r * 2.0 + 8.0;
                        ao_on = dot(dc, dc) < reach * reach;
                    }
                    if blob <= 0.0 && sh <= 0.0 && !ao_on {
                        return 1.0;
                    }
                    let n = bd.onrm[i];
                    let mut keep = 1.0f32;
                    if blob > 0.0 {
                        keep *= 1.0 - blob_k * blob * smoothstep(0.2, 0.75, dot(n, rig.up));
                    }
                    if sh > 0.0 {
                        let facing = smoothstep(-0.15, 0.3, dot(n, rig.l));
                        keep *= 1.0 - rig.shadow * sh * facing;
                    }
                    if ao_on {
                        let mut occ = 0.0;
                        for &j in near {
                            let sj = &surfs.v[j as usize];
                            let dv = vsub(sj.c, p);
                            let l2 = dot(dv, dv).max(1.0);
                            let cosv = dot(n, dv) / l2.sqrt();
                            if cosv > 0.0 {
                                occ += cosv * (sj.rgeo * sj.rgeo / l2).min(1.0);
                            }
                        }
                        keep *= 1.0 - (occ * 0.55).min(0.45);
                    }
                    keep
            };
            // receivers are soft: evaluate on a k×k grid (k = 4 for large regions), fill the rest
            // bilinearly from same-depth grid samples (directly where none qualifies)
            let k = if (x1 - x0) * (y1 - y0) > 16000 { 4usize } else { 2 };
            // around the feet the contact shadow / AO stay on the finer 2-pixel grid
            let fb = screen_box(foot, tb.foot_r * 1.3 + 8.0).unwrap_or([0.0; 4]);
            let fine = [fb[0].floor() as i32, fb[1].floor() as i32, fb[2].ceil() as i32, fb[3].ceil() as i32];
            let in_fine = |x: usize, y: usize, m: i32| {
                let (x, y) = (x as i32, y as i32);
                x >= fine[0] - m && x < fine[2] + m && y >= fine[1] - m && y < fine[3] + m
            };
            let mut tmp = std::mem::take(&mut self.tmp);
            tmp.resize(PIXELS, 1.0);
            let (gx0, gy0) = (x0 as usize / k * k, y0 as usize / k * k);
            let inr = |x: usize, y: usize| x >= x0 as usize && x < x1 as usize && y >= y0 as usize && y < y1 as usize;
            // grid samples; only darkening ones are kept, and the rest of the work is bounded by
            // their rectangle (the conservative region is usually much larger than the shadow)
            let mut db = [usize::MAX, usize::MAX, 0usize, 0usize];
            let (gx0, gy0) = (gx0 / 2 * 2, gy0 / 2 * 2);
            for y in (gy0..y1 as usize).step_by(2) {
                for x in (gx0..x1 as usize).step_by(2) {
                    let on_grid = (x % k == 0 && y % k == 0) || in_fine(x, y, 3);
                    if on_grid && inr(x, y) {
                        let v = eval(x, y);
                        if v < 0.995 {
                            tmp[y * WIDTH + x] = v;
                            db = [db[0].min(x), db[1].min(y), db[2].max(x + 1), db[3].max(y + 1)];
                        }
                    }
                }
            }
            if db[0] >= db[2] {
                self.tmp = tmp;
                continue;
            }
            let (x0, y0, x1, y1) = (
                (db[0].saturating_sub(k) as i32).max(x0),
                (db[1].saturating_sub(k) as i32).max(y0),
                ((db[2] + k) as i32).min(x1),
                ((db[3] + k) as i32).min(y1),
            );
            for y in y0 as usize..y1 as usize {
                for x in x0 as usize..x1 as usize {
                    let k = if in_fine(x, y, 0) { 2 } else { k };
                    if x % k == 0 && y % k == 0 {
                        continue;
                    }
                    let i = y * WIDTH + x;
                    if !bd.ook[i] {
                        continue;
                    }
                    let z = bd.odepth[i];
                    let tol = 0.03 * z + 8.0;
                    let (xa, ya) = (x / k * k, y / k * k);
                    let (tx, ty) = ((x - xa) as f32 / k as f32, (y - ya) as f32 / k as f32);
                    let (mut acc, mut wsum) = (0.0f32, 0.0f32);
                    for (cx, cy, wt) in [(xa, ya, (1.0 - tx) * (1.0 - ty)), (xa + k, ya, tx * (1.0 - ty)), (xa, ya + k, (1.0 - tx) * ty), (xa + k, ya + k, tx * ty)] {
                        if wt > 0.0 && inr(cx, cy) && bd.ook[cy * WIDTH + cx] && (bd.odepth[cy * WIDTH + cx] - z).abs() <= tol {
                            acc += tmp[cy * WIDTH + cx] * wt;
                            wsum += wt;
                        }
                    }
                    tmp[i] = if wsum >= 0.3 { acc / wsum } else { eval(x, y) };
                }
            }
            for y in y0 as usize..y1 as usize {
                for x in x0 as usize..x1 as usize {
                    let i = y * WIDTH + x;
                    let keep = tmp[i];
                    tmp[i] = 1.0;
                    if keep < 0.995 {
                        self.f[i] *= keep;
                    }
                }
            }
            self.tmp = tmp;
            self.rects.push([x0, y0, x1, y1]);
        }
    }

    /// Darken the backdrop in `out` with the receiver factors (depth-aware bilinear upsampling).
    pub fn apply(&mut self, out: &mut [u32], bd: &BackdropCache, cfg: &Cfg, dirty: &mut [(i32, i32)]) {
        let s = cfg.s;
        let w = WIDTH * s;
        let sf = s as f32;
        // union of the receiver rectangles, per row (each pixel darkened once)
        let mut span = [(i32::MAX, i32::MIN); HEIGHT];
        for r in &self.rects {
            for sp in span.iter_mut().take(r[3] as usize).skip(r[1] as usize) {
                *sp = (sp.0.min(r[0]), sp.1.max(r[2]));
            }
        }
        // per output offset inside a source pixel: (first tap of the 3×3 neighbourhood, weight)
        let taps: Vec<(usize, f32)> = (0..s)
            .map(|d| {
                let p = (d as f32 + 0.5) / sf;
                if p < 0.5 {
                    (0, p + 0.5)
                } else {
                    (1, p - 0.5)
                }
            })
            .collect();
        // source pixels whose output block samples a darkened tap: dilate the darkened set
        self.mask.resize(PIXELS, 0);
        for (y, &(sx0, sx1)) in span.iter().enumerate() {
            for x in sx0.max(0) as usize..sx1.max(0) as usize {
                if self.f[y * WIDTH + x] < 1.0 {
                    for yy in y.saturating_sub(1)..(y + 2).min(HEIGHT) {
                        for xx in x.saturating_sub(1)..(x + 2).min(WIDTH) {
                            self.mask[yy * WIDTH + xx] = 1;
                        }
                    }
                }
            }
        }
        for y in 0..HEIGHT {
            let (sx0, sx1) = span[y];
            let (sx0, sx1) = if y > 0 && span[y - 1].0 < span[y - 1].1 { (sx0.min(span[y - 1].0), sx1.max(span[y - 1].1)) } else { (sx0, sx1) };
            let (sx0, sx1) = if y + 1 < HEIGHT && span[y + 1].0 < span[y + 1].1 { (sx0.min(span[y + 1].0), sx1.max(span[y + 1].1)) } else { (sx0, sx1) };
            if sx0 >= sx1 {
                continue;
            }
            let (sx0, sx1) = ((sx0 - 1).max(0) as usize, ((sx1 + 1) as usize).min(WIDTH));
            let mut touched = (usize::MAX, 0usize);
            for x in sx0..sx1 {
                if self.mask[y * WIDTH + x] == 0 {
                    continue;
                }
                self.mask[y * WIDTH + x] = 0;
                touched = (touched.0.min(x * s), touched.1.max(x * s + s));
                // depth edge in the 3×3 neighbourhood? (else plain bilinear)
                let zc = bd.odepth[y * WIDTH + x];
                let tol = 0.04 * zc.abs() + 16.0;
                let mut edge = false;
                for yy in y.saturating_sub(1)..(y + 2).min(HEIGHT) {
                    for xx in x.saturating_sub(1)..(x + 2).min(WIDTH) {
                        edge |= (bd.odepth[yy * WIDTH + xx] - zc).abs() > tol;
                    }
                }
                if !edge {
                    // plain bilinear from the clamped 3×3 neighbourhood with per-scale weights
                    let at = |dx: isize, dy: isize| {
                        let xx = (x as isize + dx).clamp(0, WIDTH as isize - 1) as usize;
                        let yy = (y as isize + dy).clamp(0, HEIGHT as isize - 1) as usize;
                        self.f[yy * WIDTH + xx]
                    };
                    let nb = [[at(-1, -1), at(0, -1), at(1, -1)], [at(-1, 0), at(0, 0), at(1, 0)], [at(-1, 1), at(0, 1), at(1, 1)]];
                    for (dy, &(ya, ty)) in taps.iter().enumerate() {
                        let r = [0, 1, 2].map(|c| nb[ya][c] + (nb[ya + 1][c] - nb[ya][c]) * ty);
                        let o0 = (y * s + dy) * w + x * s;
                        for (dx, &(xa, tx)) in taps.iter().enumerate() {
                            let f = r[xa] + (r[xa + 1] - r[xa]) * tx;
                            if f < 0.998 {
                                let o = o0 + dx;
                                let c = out[o];
                                let k = (f * 256.0) as u32;
                                out[o] = 0xff00_0000 | ((((c >> 16) & 0xff) * k) >> 8) << 16 | ((((c >> 8) & 0xff) * k) >> 8) << 8 | (((c & 0xff) * k) >> 8);
                            }
                        }
                    }
                    continue;
                }
                for oy in y * s..y * s + s {
                    let fy = ((oy as f32 + 0.5) / sf - 0.5).max(0.0);
                    let y0 = (fy as usize).min(HEIGHT - 1);
                    let y1 = (y0 + 1).min(HEIGHT - 1);
                    let ty = fy - y0 as f32;
                    for ox in x * s..x * s + s {
                        let fx = ((ox as f32 + 0.5) / sf - 0.5).max(0.0);
                        let x0 = (fx as usize).min(WIDTH - 1);
                        let x1 = (x0 + 1).min(WIDTH - 1);
                        let tx = fx - x0 as f32;
                        let taps = [(y0 * WIDTH + x0, (1.0 - tx) * (1.0 - ty)), (y0 * WIDTH + x1, tx * (1.0 - ty)), (y1 * WIDTH + x0, (1.0 - tx) * ty), (y1 * WIDTH + x1, tx * ty)];
                        let o = oy * w + ox;
                        let f = if !edge {
                            taps.iter().map(|&(p, wt)| self.f[p] * wt).sum::<f32>()
                        } else {
                            let zo = bd.depth[o];
                            let tol = 0.04 * zo.abs() + 16.0;
                            let (mut acc, mut wsum) = (0.0f32, 0.0f32);
                            for &(p, wt) in &taps {
                                let wt = if (bd.odepth[p] - zo).abs() <= tol { wt } else { wt * 0.001 };
                                acc += self.f[p] * wt;
                                wsum += wt;
                            }
                            if wsum > 0.0 {
                                acc / wsum
                            } else {
                                1.0
                            }
                        };
                        if f < 0.998 {
                            let c = out[o];
                            let k = (f * 256.0) as u32;
                            out[o] = 0xff00_0000 | ((((c >> 16) & 0xff) * k) >> 8) << 16 | ((((c >> 8) & 0xff) * k) >> 8) << 8 | (((c & 0xff) * k) >> 8);
                        }
                    }
                }
            }
            if touched.0 < touched.1 {
                for oy in y * s..y * s + s {
                    let d = &mut dirty[oy];
                    d.0 = d.0.min(touched.0 as i32);
                    d.1 = d.1.max(touched.1 as i32);
                }
            }
        }
    }
}

/// Light-space map of one actor: an orthographic view along the light over the actor's
/// bounding sphere, storing per cell the soft occupancy of its ellipsoids and the light-side
/// depth of the top-most occluder (coordinate along the light direction, larger = nearer the
/// light). Two box-filtered mips give penumbrae that widen with the distance to the occluder;
/// the depth test is a 2×2 percentage-closer filter. Used for the backdrop and for the actors.
#[derive(Clone, Default)]
pub struct LightMap {
    pub c: V3,
    pub u: V3,
    pub v: V3,
    pub r: f32,
    pub cell: f32,
    occ: [Vec<f32>; 3],
    depth: Vec<f32>,
}

pub const LM_N: usize = 64;

impl LightMap {
    #[inline]
    fn coords(&self, p: V3, l: V3) -> (f32, f32, f32) {
        let d = vsub(p, self.c);
        (dot(d, self.u), dot(d, self.v), dot(d, l))
    }

    /// Shadow amount (0..1) at camera-space point `p`; `bias` in world units.
    #[inline]
    pub fn lookup(&self, p: V3, l: V3, penumbra: f32, bias: f32) -> f32 {
        let (a, b, h) = self.coords(p, l);
        let gx = (a + self.r) / self.cell - 0.5;
        let gy = (b + self.r) / self.cell - 0.5;
        if !(-1.0..LM_N as f32).contains(&gx) || !(-1.0..LM_N as f32).contains(&gy) {
            return 0.0;
        }
        // percentage-closer test on the 2×2 level-0 cells around the point (bilinear weights)
        let x = gx.clamp(0.0, (LM_N - 1) as f32 - 0.001);
        let y = gy.clamp(0.0, (LM_N - 1) as f32 - 0.001);
        let (x0, y0) = (x as usize, y as usize);
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let i = y0 * LM_N + x0;
        let taps = [(i, (1.0 - fx) * (1.0 - fy)), (i + 1, fx * (1.0 - fy)), (i + LM_N, (1.0 - fx) * fy), (i + LM_N + 1, fx * fy)];
        let (mut pcf, mut dist, mut wd) = (0.0f32, 0.0f32, 0.0f32);
        for &(k, wt) in &taps {
            let d = self.depth[k] - h;
            if d > bias {
                pcf += wt;
                dist += d * wt;
                wd += wt;
            }
        }
        if pcf <= 0.0 {
            return 0.0;
        }
        let dist = dist / wd;
        // blur radius: base softness plus growth with the occluder distance, in level-0 cells
        let blur = 1.4 + dist * penumbra / self.cell;
        // ≈ log2(blur) on [1, 4], piecewise linear
        let lev = if blur < 2.0 { (blur - 1.0).max(0.0) } else { (1.0 + (blur - 2.0) * 0.5).min(2.0) };
        let l0 = lev.floor() as usize;
        let f = lev - l0 as f32;
        let s0 = self.sample(l0, gx, gy);
        let occ = if f < 0.01 || l0 >= 2 { s0 } else { s0 + (self.sample(l0 + 1, gx, gy) - s0) * f };
        occ * smoothstep(0.0, 1.0, pcf)
    }

    #[inline]
    fn sample(&self, lev: usize, gx: f32, gy: f32) -> f32 {
        let n = LM_N >> lev;
        let k = (1 << lev) as f32;
        let x = ((gx + 0.5) / k - 0.5).clamp(0.0, (n - 1) as f32 - 0.001);
        let y = ((gy + 0.5) / k - 0.5).clamp(0.0, (n - 1) as f32 - 0.001);
        let (x0, y0) = (x as usize, y as usize);
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let o = &self.occ[lev];
        let i = y0 * n + x0;
        let a = o[i] + (o[i + 1] - o[i]) * fx;
        let b = o[i + n] + (o[i + n + 1] - o[i + n]) * fx;
        a + (b - a) * fy
    }

    /// Build for the parts `parts` of `surfs` (bounding sphere `c`, `r`) along light `l`.
    pub fn build(&mut self, surfs: &Surfaces, parts: &[u16], c: V3, r: f32, l: V3) {
        let helper = if l[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
        self.u = norm(super::cross(helper, l));
        self.v = super::cross(l, self.u);
        self.c = c;
        self.r = r * 1.15 + 1.0;
        self.cell = 2.0 * self.r / LM_N as f32;
        for (k, o) in self.occ.iter_mut().enumerate() {
            let n = LM_N >> k;
            o.clear();
            o.resize(n * n, 0.0);
        }
        self.depth.clear();
        self.depth.resize(LM_N * LM_N, f32::MIN);
        const PEN: f32 = 0.10;
        for &j in parts {
            let sj = &surfs.v[j as usize];
            let ld = super::mv(&sj.ai, l);
            let la = dot(ld, ld);
            let base = super::mv(&sj.ai, vsub(c, sj.c));
            let (au, av) = (super::mv(&sj.ai, self.u), super::mv(&sj.ai, self.v));
            let pc = vsub(sj.c, c);
            let (ca, cb) = (dot(pc, self.u), dot(pc, self.v));
            let ext = sj.rmax * (1.0 + PEN) + self.cell;
            let cx0 = (((ca - ext + self.r) / self.cell).floor() as i32).clamp(0, LM_N as i32);
            let cx1 = (((ca + ext + self.r) / self.cell).ceil() as i32).clamp(0, LM_N as i32);
            let cy0 = (((cb - ext + self.r) / self.cell).floor() as i32).clamp(0, LM_N as i32);
            let cy1 = (((cb + ext + self.r) / self.cell).ceil() as i32).clamp(0, LM_N as i32);
            for gy in cy0..cy1 {
                let b_ = -self.r + (gy as f32 + 0.5) * self.cell;
                for gx in cx0..cx1 {
                    let a_ = -self.r + (gx as f32 + 0.5) * self.cell;
                    let lo = super::vadd(base, super::vadd(super::vmul(au, a_), super::vmul(av, b_)));
                    let bb = dot(lo, ld);
                    let cc = dot(lo, lo);
                    let e = cc - bb * bb / la;
                    if e >= (1.0 + PEN) * (1.0 + PEN) {
                        continue;
                    }
                    let occ = smoothstep(1.0 + PEN, 1.0 - PEN, e.sqrt());
                    let t = if e < 1.0 { (-bb + (bb * bb - la * (cc - 1.0)).max(0.0).sqrt()) / la } else { -bb / la };
                    let i = gy as usize * LM_N + gx as usize;
                    if occ > self.occ[0][i] {
                        self.occ[0][i] = occ;
                    }
                    if t > self.depth[i] {
                        self.depth[i] = t;
                    }
                }
            }
        }
        for k in 1..3 {
            let n = LM_N >> k;
            let (lo, hi) = self.occ.split_at_mut(k);
            let src = &lo[k - 1];
            let dst = &mut hi[0];
            for y in 0..n {
                for x in 0..n {
                    let i = 2 * y * 2 * n + 2 * x;
                    dst[y * n + x] = 0.25 * (src[i] + src[i + 1] + src[i + 2 * n] + src[i + 2 * n + 1]);
                }
            }
        }
    }
}
