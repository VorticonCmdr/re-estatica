//! Per-pixel shading of the visible surfaces and the final resolve.
//!
//! Lightness is on the original's SHADEMAP scale (0..88 inside the disc; the part colour then
//! maps it through MAPPAL: `t = s/2 + 63 − bias`, palette index `ramp·32 + t/4`).
//! * RealLighting off: the SHADEMAP is sampled bilinearly at the pixel's position in the part's
//!   screen ellipse (the same (u, v) the original steps through, at sub-pixel precision). The
//!   table is extended outside the unit disc with the value at the rim, so silhouettes from the
//!   analytic/perspective outline never sample the "outside" marker.
//! * RealLighting on: `s = 88·(ambient·AO·hemisphere + (1 − ambient)·diffuse·shadow)` plus a
//!   restrained Blinn specular and a subtle rim term, from the analytic normal and the view's
//!   [`LightRig`](super::backdrop::LightRig), capped at 112 (a few steps above the brightest
//!   original shade) so every part stays on its own ramp.
//! * SmoothShading: 0 = palette index exactly like MAPPAL (floor), 1 = 4×4 ordered dither between
//!   adjacent ramp entries, 2 = continuous interpolation between ramp entries (true colour).
//!   Index position `q = t/4`; entry `i` represents `q ∈ [i, i+1)`, so the continuous colour at
//!   `q` interpolates entries `⌊q − ½⌋` and `⌊q − ½⌋ + 1`. Below the ramp (t < 0) the original
//!   uses palette index 0; the continuous ramp fades to it.
//! * SoftBlend: for each nearby part `j` of the same actor (precomputed list), the first-order
//!   distance from the shaded point to `j`'s surface, `d = (|l| − 1)/|∇|l||`, gives a polynomial
//!   smooth-min weight `h = clamp(½ + ½·d/k)`; normal and lightness are mixed with that weight
//!   (k = 0.25 or 0.55 × the smaller geometric radius); colours are not mixed across different
//!   part colours (see `COLOUR_BAND`). Silhouettes are unchanged, so the blend cannot pop.
//! * AmbientOcclusion: analytic sphere-to-point occlusion `max(0, n·D/|D|)·(r/|D|)²` from nearby
//!   parts of the same actor (sphere of the part's geometric-mean radius).
//! * Shadows 2: soft shadows from the parts listed for this part (any actor) along the light:
//!   closest approach of the shadow ray in each occluder's unit-sphere space, with a penumbra
//!   that widens with the distance to the occluder.
use super::backdrop::BackdropCache;
use super::raster::{GBuf, Kind, Surf, Surfaces};
use super::shadow::Receivers;
use super::{clamp01, dot, mtv, mv, norm, smoothstep, vadd, vmul, vsub, Cfg, Inputs};
use crate::assets::{ShadeMap, COLOUR_RAMP};
use crate::math::V3;

const LUT_STEPS: usize = 8;
const LUT_LEN: usize = 34 * LUT_STEPS;

pub struct Tables {
    /// SHADEMAP lightness, extended outside the disc (row = screen x, column = screen y).
    pub shade: Vec<f32>,
    pub pal: [u32; 256],
    pub rgb: Vec<[f32; 3]>,
    /// Continuous ramp colours: `lut[ramp][k]` at `q = k/8 − 1`.
    pub lut: Vec<[[f32; 3]; LUT_LEN]>,
    /// The same packed as RGBA.
    pub lut32: Vec<[u32; LUT_LEN]>,
    /// SHADEMAP resampled bilinearly at 256×256 (lightness × 256): one load per lookup.
    pub shade256: Vec<u16>,
    /// MAPPAL as packed colours: `map32[colour][s]` for integer lightness s (SmoothShading 0).
    pub map32: Vec<[u32; 128]>,
}

impl Tables {
    pub fn new(sm: &ShadeMap, pal: &[u32; 256]) -> Tables {
        let mut shade = vec![0.0f32; 16384];
        let inside = |r: i32, c: i32| -> Option<u8> {
            if !(0..128).contains(&r) || !(0..128).contains(&c) {
                return None;
            }
            let v = sm.shade[(r * 128 + c) as usize];
            (v & 0x80 == 0).then_some(v)
        };
        for r in 0..128i32 {
            for c in 0..128i32 {
                shade[(r * 128 + c) as usize] = match inside(r, c) {
                    Some(v) => v as f32,
                    None => {
                        // walk towards the centre until inside the disc
                        let (dr, dc) = (r as f32 - 63.5, c as f32 - 63.5);
                        let l = (dr * dr + dc * dc).sqrt().max(1e-3);
                        let mut rad = l.min(64.0);
                        let mut v = 0.0;
                        while rad > 0.0 {
                            let rr = (63.5 + dr / l * rad).round() as i32;
                            let cc = (63.5 + dc / l * rad).round() as i32;
                            if let Some(x) = inside(rr, cc) {
                                v = x as f32;
                                break;
                            }
                            rad -= 0.5;
                        }
                        v
                    }
                };
            }
        }
        let rgb: Vec<[f32; 3]> = pal.iter().map(|&c| [(c & 0xff) as f32, ((c >> 8) & 0xff) as f32, ((c >> 16) & 0xff) as f32]).collect();
        let mut lut = vec![[[0.0f32; 3]; LUT_LEN]; 8];
        for (ramp, l) in lut.iter_mut().enumerate() {
            let entry = |i: i32| -> [f32; 3] {
                if i < 0 {
                    rgb[0]
                } else {
                    rgb[ramp * 32 + i.min(31) as usize]
                }
            };
            for (k, v) in l.iter_mut().enumerate() {
                let q = k as f32 / LUT_STEPS as f32 - 1.0;
                let p = q - 0.5;
                let i0 = p.floor();
                let f = p - i0;
                let (a, b) = (entry(i0 as i32), entry(i0 as i32 + 1));
                *v = [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f];
            }
        }
        let lut32 = lut.iter().map(|l| {
            let mut o = [0u32; LUT_LEN];
            for (d, c) in o.iter_mut().zip(l.iter()) {
                *d = pack(*c);
            }
            o
        }).collect();
        let map32 = (0..16)
            .map(|c| {
                let (ramp, bias) = COLOUR_RAMP[c];
                let mut o = [0u32; 128];
                for (si, v) in o.iter_mut().enumerate() {
                    let tt = si as i32 / 2 + 63 - bias;
                    *v = pal[if (0..=127).contains(&tt) { ramp as usize * 32 + (tt >> 2) as usize } else { 0 }];
                }
                o
            })
            .collect();
        let bil = |u: f32, v: f32| -> f32 {
            let r = ((u + 1.0) * 64.0 - 0.5).clamp(0.0, 126.999);
            let c = ((v + 1.0) * 64.0 - 0.5).clamp(0.0, 126.999);
            let (r0, c0) = (r as usize, c as usize);
            let (fr, fc) = (r - r0 as f32, c - c0 as f32);
            let i = r0 * 128 + c0;
            let a = shade[i] + (shade[i + 1] - shade[i]) * fc;
            let b = shade[i + 128] + (shade[i + 129] - shade[i + 128]) * fc;
            a + (b - a) * fr
        };
        let mut shade256 = vec![0u16; 65536];
        for r in 0..256 {
            for c in 0..256 {
                let (u, v) = ((r as f32 + 0.5) / 128.0 - 1.0, (c as f32 + 0.5) / 128.0 - 1.0);
                shade256[r * 256 + c] = (bil(u, v) * 256.0).round().clamp(0.0, 65535.0) as u16;
            }
        }
        Tables { shade, pal: *pal, rgb, lut, lut32, map32, shade256 }
    }

    #[inline]
    pub fn shade_at_index(&self, i: usize) -> f32 {
        self.shade[i.min(16383)]
    }

    /// SHADEMAP lightness at disc coordinates (u, v) ∈ [−1, 1] (bilinear, via the 256² table).
    #[inline(always)]
    pub fn shade_uv(&self, u: f32, v: f32) -> f32 {
        let r = (((u + 1.0) * 128.0) as i32).clamp(0, 255) as usize;
        let c = (((v + 1.0) * 128.0) as i32).clamp(0, 255) as usize;
        self.shade256[(r << 8) | c] as f32 * (1.0 / 256.0)
    }
}

#[inline(always)]
fn shade_of(t: &Tables, sf: &Surf, ox: f32, oy: f32) -> f32 {
    let u = (ox - sf.sx) * sf.irx;
    let v = (oy - sf.sy - sf.sh * u) * sf.iry;
    let r2 = u * u + v * v;
    let (u, v) = if r2 > 0.998 {
        let k = (0.998 / r2).sqrt();
        (u * k, v * k)
    } else {
        (u, v)
    };
    t.shade_uv(u, v)
}

const BAYER: [f32; 16] = [0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0];

/// Colour of part colour `colour` at lightness `s` (+ lighten amount 0..1) for output pixel
/// (x, y) (dither position).
#[inline]
pub fn ramp_rgb(t: &Tables, inp: &Inputs, cfg: &Cfg, colour: u8, s: f32, lit: f32, x: usize, y: usize) -> [f32; 3] {
    let (ramp, bias) = COLOUR_RAMP[colour as usize & 15];
    match cfg.smooth {
        0 => {
            let si = s.clamp(0.0, 127.0) as i32;
            let tt = si / 2 + 63 - bias;
            let mut idx = if (0..=127).contains(&tt) { ramp as usize * 32 + (tt >> 2) as usize } else { 0 };
            if lit >= 0.5 {
                idx = inp.light[idx] as usize;
            }
            t.rgb[idx]
        }
        1 => {
            let q = (s / 2.0 + 63.0 - bias as f32) / 4.0 + 2.0 * lit;
            let th = (BAYER[(y & 3) * 4 + (x & 3)] + 0.5) / 16.0;
            let i = (q - 0.5 + th).floor() as i32;
            let idx = if i < 0 || q < 0.0 { 0 } else { ramp as usize * 32 + i.min(31) as usize };
            t.rgb[idx]
        }
        _ => {
            let q = (s / 2.0 + 63.0 - bias as f32) / 4.0 + 2.0 * lit;
            let k = ((q + 1.0) * LUT_STEPS as f32).clamp(0.0, (LUT_LEN - 1) as f32) as usize;
            t.lut[ramp as usize][k]
        }
    }
}

/// [`ramp_rgb`] without lighten, packed (palette entry or packed continuous ramp).
#[inline(always)]
fn ramp_u32(t: &Tables, cfg: &Cfg, colour: u8, s: f32, x: usize, y: usize) -> u32 {
    let (ramp, bias) = COLOUR_RAMP[colour as usize & 15];
    match cfg.smooth {
        0 => t.map32[colour as usize & 15][s.clamp(0.0, 127.0) as usize],
        1 => {
            let q = (s / 2.0 + 63.0 - bias as f32) / 4.0;
            let th = (BAYER[(y & 3) * 4 + (x & 3)] + 0.5) / 16.0;
            let i = (q - 0.5 + th).floor() as i32;
            t.pal[if i < 0 || q < 0.0 { 0 } else { ramp as usize * 32 + i.min(31) as usize }]
        }
        _ => {
            let q = (s / 2.0 + 63.0 - bias as f32) / 4.0;
            let k = ((q + 1.0) * LUT_STEPS as f32).clamp(0.0, (LUT_LEN - 1) as f32) as usize;
            t.lut32[ramp as usize][k]
        }
    }
}

#[inline]
fn pack(c: [f32; 3]) -> u32 {
    let q = |v: f32| (v + 0.5).clamp(0.0, 255.0) as u32;
    0xff00_0000 | q(c[2]) << 16 | q(c[1]) << 8 | q(c[0])
}
#[inline]
fn unpack(c: u32) -> [f32; 3] {
    [(c & 0xff) as f32, ((c >> 8) & 0xff) as f32, ((c >> 16) & 0xff) as f32]
}
#[inline]
fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// Soft shadow factor (0 = lit, 1 = fully shadowed) at camera-space point `p` from the
/// ellipsoids `occ` along the light `l`.
#[inline]
pub fn soft_shadow(surfs: &Surfaces, occ: &[u16], p: V3, l: V3, penumbra: f32) -> f32 {
    let mut sh = 0.0f32;
    for &j in occ {
        let sj = &surfs.v[j as usize];
        let o = mv(&sj.ai, vsub(p, sj.c));
        let dd = mv(&sj.ai, l);
        let d2 = dot(dd, dd);
        let tt = -dot(o, dd) / d2;
        if tt <= 0.0 {
            continue;
        }
        let q = vadd(o, vmul(dd, tt));
        let cl = dot(q, q).sqrt();
        // tt is in world units along the unit light vector; penumbra relative to the radius
        let pen = 0.12 + penumbra * tt / sj.rgeo.max(1.0);
        let occ = smoothstep(1.0 + pen, 1.0 - pen, cl);
        if occ > sh {
            sh = occ;
            if sh >= 0.999 {
                break;
            }
        }
    }
    sh
}

/// SoftBlend colour mixing between parts of different colours: band width relative to the
/// blend width, and the largest mix weight (0 band = no colour mixing across colours). Off:
/// any mixing band (0.3 and even 0.12 were tried) left a tinted fringe where a red shirt meets a
/// purple cape; normal and lightness still blend across colours, so creases stay soft.
const COLOUR_BAND: f32 = 0.0;
const COLOUR_MAX: f32 = 0.5;

/// Slowly varying shading terms of one surface at one pixel (AO, shadow, soft blend).
#[derive(Clone, Copy, Debug)]
pub struct Term {
    pub id: u16,
    pub stamp: u32,
    pub ao: f32,
    pub sh: f32,
    /// Blended normal minus the surface's own normal.
    pub dn: V3,
    /// Blended SHADEMAP lightness minus the own lightness (RealLighting off).
    pub ds: f32,
    /// Dominant other part colour of the blend (255 = none) and its weight.
    pub mixc: u8,
    pub mixw: f32,
}

impl Default for Term {
    fn default() -> Term {
        Term { id: 0, stamp: 0, ao: 1.0, sh: 0.0, dn: [0.0; 3], ds: 0.0, mixc: 255, mixw: 0.0 }
    }
}

impl Term {
    fn lerp(a: &Term, b: &Term, t: f32) -> Term {
        let l = |x: f32, y: f32| x + (y - x) * t;
        let mw = |q: &Term| if q.mixc == 255 { 0.0 } else { q.mixw };
        Term {
            id: a.id,
            stamp: a.stamp,
            ao: l(a.ao, b.ao),
            sh: l(a.sh, b.sh),
            dn: [l(a.dn[0], b.dn[0]), l(a.dn[1], b.dn[1]), l(a.dn[2], b.dn[2])],
            ds: l(a.ds, b.ds),
            mixc: if mw(a) >= mw(b) { a.mixc } else { b.mixc },
            mixw: l(mw(a), mw(b)),
        }
    }
}


/// Camera-space hit point and own normal of ellipsoid `sf` at output pixel (x, y); `z` is the
/// stored fragment depth (exact hit along the pixel's ray), or None to intersect again.
#[inline]
fn geometry(sf: &Surf, fx: f32, fy: f32, z: Option<f32>) -> (V3, V3) {
    let lo = vadd(sf.lo0, vadd(vmul(sf.lox, fx), vmul(sf.loy, fy)));
    let ld = vadd(sf.ld0, vadd(vmul(sf.ldx, fx), vmul(sf.ldy, fy)));
    let o = vadd(sf.o0, vadd(vmul(sf.odx, fx), vmul(sf.ody, fy)));
    let d = vadd(sf.d0, vadd(vmul(sf.ddx, fx), vmul(sf.ddy, fy)));
    // d.z = 1 in both ray models, so t = z − o.z
    let t = match z {
        Some(z) if z > 1.0 => z - o[2],
        _ => {
            let a = dot(ld, ld);
            let b = dot(lo, ld);
            let cc = dot(lo, lo);
            let disc = b * b - a * (cc - 1.0);
            if disc > 0.0 {
                (-b - disc.sqrt()) / a
            } else {
                -b / a
            }
        }
    };
    let hl = vadd(lo, vmul(ld, t));
    let p = vadd(o, vmul(d, t));
    (p, norm(mtv(&sf.ai, hl)))
}

/// The slowly varying terms at camera-space point `p` with own normal `n0`.
#[allow(clippy::too_many_arguments)]
fn terms(surfs: &Surfaces, recv: &Receivers, t: &Tables, cfg: &Cfg, id: u16, p: V3, n0: V3, fx: f32, fy: f32) -> Term {
    let sf = &surfs.v[id as usize];
    let rig = surfs.rig();
    let mut out = Term { id, ..Term::default() };
    let [l0, l1, l2, _] = sf.lists.map(|v| v as usize);
    let mut nrm = n0;
    if cfg.blend > 0 {
        let bk = if cfg.blend >= 2 { 0.55 } else { 0.25 };
        // sequential smooth-min mixing: own weight, plus up to 4 neighbours
        let mut ids = [id; 5];
        let mut ws = [1.0f32; 5];
        let mut ns = [n0; 5];
        let mut cws = [0.0f32; 5];
        let mut n = 1;
        for &j in &surfs.lists[l0..l1] {
            let sj = &surfs.v[j as usize];
            let k = bk * sf.rgeo.min(sj.rgeo);
            let dc = vsub(p, sj.c);
            let reach = sj.rmax + k;
            if dot(dc, dc) > reach * reach {
                continue;
            }
            let l = mv(&sj.ai, dc);
            let f = dot(l, l).sqrt().max(1e-6);
            // |∇| ≤ 1/rmin, so the distance is at least (f − 1)·rmin
            if (f - 1.0) * sj.rmin >= k {
                continue;
            }
            let g = mtv(&sj.ai, vmul(l, 1.0 / f));
            let gl = dot(g, g).sqrt().max(1e-9);
            let h = clamp01(0.5 + 0.5 * (f - 1.0) / gl / k);
            if h >= 1.0 || n >= 5 {
                continue;
            }
            for wk in ws[..n].iter_mut() {
                *wk *= h;
            }
            ids[n] = j;
            ws[n] = 1.0 - h;
            ns[n] = vmul(g, 1.0 / gl);
            // colour only mixes in a narrow band at the intersection curve (no tinted halo)
            cws[n] = if COLOUR_BAND > 0.0 { 1.0 - clamp01(0.5 + 0.5 * (f - 1.0) / gl / (k * COLOUR_BAND)) } else { 0.0 };
            n += 1;
        }
        if n > 1 {
            let mut acc = [0.0; 3];
            for k in 0..n {
                acc = vadd(acc, vmul(ns[k], ws[k]));
            }
            nrm = norm(acc);
            out.dn = vsub(nrm, n0);
            if !cfg.real {
                let own = shade_of(t, sf, fx, fy);
                let mut sb = 0.0;
                for k in 0..n {
                    sb += ws[k] * shade_of(t, &surfs.v[ids[k] as usize], fx, fy);
                }
                out.ds = sb - own;
            }
            // dominant other colour (narrow band, at most COLOUR_MAX)
            let c0 = sf.colour;
            let mut best = (0.0f32, 255u8);
            for k in 1..n {
                let c = surfs.v[ids[k] as usize].colour;
                if c != c0 && cws[k] > best.0 {
                    best = (cws[k], c);
                }
            }
            if best.0 > 0.0 {
                out.mixc = best.1;
                out.mixw = COLOUR_MAX * best.0;
            }
        }
    }
    if cfg.ao {
        let mut occ = 0.0;
        for &j in &surfs.lists[l1..l2] {
            let sj = &surfs.v[j as usize];
            let dv = vsub(sj.c, p);
            let l2 = dot(dv, dv).max(1.0);
            let cosv = dot(nrm, dv);
            if cosv > 0.0 {
                occ += cosv / l2.sqrt() * (sj.rgeo * sj.rgeo / l2).min(1.0);
            }
        }
        out.ao = 1.0 - (occ * 0.8).min(0.7);
    }
    if cfg.shadows >= 2 {
        for (k, m) in recv.maps.iter().enumerate() {
            if k < 64 && sf.shadowed_by & (1 << k) == 0 {
                continue;
            }
            out.sh = out.sh.max(m.lookup(p, rig.l, rig.penumbra, 2.0 * m.cell + 0.03 * m.r));
        }
    }
    out
}

/// Final lightness of ellipsoid `id` at (x, y) given its terms (SHADEMAP scale).
#[allow(clippy::too_many_arguments)]
fn lightness(surfs: &Surfaces, t: &Tables, cfg: &Cfg, id: u16, p: V3, n0: V3, tm: &Term, fx: f32, fy: f32) -> f32 {
    let sf = &surfs.v[id as usize];
    let rig = surfs.rig();
    let (ao, sh) = (tm.ao, tm.sh);
    if cfg.real {
        let nrm = if cfg.blend > 0 { norm(vadd(n0, tm.dn)) } else { n0 };
        let ndl = dot(nrm, rig.l);
        let diff = ((ndl + rig.wrap) / (1.0 + rig.wrap)).max(0.0) * (1.0 - sh);
        let v = norm(vmul(p, -1.0));
        let hv = norm(vadd(rig.l, v));
        let nh = dot(nrm, hv).max(0.0);
        let spec = if ndl > 0.0 {
            let n2 = nh * nh;
            let n4 = n2 * n2;
            let n8 = n4 * n4;
            0.20 * n8 * n8 * n8 * (1.0 - sh)
        } else {
            0.0
        };
        let r = 1.0 - dot(nrm, v).max(0.0);
        let rim = 0.10 * r * r * r * (0.4 + 0.6 * ndl.max(0.0));
        let amb = rig.amb * (0.8 + 0.2 * dot(nrm, rig.up)) * ao;
        (88.0 * (amb + (1.0 - rig.amb) * diff * (0.6 + 0.4 * ao)) + 100.0 * spec + 70.0 * rim).clamp(0.0, 112.0)
    } else {
        (shade_of(t, sf, fx, fy) + tm.ds) * (1.0 - rig.shadow * 0.9 * sh) * (0.35 + 0.65 * ao)
    }
}

/// Lightness + blend colour mix of one surface at one pixel (what the coarse grid caches).
#[derive(Clone, Copy, Debug, Default)]
pub struct Shade {
    pub id: u16,
    pub stamp: u32,
    pub s: f32,
    pub mixc: u8,
    pub mixw: f32,
    /// Colour without lighten / dither (valid in cached samples).
    pub rgb: [f32; 3],
}

/// Colour from a [`Shade`] through the part's ramp (per pixel: dither position, lighten).
#[allow(clippy::too_many_arguments)]
#[inline]
fn colourise(t: &Tables, inp: &Inputs, cfg: &Cfg, colour: u8, sh: &Shade, lit: f32, x: usize, y: usize) -> [f32; 3] {
    let own = ramp_rgb(t, inp, cfg, colour, sh.s, lit, x, y);
    if sh.mixc == 255 || sh.mixw <= 0.004 {
        return own;
    }
    let other = ramp_rgb(t, inp, cfg, sh.mixc, sh.s, lit, x, y);
    vadd(vmul(own, 1.0 - sh.mixw), vmul(other, sh.mixw))
}

/// Full shading of surface `id` at (x, y): lightness and blend mix.
#[allow(clippy::too_many_arguments)]
fn shade_s(surfs: &Surfaces, recv: &Receivers, t: &Tables, cfg: &Cfg, id: u16, z: Option<f32>, x: usize, y: usize) -> Shade {
    shade_s_with(surfs, recv, t, cfg, id, z, x, y, None)
}

/// [`shade_s`] with an optional source of precomputed terms (the coarse term lattice).
#[allow(clippy::too_many_arguments)]
fn shade_s_with(surfs: &Surfaces, recv: &Receivers, t: &Tables, cfg: &Cfg, id: u16, z: Option<f32>, x: usize, y: usize, lattice: Option<&TermLattice>) -> Shade {
    let sf = &surfs.v[id as usize];
    let (fx, fy) = (x as f32, y as f32);
    let rig = surfs.rig();
    let mut out = Shade { id, stamp: 0, s: 0.0, mixc: 255, mixw: 0.0, rgb: [0.0; 3] };
    if sf.kind == Kind::Triangle {
        out.s = if cfg.real {
            let n = sf.n;
            let diff = ((dot(n, rig.l) + rig.wrap) / (1.0 + rig.wrap)).max(0.0);
            88.0 * (rig.amb * (0.8 + 0.2 * dot(n, rig.up)) + (1.0 - rig.amb) * diff)
        } else {
            sf.s_flat
        };
        return out;
    }
    let need_terms = cfg.ao || cfg.blend > 0 || cfg.shadows >= 2;
    if !need_terms && !cfg.real {
        out.s = shade_of(t, sf, fx, fy);
        return out;
    }
    let (p, n0) = geometry(sf, fx, fy, z);
    let tm = if !need_terms {
        Term::default()
    } else {
        match lattice.and_then(|l| l.get(id, x, y)) {
            Some(tm) => tm,
            None => terms(surfs, recv, t, cfg, id, p, n0, fx, fy),
        }
    };
    out.s = lightness(surfs, t, cfg, id, p, n0, &tm, fx, fy);
    out.mixc = tm.mixc;
    out.mixw = tm.mixw;
    out
}

/// Coarse lattice of [`Term`]s (every `g` output pixels) for the current frame.
#[derive(Default)]
pub struct TermLattice {
    pub g: usize,
    pub cw: usize,
    pub stamp: u32,
    pub v: Vec<Term>,
}

impl TermLattice {
    /// Bilinear terms of surface `id` at (x, y) if all four lattice samples belong to it, else
    /// the nearest sample of it, else None.
    fn get(&self, id: u16, x: usize, y: usize) -> Option<Term> {
        let g = self.g;
        if g <= 1 {
            return None;
        }
        let (gx, gy) = (x / g, y / g);
        let i = gy * self.cw + gx;
        let ok = |k: usize| self.v.get(k).is_some_and(|q| q.id == id && q.stamp == self.stamp);
        if ok(i) && ok(i + 1) && ok(i + self.cw) && ok(i + self.cw + 1) {
            let (tx, ty) = ((x - gx * g) as f32 / g as f32, (y - gy * g) as f32 / g as f32);
            let a = Term::lerp(&self.v[i], &self.v[i + 1], tx);
            let b = Term::lerp(&self.v[i + self.cw], &self.v[i + self.cw + 1], tx);
            return Some(Term::lerp(&a, &b, ty));
        }
        let (fx, fy) = (x - gx * g >= g / 2, y - gy * g >= g / 2);
        let pref = [(fx, fy), (!fx, fy), (fx, !fy), (!fx, !fy)];
        pref.into_iter().map(|(dx, dy)| i + dx as usize + if dy { self.cw } else { 0 }).find(|&k| ok(k)).map(|k| self.v[k])
    }
}

/// Coarse cache of [`Shade`]s (every `g` output pixels) for the current frame.
#[derive(Default)]
pub struct ShadeCache {
    pub g: usize,
    pub cw: usize,
    pub stamp: u32,
    pub v: Vec<Shade>,
    pub lattice: TermLattice,
    /// Per grid cell of the current cell row: the surface id if all four samples are that
    /// surface (this frame), else 0.
    cell: Vec<u16>,
}

/// Resolve the G-buffer into `out` (which already holds the backdrop with receiver shadows).
///
/// Plain mode (RenderScale only, SHADEMAP shading) shades every pixel directly: one lookup in the
/// 256² resampled SHADEMAP and one in the packed MAPPAL row of the part colour.
///
/// With lighting / AO / shadow / blend at scale ≥ 2 the lightness (and, with continuous ramps,
/// the colour) is evaluated once per original pixel (every `s` output pixels) on fully covered
/// pixels, the slowly varying terms on a lattice twice as coarse; inside a grid cell whose four
/// samples belong to the pixel's surface the colour is interpolated in fixed point (lightness +
/// per-pixel ramp / dither otherwise); at surface boundaries the matching samples are averaged
/// with renormalised bilinear weights; silhouette fringes and lightened pixels are shaded per
/// pixel.
#[allow(clippy::too_many_arguments)]
pub fn resolve(out: &mut [u32], gb: &GBuf, surfs: &Surfaces, bd: &BackdropCache, recv: &Receivers, sc: &mut ShadeCache, t: &Tables, inp: &Inputs, cfg: &Cfg, dirty: &mut [(i32, i32)]) {
    let w = gb.w;
    // shading grid: one sample per original pixel at 2×–4× (terms on a lattice twice as coarse)
    sc.g = if cfg.s >= 2 && (cfg.real || cfg.ao || cfg.blend > 0 || cfg.shadows >= 2) { cfg.s } else { 1 };
    sc.stamp = sc.stamp.wrapping_add(1).max(1);
    let g = sc.g;
    let need_terms = cfg.ao || cfg.blend > 0 || cfg.shadows >= 2;
    if g > 1 && need_terms {
        // the slowly varying terms on a lattice twice as coarse as the shading grid
        let lt = &mut sc.lattice;
        lt.g = 2 * g;
        lt.stamp = lt.stamp.wrapping_add(1).max(1);
        lt.cw = w / lt.g + 2;
        let ch = gb.h / lt.g + 2;
        if lt.v.len() != lt.cw * ch {
            lt.v.clear();
            lt.v.resize(lt.cw * ch, Term::default());
        }
        for (y, &(x0, x1)) in gb.rows.iter().enumerate() {
            if x0 >= x1 || y % lt.g != 0 {
                continue;
            }
            for x in ((x0 as usize).div_ceil(lt.g) * lt.g..x1 as usize).step_by(lt.g) {
                let i = y * w + x;
                let id = gb.id1(i);
                if id == 0 || gb.lit(i) != 0 || gb.c1(i) != 255 || surfs.v[id as usize].kind != Kind::Ellipsoid {
                    continue;
                }
                let (p, n0) = geometry(&surfs.v[id as usize], x as f32, y as f32, Some(gb.z1(i)));
                let mut tm = terms(surfs, recv, t, cfg, id, p, n0, x as f32, y as f32);
                tm.stamp = lt.stamp;
                lt.v[(y / lt.g) * lt.cw + x / lt.g] = tm;
            }
        }
    } else {
        sc.lattice.g = 1;
    }
    if g > 1 {
        sc.cw = w / g + 2;
        let ch = gb.h / g + 2;
        if sc.v.len() != sc.cw * ch {
            sc.v.clear();
            sc.v.resize(sc.cw * ch, Shade::default());
        }
        for (y, &(x0, x1)) in gb.rows.iter().enumerate() {
            if x0 >= x1 || y % g != 0 {
                continue;
            }
            let xs = (x0 as usize).div_ceil(g) * g;
            for x in (xs..x1 as usize).step_by(g) {
                let i = y * w + x;
                let id = gb.id1(i);
                if id == 0 || gb.lit(i) != 0 || gb.c1(i) != 255 {
                    continue;
                }
                let mut sh = shade_s_with(surfs, recv, t, cfg, id, Some(gb.z1(i)), x, y, Some(&sc.lattice));
                sh.stamp = sc.stamp;
                sh.rgb = colourise(t, inp, cfg, surfs.v[id as usize].colour, &sh, 0.0, x, y);
                sc.v[(y / g) * sc.cw + x / g] = sh;
            }
        }
    }
    let mut cells = std::mem::take(&mut sc.cell);
    cells.resize(sc.cw.max(1), 0);
    let mut cell_row = usize::MAX;
    let scm: &mut ShadeCache = sc;
    let sc = &*scm;
    let direct_rgb = cfg.smooth == 2;
    let any_mix = cfg.blend > 0;
    let need_geo = cfg.real || need_terms;
    let use_cache = g > 1 && need_geo;
    let st = sc.stamp;
    // coarse lookup: bilinear when all four samples are this surface, else the nearest sample
    // of it, else None (stamp 1 marks an interpolated colour in `rgb`)
    let lookup = |id: u16, x: usize, b0: usize, b1: usize, ty: f32, yrem0: bool, ybot: bool, cells: &[u16]| -> Option<Shade> {
        let gx = x / g;
        let xrem = x - gx * g;
        let (ia, ib, ic, id_) = (b0 + gx, b0 + gx + 1, b1 + gx, b1 + gx + 1);
        let v = &sc.v;
        let ok = |k: usize| v.get(k).is_some_and(|q| q.id == id && q.stamp == st);
        if xrem == 0 && yrem0 {
            return ok(ia).then(|| v[ia]);
        }
        if cells.get(gx) != Some(&id) {
            let fx = xrem >= g / 2;
            let pref = [(fx, ybot), (!fx, ybot), (fx, !ybot), (!fx, !ybot)];
            return pref.into_iter().map(|(dx, dy)| (if dy { b1 } else { b0 }) + gx + dx as usize).find(|&k| ok(k)).map(|k| v[k]);
        }
        let tx = xrem as f32 / g as f32;
        let (a, b, c, d) = (&v[ia], &v[ib], &v[ic], &v[id_]);
        let l = |p: f32, q: f32, r: f32, s: f32| {
            let u = p + (q - p) * tx;
            u + (r + (s - r) * tx - u) * ty
        };
        if direct_rgb {
            let rgb = [l(a.rgb[0], b.rgb[0], c.rgb[0], d.rgb[0]), l(a.rgb[1], b.rgb[1], c.rgb[1], d.rgb[1]), l(a.rgb[2], b.rgb[2], c.rgb[2], d.rgb[2])];
            return Some(Shade { id, stamp: 1, s: 0.0, mixc: 255, mixw: 0.0, rgb });
        }
        if !any_mix {
            return Some(Shade { id, stamp: 0, s: l(a.s, b.s, c.s, d.s), mixc: 255, mixw: 0.0, rgb: [0.0; 3] });
        }
        let mw = |q: &Shade| if q.mixc == 255 { 0.0 } else { q.mixw };
        let best = [a, b, c, d].into_iter().max_by(|p, q| mw(p).total_cmp(&mw(q))).map_or(255, |q| q.mixc);
        Some(Shade { id, stamp: 0, s: l(a.s, b.s, c.s, d.s), mixc: best, mixw: l(mw(a), mw(b), mw(c), mw(d)), rgb: [0.0; 3] })
    };
    for (y, &(x0, x1)) in gb.rows.iter().enumerate() {
        if x0 >= x1 {
            continue;
        }
        let d = &mut dirty[y];
        d.0 = d.0.min(x0);
        d.1 = d.1.max(x1);
        let (r0, r1) = (y * w + x0 as usize, y * w + x1 as usize);
        let (m1s, z1s, m2s, z2s, _) = gb.row(r0, r1);
        let gy = y / g.max(1);
        let yrem = y - gy * g.max(1);
        let (b0, b1) = (gy * sc.cw, (gy + 1) * sc.cw);
        let ty = yrem as f32 / g.max(1) as f32;
        let (yrem0, ybot) = (yrem == 0, yrem >= g / 2);
        if use_cache && gy != cell_row {
            // which cells of this cell row have four samples of one surface
            cell_row = gy;
            let v = &sc.v;
            let key = |k: usize| v.get(k).filter(|q| q.stamp == st).map_or(0, |q| q.id);
            // x range of every row in this cell band
            let (mut bx0, mut bx1) = (x0, x1);
            for r in gb.rows.iter().skip(gy * g).take(g) {
                if r.0 < r.1 {
                    bx0 = bx0.min(r.0);
                    bx1 = bx1.max(r.1);
                }
            }
            let gx0 = bx0 as usize / g;
            let gx1 = ((bx1 as usize).div_ceil(g) + 1).min(cells.len());
            cells[..].fill(0);
            for gx in gx0..gx1.saturating_sub(1) {
                let a = key(b0 + gx);
                if a != 0 && key(b0 + gx + 1) == a && key(b1 + gx) == a && key(b1 + gx + 1) == a {
                    cells[gx] = a;
                }
            }
        }
        let outs = &mut out[r0..r1];
        // per valid cell of this row: colour (or lightness) at its left and right edge
        let mut cur_gx = usize::MAX;
        let (mut cl, mut cr, mut sl, mut sr) = ([0i32; 3], [0i32; 3], 0.0f32, 0.0f32);
        let gi = 1.0 / g.max(1) as f32;
        let mut last_id = 0u16;
        let (mut psx, mut psy, mut pirx, mut piry, mut psh, mut pcol, mut pplain) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0u8, false);
        for (k, &m) in m1s.iter().enumerate() {
            // empty pixels (backdrop, no lighten) cost one word test
            if m == 0 {
                continue;
            }
            // plain mode, fully covered and not lightened: SHADEMAP + ramp with the surface's
            // parameters kept in locals across runs of one surface
            if !use_cache && m & 0x7fff_0000 == 0x00ff_0000 {
                let id = m as u16;
                if id != last_id {
                    last_id = id;
                    let sf = &surfs.v[id as usize];
                    pplain = sf.kind == Kind::Ellipsoid && !need_geo;
                    (psx, psy, pirx, piry, psh, pcol) = (sf.sx, sf.sy, sf.irx, sf.iry, sf.sh, sf.colour);
                }
                if pplain {
                    let x = x0 as usize + k;
                    let u = (x as f32 - psx) * pirx;
                    let v = (y as f32 - psy - psh * u) * piry;
                    let r2 = u * u + v * v;
                    let (u, v) = if r2 > 0.998 {
                        let q = (0.998 / r2).sqrt();
                        (u * q, v * q)
                    } else {
                        (u, v)
                    };
                    outs[k] = ramp_u32(t, cfg, pcol, t.shade_uv(u, v), x, y);
                    continue;
                }
            }
            let x = x0 as usize + k;
            let o = &mut outs[k];
            let (z1, m2, z2) = (z1s[k], m2s[k], z2s[k]);
            let lit7 = (m >> 24) & 0x7f;
            let id1 = m as u16;
            if use_cache && m & 0x7fff_0000 == 0x00ff_0000 && id1 != 0 && (direct_rgb || COLOUR_BAND == 0.0) {
                // fully covered, not lightened: interpolate inside a cell of this surface
                let gx = x / g;
                if cells[gx] == id1 {
                    if gx != cur_gx {
                        cur_gx = gx;
                        let v = &sc.v;
                        let (a, b, c, d) = (&v[b0 + gx], &v[b0 + gx + 1], &v[b1 + gx], &v[b1 + gx + 1]);
                        // edge colours in 8.8 fixed point (rgb are 0..255)
                        for k in 0..3 {
                            cl[k] = ((a.rgb[k] + (c.rgb[k] - a.rgb[k]) * ty) * 256.0) as i32;
                            cr[k] = ((b.rgb[k] + (d.rgb[k] - b.rgb[k]) * ty) * 256.0) as i32;
                        }
                        sl = a.s + (c.s - a.s) * ty;
                        sr = b.s + (d.s - b.s) * ty;
                    }
                    let xr = (x - gx * g) as i32;
                    *o = if direct_rgb {
                        let gi32 = g as i32;
                        let ch = |k: usize| ((cl[k] + (cr[k] - cl[k]) * xr / gi32 + 128) >> 8).clamp(0, 255) as u32;
                        0xff00_0000 | ch(2) << 16 | ch(1) << 8 | ch(0)
                    } else {
                        ramp_u32(t, cfg, surfs.v[id1 as usize].colour, sl + (sr - sl) * (xr as f32 * gi), x, y)
                    };
                    continue;
                }
                // boundary cell: renormalised bilinear over the corners of this surface
                let v = &sc.v;
                let xr = (x - gx * g) as f32 * gi;
                let corners = [(b0 + gx, (1.0 - xr) * (1.0 - ty)), (b0 + gx + 1, xr * (1.0 - ty)), (b1 + gx, (1.0 - xr) * ty), (b1 + gx + 1, xr * ty)];
                let (mut wsum, mut acc, mut sacc) = (0.0f32, [0.0f32; 3], 0.0f32);
                for &(ci, wt) in &corners {
                    if let Some(q) = v.get(ci).filter(|q| q.id == id1 && q.stamp == st) {
                        let wt = wt + 1e-3;
                        wsum += wt;
                        acc = [acc[0] + q.rgb[0] * wt, acc[1] + q.rgb[1] * wt, acc[2] + q.rgb[2] * wt];
                        sacc += q.s * wt;
                    }
                }
                if wsum > 0.0 {
                    let iw = 1.0 / wsum;
                    *o = if direct_rgb { pack([acc[0] * iw, acc[1] * iw, acc[2] * iw]) } else { ramp_u32(t, cfg, surfs.v[id1 as usize].colour, sacc * iw, x, y) };
                    continue;
                }
            }
            if id1 == 0 {
                if lit7 != 0 {
                    let i = y * w + x;
                    let l = t.rgb[inp.light[bd.oindex[bd.src[i] as usize] as usize] as usize];
                    *o = pack(mix3(unpack(*o), l, (lit7 * 2 + (lit7 & 1)) as f32 / 255.0));
                }
                continue;
            }
            let c1 = ((m >> 16) & 0xff) as u8;
            let sf1 = &surfs.v[id1 as usize];
            if lit7 == 0 && c1 == 255 && !use_cache {
                // plain fast path: one SHADEMAP lookup (or flat triangle) per pixel, packed ramp
                if sf1.kind == Kind::Ellipsoid && !need_geo {
                    *o = ramp_u32(t, cfg, sf1.colour, shade_of(t, sf1, x as f32, y as f32), x, y);
                    continue;
                }
                let sh = shade_s(surfs, recv, t, cfg, id1, Some(z1), x, y);
                if sh.mixc == 255 || sh.mixw <= 0.004 {
                    *o = ramp_u32(t, cfg, sf1.colour, sh.s, x, y);
                } else {
                    *o = pack(colourise(t, inp, cfg, sf1.colour, &sh, 0.0, x, y));
                }
                continue;
            }
            let litf = (lit7 * 2 + (lit7 & 1)) as f32 / 255.0;
            let sh1 = match (lit7 == 0 && use_cache).then(|| lookup(id1, x, b0, b1, ty, yrem0, ybot, &cells)).flatten() {
                Some(s) => s,
                None => shade_s(surfs, recv, t, cfg, id1, if lit7 == 0 { Some(z1) } else { None }, x, y),
            };
            if c1 == 255 && lit7 == 0 {
                *o = if direct_rgb && sh1.stamp != 0 {
                    pack(sh1.rgb)
                } else if sh1.mixc == 255 || sh1.mixw <= 0.004 {
                    ramp_u32(t, cfg, sf1.colour, sh1.s, x, y)
                } else {
                    pack(colourise(t, inp, cfg, sf1.colour, &sh1, 0.0, x, y))
                };
                continue;
            }
            let front = if lit7 == 0 && direct_rgb && sh1.stamp != 0 { sh1.rgb } else { colourise(t, inp, cfg, sf1.colour, &sh1, litf, x, y) };
            let col = if c1 == 255 {
                front
            } else {
                let bg = unpack(*o);
                let id2 = m2 as u16;
                let c2 = (m2 >> 16) as u8;
                let back = if id2 != 0 && c2 > 0 {
                    let sh2 = use_cache.then(|| lookup(id2, x, b0, b1, ty, yrem0, ybot, &cells)).flatten().unwrap_or_else(|| shade_s(surfs, recv, t, cfg, id2, Some(z2), x, y));
                    let b = if direct_rgb && sh2.stamp != 0 { sh2.rgb } else { colourise(t, inp, cfg, surfs.v[id2 as usize].colour, &sh2, 0.0, x, y) };
                    mix3(bg, b, c2 as f32 / 255.0)
                } else {
                    bg
                };
                mix3(back, front, c1 as f32 / 255.0)
            };
            *o = pack(col);
        }
    }
    scm.cell = cells;
}
