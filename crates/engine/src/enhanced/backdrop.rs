//! Backdrop upscaling (cached per view, scale and scaler) and the per-view key light.
//!
//! Every scaler outputs, per output pixel, an RGBA colour and the index of the *source* pixel of
//! the original 320×200 picture that pixel stands for. The upscaled depth is the depth of that
//! source pixel, so character occlusion follows the edges the scaler drew:
//! * 0 nearest — source = the covering pixel;
//! * 1 Scale2x / Scale3x (EPX / AdvMAME, on palette indices; 4× = Scale2x twice) — source = the
//!   neighbour the rule copied;
//! * 2 xBR-style — per corner of each source pixel the xBR level-2 edge rules (YUV distance,
//!   diagonal / shallow / steep edges) pick a neighbour colour; output pixels beyond the edge
//!   line blend towards it with analytic anti-aliasing; source = the neighbour once the blend
//!   passes one half;
//! * 3 bilinear — source = the one of the four bilinear taps closest in colour to the result
//!   (depth edges sit at the colour midpoint).
use super::{norm, Inputs};
use crate::math::V3;
use crate::{HEIGHT, PIXELS, WIDTH};

/// Far / empty depth.
pub const FAR: f32 = 32767.0;

/// Key light of a view (camera space). Heuristic, deterministic, documented in [`LightRig::of`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightRig {
    /// Unit vector towards the light, camera space (x right, y down, z forward).
    pub l: V3,
    /// Camera-space world "up" (−y world).
    pub up: V3,
    pub indoor: bool,
    /// Ambient level (0..1 of full lightness).
    pub amb: f32,
    /// Lambert wrap (0 = hard terminator).
    pub wrap: f32,
    /// How much a full shadow darkens the backdrop (0..1).
    pub shadow: f32,
    /// Penumbra growth per world unit of occluder distance (fraction of radius).
    pub penumbra: f32,
}

impl LightRig {
    /// Outdoor views (more than 1.5 % of the backdrop is sky / far depth, or the median depth
    /// is beyond 9000 units) get one consistent world-space sun: direction towards the sun
    /// (0.62, −0.64, −0.45) normalised, in world space (y down: ~40° above the horizon).
    /// Transformed into camera space it is clamped so it always comes from above
    /// (−0.80 ≤ y ≤ −0.45: neither flat nor straight overhead, so shadows stay readable) and
    /// from the camera's side (z ≤ −0.20): a fixed sun would back-light characters in half the
    /// views, which reads badly with the pre-rendered backdrops. Indoor views use a softer, frontal key light from the
    /// upper left in camera space (−0.42, −0.55, −0.72) — the direction the original SHADEMAP is
    /// lit from — with wrapped diffuse, more ambient and lighter, softer shadows.
    pub fn of(view: &crate::camera::View, depth: Option<&[f32]>) -> LightRig {
        let up = norm(view.m_dir([0.0, -1.0, 0.0]));
        let indoor = match depth {
            None => true,
            Some(d) => {
                let far = d.iter().filter(|&&z| !(1.0..30000.0).contains(&z)).count();
                let mut hist = [0u32; 64];
                for &z in d {
                    hist[((z.clamp(0.0, 32767.0) as usize) >> 9).min(63)] += 1;
                }
                let mut acc = 0;
                let mut median = 0;
                for (k, &c) in hist.iter().enumerate() {
                    acc += c;
                    if acc as usize >= d.len() / 2 {
                        median = k << 9;
                        break;
                    }
                }
                !(far * 1000 > d.len() * 15 || median > 9000)
            }
        };
        if indoor {
            LightRig { l: norm([-0.42, -0.55, -0.72]), up, indoor, amb: 0.40, wrap: 0.35, shadow: 0.38, penumbra: 0.10 }
        } else {
            let mut l = view.m_dir(norm([0.62, -0.64, -0.45]));
            l[1] = l[1].clamp(-0.80, -0.45);
            l[2] = l[2].min(-0.20);
            LightRig { l: norm(l), up, indoor, amb: 0.30, wrap: 0.05, shadow: 0.50, penumbra: 0.05 }
        }
    }
}

impl crate::camera::View {
    /// World direction → camera space (rotation only).
    pub(crate) fn m_dir(&self, v: V3) -> V3 {
        crate::math::xf(&self.m, v)
    }
}

#[derive(Default)]
pub struct BackdropCache {
    key: Option<(usize, usize, u8, bool)>,
    gen: usize,
    pub s: usize,
    pub w: usize,
    pub h: usize,
    /// Upscaled colour.
    pub rgb: Vec<u32>,
    /// Source original pixel per output pixel.
    pub src: Vec<u16>,
    /// Upscaled depth (camera z, [`FAR`] = empty).
    pub depth: Vec<f32>,
    /// Original-resolution depth and palette indices.
    pub odepth: Vec<f32>,
    pub oindex: Vec<u8>,
    pub light: Option<LightRig>,
    /// Per original pixel: camera-space position and normal of the backdrop surface
    /// (`ok` = false where the depth is empty / invalid). Built on first use per view.
    pub opos: Vec<V3>,
    pub onrm: Vec<V3>,
    pub ook: Vec<bool>,
    geo_key: Option<(usize, u32)>,
}

impl BackdropCache {
    /// Make sure [`Self::opos`] / [`Self::onrm`] are built for focal `f` (cheap if cached).
    pub fn ensure_geometry(&mut self, f: f32) {
        let key = (self.gen, f.to_bits());
        if self.geo_key == Some(key) {
            return;
        }
        self.geo_key = Some(key);
        let k = f / 4.0;
        let ky = k * 7.0 / 8.0;
        self.opos.clear();
        self.ook.clear();
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let z = self.odepth[y * WIDTH + x];
                let ok = (16.0..30000.0).contains(&z);
                self.ook.push(ok);
                self.opos.push([(x as f32 + 0.5 - 160.0) * z / k, (y as f32 + 0.5 - 100.0) * z / ky, z]);
            }
        }
        self.onrm.clear();
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let i = y * WIDTH + x;
                let p = self.opos[i];
                let get = |xx: isize, yy: isize| -> Option<V3> {
                    if xx < 0 || yy < 0 || xx >= WIDTH as isize || yy >= HEIGHT as isize {
                        return None;
                    }
                    let j = yy as usize * WIDTH + xx as usize;
                    self.ook[j].then_some(self.opos[j])
                };
                let pick = |a: Option<V3>, b: Option<V3>| -> Option<V3> {
                    match (a, b) {
                        (Some(a), Some(b)) => Some(if (a[2] - p[2]).abs() <= (b[2] - p[2]).abs() { super::vsub(a, p) } else { super::vsub(p, b) }),
                        (Some(a), None) => Some(super::vsub(a, p)),
                        (None, Some(b)) => Some(super::vsub(p, b)),
                        _ => None,
                    }
                };
                let (xi, yi) = (x as isize, y as isize);
                let n = match (pick(get(xi + 1, yi), get(xi - 1, yi)), pick(get(xi, yi + 1), get(xi, yi - 1))) {
                    (Some(tx), Some(ty)) => {
                        let mut n = norm(super::cross(ty, tx));
                        if super::dot(n, p) > 0.0 {
                            n = super::vmul(n, -1.0);
                        }
                        n
                    }
                    _ => norm(super::vmul(p, -1.0)),
                };
                self.onrm.push(n);
            }
        }
    }

    pub fn cam_key(&self) -> usize {
        self.key.map_or(usize::MAX, |k| k.0)
    }
    pub fn generation(&self) -> usize {
        self.gen
    }
    pub fn rig(&self) -> LightRig {
        self.light.expect("light rig")
    }

    /// Bring the cache up to date; true if it was rebuilt.
    pub fn update(&mut self, inp: &Inputs, s: usize, scaler: u8) -> bool {
        let has = inp.backdrop.is_some_and(|b| b.colour.len() == PIXELS && b.depth.len() == PIXELS);
        let cam = if has { inp.backdrop.map_or(0, |b| b.cam) } else { usize::MAX - 1 };
        let key = (cam, s, if s == 1 { 0 } else { scaler }, has);
        if self.key == Some(key) {
            return false;
        }
        self.key = Some(key);
        self.gen += 1;
        self.s = s;
        self.w = WIDTH * s;
        self.h = HEIGHT * s;
        self.odepth.clear();
        self.oindex.clear();
        match inp.backdrop.filter(|_| has) {
            Some(b) => {
                self.oindex.extend_from_slice(b.colour);
                // depth words are signed 16-bit after the ×4, as the original stores them
                self.odepth.extend(b.depth.iter().map(|&d| {
                    let v = d as i16 as f32;
                    if v < 0.0 {
                        -1.0
                    } else {
                        v
                    }
                }));
                self.light = Some(LightRig::of(inp.view, Some(&self.odepth)));
            }
            None => {
                self.oindex.resize(PIXELS, 0);
                self.odepth.resize(PIXELS, FAR);
                self.light = Some(LightRig::of(inp.view, None));
            }
        }
        let n = self.w * self.h;
        self.rgb.clear();
        self.rgb.resize(n, 0);
        self.src.clear();
        self.src.resize(n, 0);
        let pal = inp.pal32;
        match (s, key.2) {
            (1, _) | (_, 0) => nearest(&mut self.src, s),
            (_, 1) => epx(&mut self.src, &self.oindex, s),
            _ => {}
        }
        match (s, key.2) {
            (1, _) | (_, 0) | (_, 1) => {
                for (o, &sp) in self.rgb.iter_mut().zip(self.src.iter()) {
                    *o = pal[self.oindex[sp as usize] as usize];
                }
            }
            (_, 2) => xbr(&mut self.rgb, &mut self.src, &self.oindex, pal, s),
            _ => bilinear(&mut self.rgb, &mut self.src, &self.oindex, pal, s),
        }
        self.depth.clear();
        self.depth.extend(self.src.iter().map(|&sp| self.odepth[sp as usize]));
        true
    }
}

fn nearest(src: &mut [u16], s: usize) {
    let w = WIDTH * s;
    for (o, v) in src.iter_mut().enumerate() {
        let (x, y) = (o % w / s, o / w / s);
        *v = (y * WIDTH + x) as u16;
    }
}

/// Scale2x on a source-index image of size w×h (comparing palette indices).
fn scale2x(inp: &[u16], w: usize, h: usize, col: &[u8]) -> Vec<u16> {
    let mut out = vec![0u16; w * h * 4];
    let c = |x: isize, y: isize| -> u16 {
        let x = x.clamp(0, w as isize - 1) as usize;
        let y = y.clamp(0, h as isize - 1) as usize;
        inp[y * w + x]
    };
    for y in 0..h as isize {
        for x in 0..w as isize {
            let e = c(x, y);
            let (b, d, f, hh) = (c(x, y - 1), c(x - 1, y), c(x + 1, y), c(x, y + 1));
            let k = |p: u16| col[p as usize];
            let (e0, e1, e2, e3) = if k(b) != k(hh) && k(d) != k(f) {
                (
                    if k(d) == k(b) { d } else { e },
                    if k(b) == k(f) { f } else { e },
                    if k(d) == k(hh) { d } else { e },
                    if k(hh) == k(f) { f } else { e },
                )
            } else {
                (e, e, e, e)
            };
            let (ox, oy, ow) = (2 * x as usize, 2 * y as usize, 2 * w);
            out[oy * ow + ox] = e0;
            out[oy * ow + ox + 1] = e1;
            out[(oy + 1) * ow + ox] = e2;
            out[(oy + 1) * ow + ox + 1] = e3;
        }
    }
    out
}

/// Scale3x (AdvMAME3x) on a source-index image.
fn scale3x(inp: &[u16], w: usize, h: usize, col: &[u8]) -> Vec<u16> {
    let mut out = vec![0u16; w * h * 9];
    let c = |x: isize, y: isize| -> u16 {
        let x = x.clamp(0, w as isize - 1) as usize;
        let y = y.clamp(0, h as isize - 1) as usize;
        inp[y * w + x]
    };
    for y in 0..h as isize {
        for x in 0..w as isize {
            let (a, b, cc) = (c(x - 1, y - 1), c(x, y - 1), c(x + 1, y - 1));
            let (d, e, f) = (c(x - 1, y), c(x, y), c(x + 1, y));
            let (g, hh, i) = (c(x - 1, y + 1), c(x, y + 1), c(x + 1, y + 1));
            let k = |p: u16| col[p as usize];
            let mut o = [e; 9];
            if k(b) != k(hh) && k(d) != k(f) {
                let (kb, kd, kf, kh, ke) = (k(b), k(d), k(f), k(hh), k(e));
                o[0] = if kd == kb { d } else { e };
                o[1] = if (kd == kb && ke != k(cc)) || (kb == kf && ke != k(a)) { b } else { e };
                o[2] = if kb == kf { f } else { e };
                o[3] = if (kd == kb && ke != k(g)) || (kd == kh && ke != k(a)) { d } else { e };
                o[5] = if (kb == kf && ke != k(i)) || (kh == kf && ke != k(cc)) { f } else { e };
                o[6] = if kd == kh { d } else { e };
                o[7] = if (kd == kh && ke != k(i)) || (kh == kf && ke != k(g)) { hh } else { e };
                o[8] = if kh == kf { f } else { e };
            }
            let ow = 3 * w;
            for (j, &v) in o.iter().enumerate() {
                out[(3 * y as usize + j / 3) * ow + 3 * x as usize + j % 3] = v;
            }
        }
    }
    out
}

fn epx(src: &mut [u16], col: &[u8], s: usize) {
    let id: Vec<u16> = (0..PIXELS as u16).collect();
    let r = match s {
        2 => scale2x(&id, WIDTH, HEIGHT, col),
        3 => scale3x(&id, WIDTH, HEIGHT, col),
        _ => {
            let a = scale2x(&id, WIDTH, HEIGHT, col);
            scale2x(&a, WIDTH * 2, HEIGHT * 2, col)
        }
    };
    src.copy_from_slice(&r);
}

#[inline]
fn rgb_of(c: u32) -> [f32; 3] {
    [(c & 0xff) as f32, ((c >> 8) & 0xff) as f32, ((c >> 16) & 0xff) as f32]
}
#[inline]
fn pack(c: [f32; 3]) -> u32 {
    let q = |v: f32| (v + 0.5).clamp(0.0, 255.0) as u32;
    0xff00_0000 | q(c[2]) << 16 | q(c[1]) << 8 | q(c[0])
}

/// YUV-weighted colour distance (xBR's metric).
fn yuv_table(pal: &[u32; 256]) -> Vec<[f32; 3]> {
    pal.iter()
        .map(|&c| {
            let [r, g, b] = rgb_of(c);
            [0.299 * r + 0.587 * g + 0.114 * b, -0.169 * r - 0.331 * g + 0.5 * b, 0.5 * r - 0.419 * g - 0.081 * b]
        })
        .collect()
}

fn xbr(rgb: &mut [u32], src: &mut [u16], col: &[u8], pal: &[u32; 256], s: usize) {
    let yuv = yuv_table(pal);
    let df = |a: usize, b: usize| -> f32 {
        let (p, q) = (yuv[col[a] as usize], yuv[col[b] as usize]);
        48.0 * (p[0] - q[0]).abs() + 7.0 * (p[1] - q[1]).abs() + 6.0 * (p[2] - q[2]).abs()
    };
    let at = |x: isize, y: isize| -> usize { y.clamp(0, HEIGHT as isize - 1) as usize * WIDTH + x.clamp(0, WIDTH as isize - 1) as usize };
    // per source pixel and corner (0 BR, 1 BL, 2 TL, 3 TR): (neighbour source, line mask)
    let mut corner = vec![(0u16, 0u8); PIXELS * 4];
    for y in 0..HEIGHT as isize {
        for x in 0..WIDTH as isize {
            let ep = at(x, y);
            for k in 0..4 {
                let (mx, my) = match k {
                    0 => (1, 1),
                    1 => (-1, 1),
                    2 => (-1, -1),
                    _ => (1, -1),
                };
                let p = |dx: isize, dy: isize| at(x + dx * mx, y + dy * my);
                let (b, cc, d, e, f, g, h, i) = (p(0, -1), p(1, -1), p(-1, 0), ep, p(1, 0), p(-1, 1), p(0, 1), p(1, 1));
                let (f4, i4, h5, i5) = (p(2, 0), p(2, 1), p(0, 2), p(1, 2));
                let eq = |a: usize, b: usize| col[a] == col[b];
                if eq(e, f) || eq(e, h) {
                    continue;
                }
                let restrict = (!eq(f, b) && !eq(h, d)) || (eq(e, i) && !eq(f, i4) && !eq(h, i5)) || eq(e, g) || eq(e, cc);
                if !restrict {
                    continue;
                }
                let we = df(e, cc) + df(e, g) + df(i, f4) + df(i, h5) + 4.0 * df(h, f);
                let wi = df(h, d) + df(h, i5) + df(f, i4) + df(f, b) + 4.0 * df(e, i);
                if we >= wi {
                    continue;
                }
                let px = if df(e, f) <= df(e, h) { f } else { h };
                let mut mask = 1u8;
                let (fg, hc) = (df(f, g), df(h, cc));
                if 2.0 * fg <= hc && !eq(e, g) && !eq(d, g) {
                    mask |= 2;
                }
                if 2.0 * hc <= fg && !eq(e, cc) && !eq(b, cc) {
                    mask |= 4;
                }
                corner[ep * 4 + k] = (px as u16, mask);
            }
        }
    }
    let w = WIDTH * s;
    let sf = s as f32;
    for oy in 0..HEIGHT * s {
        for ox in 0..w {
            let (x, y) = (ox / s, oy / s);
            let ep = y * WIDTH + x;
            // position inside the source pixel, 0..1
            let fx = ((ox % s) as f32 + 0.5) / sf;
            let fy = ((oy % s) as f32 + 0.5) / sf;
            let (k, ux, uy) = match (fx >= 0.5, fy >= 0.5) {
                (true, true) => (0, fx, fy),
                (false, true) => (1, 1.0 - fx, fy),
                (false, false) => (2, 1.0 - fx, 1.0 - fy),
                (true, false) => (3, fx, 1.0 - fy),
            };
            let (np, mask) = corner[ep * 4 + k];
            let o = oy * w + ox;
            let base = pal[col[ep] as usize];
            if mask == 0 {
                rgb[o] = base;
                src[o] = ep as u16;
                continue;
            }
            // edge lines (corner at (1,1)): diagonal x+y = 1.5, shallow x+2y = 2, steep 2x+y = 2
            let line = |a: f32, b: f32, c: f32| ((a * ux + b * uy - c) / (a * a + b * b).sqrt() * sf + 0.5).clamp(0.0, 1.0);
            let mut alpha = line(1.0, 1.0, 1.5);
            if mask & 2 != 0 {
                alpha = alpha.max(line(1.0, 2.0, 2.0));
            }
            if mask & 4 != 0 {
                alpha = alpha.max(line(2.0, 1.0, 2.0));
            }
            let (a, b) = (rgb_of(base), rgb_of(pal[col[np as usize] as usize]));
            rgb[o] = pack([a[0] + (b[0] - a[0]) * alpha, a[1] + (b[1] - a[1]) * alpha, a[2] + (b[2] - a[2]) * alpha]);
            src[o] = if alpha > 0.5 { np } else { ep as u16 };
        }
    }
}

fn bilinear(rgb: &mut [u32], src: &mut [u16], col: &[u8], pal: &[u32; 256], s: usize) {
    let w = WIDTH * s;
    let sf = s as f32;
    for oy in 0..HEIGHT * s {
        let fy = ((oy as f32 + 0.5) / sf - 0.5).max(0.0);
        let y0 = (fy as usize).min(HEIGHT - 1);
        let y1 = (y0 + 1).min(HEIGHT - 1);
        let ty = fy - y0 as f32;
        for ox in 0..w {
            let fx = ((ox as f32 + 0.5) / sf - 0.5).max(0.0);
            let x0 = (fx as usize).min(WIDTH - 1);
            let x1 = (x0 + 1).min(WIDTH - 1);
            let tx = fx - x0 as f32;
            let taps = [(y0 * WIDTH + x0, (1.0 - tx) * (1.0 - ty)), (y0 * WIDTH + x1, tx * (1.0 - ty)), (y1 * WIDTH + x0, (1.0 - tx) * ty), (y1 * WIDTH + x1, tx * ty)];
            let mut c = [0.0f32; 3];
            for &(p, wt) in &taps {
                let v = rgb_of(pal[col[p] as usize]);
                c[0] += v[0] * wt;
                c[1] += v[1] * wt;
                c[2] += v[2] * wt;
            }
            let mut best = (f32::MAX, taps[0].0);
            for &(p, wt) in &taps {
                let v = rgb_of(pal[col[p] as usize]);
                let d = (v[0] - c[0]).powi(2) + (v[1] - c[1]).powi(2) + (v[2] - c[2]).powi(2) - wt * 0.01;
                if d < best.0 {
                    best = (d, p);
                }
            }
            let o = oy * w + ox;
            rgb[o] = pack(c);
            src[o] = best.1 as u16;
        }
    }
}
