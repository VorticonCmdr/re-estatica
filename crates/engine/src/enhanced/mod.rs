//! Enhanced renderer (optional graphics settings of [`crate::enhance`]; all off = this module is
//! never used and the original rasteriser in [`crate::raster`] draws the bit-exact frame).
//!
//! # Pipeline (one call of [`Renderer::render`])
//! 1. **Backdrop** ([`backdrop`]): the view's 320×200 palette picture is upscaled once per
//!    (view, scale, scaler) into an RGBA plane plus, per output pixel, the *source* original
//!    pixel it represents. The backdrop depth at an output pixel is the depth of that source
//!    pixel, so occlusion edges follow exactly the colour edges the scaler drew (no halos or gaps
//!    against foreground scenery). The per-view key light ([`backdrop::LightRig`]) is derived here.
//! 2. **Surfaces** ([`raster`]): every part of the [`DrawList`] becomes an analytic surface in
//!    camera space — an ellipsoid (ray–quadric intersection per output pixel, with weak-perspective
//!    parallel rays along the eye→centre direction exactly like the original, or true perspective
//!    rays), or flat triangles (boxes and actor triangles). Fragments are depth-tested against the
//!    upscaled backdrop depth and resolved into a two-layer G-buffer (front surface with analytic
//!    silhouette coverage + the surface behind it) restricted to each part's screen rectangle.
//! 3. **Receivers** ([`shadow`]): contact blobs, cast shadows and contact AO on the *backdrop*,
//!    computed at the original resolution from the backdrop depth (camera-space reconstruction and
//!    a depth-derived normal), upsampled depth-aware.
//! 4. **Shading** ([`shade`]): per visible character pixel, normal/shade from the analytic surface
//!    (SHADEMAP resampled smoothly, or real lighting), soft blending between parts of one actor,
//!    analytic AO and soft shadows, mapped through the part's palette ramp; silhouettes blended
//!    with the layer behind; then overlays (subtitles, graphics, menu, cursor) at integer scale.
//!
//! # Seam for display-rate pose interpolation
//! The renderer never reads game state: everything it draws comes from a [`DrawList`] (solved
//! parts and triangles in world space, per thing) and [`Inputs`] (camera, backdrop, tables).
//! [`Renderer::render`] can be called any number of times per logic frame with differently posed
//! lists; the backdrop cache and overlay layer persist between calls. See
//! [`Game::present_enhanced`](crate::Game::present_enhanced) and [`DrawList::push_actor`].
// Negated float comparisons are deliberate (NaN must fail them); the per-pixel loops index
// several parallel buffers.
#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::needless_range_loop, clippy::too_many_arguments, clippy::manual_is_multiple_of, clippy::type_complexity)]

pub mod backdrop;
mod glue;
pub use glue::EnhState;
pub mod raster;
pub mod shade;
pub mod shadow;

use crate::assets::ShadeMap;
use crate::camera::View;
use crate::enhance::Enhancements;
use crate::math::{M3, V3};
use crate::{HEIGHT, PIXELS, WIDTH};

/// One solved part to draw (world space). `m` maps part-local axes to world (`world = m·local`,
/// row-major, like `PartState::m`), `half` are the VECTOR1 half-axes (sign ignored), `colour` the
/// part colour 0..15, `flags` the part flags (0x0001 box, 0x0002 lighten, 0x0400 hidden; the
/// detail bits are already applied by whoever filled the list).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawPart {
    /// Index of the thing in [`DrawList::things`] order (parts of one actor blend / occlude
    /// each other for SoftBlend and AO).
    pub thing: u16,
    pub m: M3,
    pub centre: V3,
    pub half: V3,
    pub colour: u8,
    pub flags: u16,
}

/// One actor triangle (world-space corners; `None` corners are not drawn, as in the original).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawTri {
    pub thing: u16,
    pub p: [Option<V3>; 3],
    /// Bit 0 = two-sided (back colour on the back face).
    pub flags: u16,
    pub front: u8,
    pub back: u8,
}

/// Everything drawn on top of the backdrop in one frame, in drawing order.
#[derive(Clone, Debug, Default)]
pub struct DrawList {
    pub parts: Vec<DrawPart>,
    pub tris: Vec<DrawTri>,
    /// Number of things (`DrawPart::thing` < `things`).
    pub things: u16,
}

impl DrawList {
    pub fn clear(&mut self) {
        self.parts.clear();
        self.tris.clear();
        self.things = 0;
    }

    /// Append an actor as the original draws it at detail level `pass` (0..2; 2 = every part):
    /// DrawParts' flat order, skipping cut parts and parts with the detail / hidden flags, then
    /// its triangles. Returns the thing index used. Pose interpolation can call this with an
    /// actor whose `parts[i].{m, centre, cur}` hold interpolated values.
    pub fn push_actor(&mut self, a: &crate::actor::Actor, pass: u8) -> u16 {
        let (part_skip, tri_skip) = match pass {
            0 => (0x1800u16, 6u16),
            1 => (0x1000, 4),
            _ => (0, 0),
        };
        let thing = self.things;
        self.things += 1;
        for i in a.skel.flat_order() {
            let Some(p) = a.parts.get(i) else { continue };
            if a.skel.parts.get(i).is_none_or(|d| d.cut) || p.cur.flags & (part_skip | 0x0400) != 0 {
                continue;
            }
            self.parts.push(DrawPart {
                thing,
                m: p.m,
                centre: p.centre,
                half: p.cur.v1,
                colour: p.cur.colour,
                flags: p.cur.flags,
            });
        }
        for tri in a.skel.tris.iter().filter(|tr| tr.flags & tri_skip == 0) {
            let p = [0, 1, 2].map(|k| a.point_world(tri.points[k]));
            self.tris.push(DrawTri { thing, p, flags: tri.flags, front: tri.front, back: tri.back });
        }
        thing
    }
}

/// The current view's backdrop (320×200 palette indices and depth words ×4).
#[derive(Clone, Copy)]
pub struct Backdrop<'a> {
    /// Camera / view index (cache key).
    pub cam: usize,
    pub colour: &'a [u8],
    pub depth: &'a [u16],
}

/// Per-frame inputs besides the draw list.
#[derive(Clone, Copy)]
pub struct Inputs<'a> {
    pub view: &'a View,
    /// `None` = black, no depth (no view loaded).
    pub backdrop: Option<Backdrop<'a>>,
    pub pal32: &'a [u32; 256],
    pub shade: &'a ShadeMap,
    pub light: &'a [u8; 256],
}

/// Is any setting on that changes what the renderer draws? (BackdropScaler alone does nothing
/// at RenderScale 0; MaxDetail alone is handled by the original rasteriser at pass 2.)
pub fn active(e: &Enhancements) -> bool {
    e.render_scale > 0
        || e.true_perspective > 0
        || e.smooth_shading > 0
        || e.real_lighting > 0
        || e.soft_blend > 0
        || e.shadows > 0
        || e.ambient_occlusion > 0
}

/// Output scale factor (1..=4) for the settings.
pub fn scale_of(e: &Enhancements) -> usize {
    if active(e) {
        1 + e.render_scale.clamp(0, 3) as usize
    } else {
        1
    }
}

/// Settings as the renderer uses them (decoded from [`Enhancements`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cfg {
    pub s: usize,
    pub persp: bool,
    pub smooth: u8,
    pub real: bool,
    pub blend: u8,
    pub shadows: u8,
    pub ao: bool,
    pub scaler: u8,
}

impl Cfg {
    pub fn of(e: &Enhancements) -> Cfg {
        Cfg {
            s: scale_of(e),
            persp: e.true_perspective > 0,
            smooth: e.smooth_shading.clamp(0, 2) as u8,
            real: e.real_lighting > 0,
            blend: e.soft_blend.clamp(0, 2) as u8,
            shadows: e.shadows.clamp(0, 2) as u8,
            ao: e.ambient_occlusion > 0,
            scaler: e.backdrop_scaler.clamp(0, 3) as u8,
        }
    }
}

/// The enhanced renderer: caches and scratch buffers, reused across frames (no per-frame
/// allocation once warmed up for a given scale).
#[derive(Default)]
pub struct Renderer {
    bd: backdrop::BackdropCache,
    gb: raster::GBuf,
    surf: raster::Surfaces,
    recv: shadow::Receivers,
    tabs: Option<shade::Tables>,
    terms: shade::ShadeCache,
    /// Overlay layer at 320×200: palette index per pixel and mask (1 = overlay pixel).
    ov_colour: Vec<u8>,
    ov_mask: Vec<u8>,
    ov_rows: Vec<(u16, u16)>,
    /// Output rows written last frame beyond the plain backdrop (restored next frame).
    dirty: Vec<(i32, i32)>,
    /// Key of the backdrop currently in `out` outside dirty rows.
    out_key: Option<(usize, usize, u8, usize)>,
}

impl Renderer {
    pub fn new() -> Renderer {
        Renderer::default()
    }

    /// Replace the overlay layer (subtitles, graphics, menu, cursor): `colour` / `mask` are
    /// 320×200; pixels with a non-zero mask are drawn with `pal32[colour]` at integer scale.
    pub fn set_overlay(&mut self, colour: &[u8], mask: &[u8]) {
        self.ov_colour.clear();
        self.ov_colour.extend_from_slice(&colour[..PIXELS.min(colour.len())]);
        self.ov_mask.clear();
        self.ov_mask.extend_from_slice(&mask[..PIXELS.min(mask.len())]);
        self.ov_colour.resize(PIXELS, 0);
        self.ov_mask.resize(PIXELS, 0);
        self.ov_rows.clear();
        for y in 0..HEIGHT {
            let row = &self.ov_mask[y * WIDTH..(y + 1) * WIDTH];
            match (row.iter().position(|&m| m != 0), row.iter().rposition(|&m| m != 0)) {
                (Some(a), Some(b)) => self.ov_rows.push((a as u16, b as u16 + 1)),
                _ => self.ov_rows.push((0, 0)),
            }
        }
    }

    /// Render one frame into `out` (resized to (320·s)×(200·s)). `list` is drawn over the
    /// backdrop in order; the overlay set by [`Self::set_overlay`] is composited last.
    /// Deterministic: the same inputs always give the same pixels.
    pub fn render(&mut self, out: &mut Vec<u32>, inp: &Inputs, list: &DrawList, e: &Enhancements) {
        let cfg = Cfg::of(e);
        let s = cfg.s;
        let (w, h) = (WIDTH * s, HEIGHT * s);
        if self.tabs.is_none() {
            self.tabs = Some(shade::Tables::new(inp.shade, inp.pal32));
        }
        let changed = self.bd.update(inp, s, cfg.scaler);
        if out.len() != w * h {
            out.clear();
            out.resize(w * h, 0xff00_0000);
            self.out_key = None;
        }
        let key = (self.bd.cam_key(), s, cfg.scaler, self.bd.generation());
        if changed || self.out_key != Some(key) {
            out.copy_from_slice(&self.bd.rgb);
            self.out_key = Some(key);
            self.dirty.clear();
        } else {
            // restore what the last frame drew over the backdrop
            for (y, &(x0, x1)) in self.dirty.iter().enumerate() {
                if x1 > x0 {
                    let o = y * w;
                    out[o + x0 as usize..o + x1 as usize].copy_from_slice(&self.bd.rgb[o + x0 as usize..o + x1 as usize]);
                }
            }
        }
        self.dirty.clear();
        self.dirty.resize(h, (i32::MAX, i32::MIN));

        let tabs = self.tabs.as_ref().expect("tables");
        self.gb.begin(w, h, &self.bd);
        self.surf.build(inp, list, &cfg, &self.bd, tabs);
        self.surf.rasterise(&mut self.gb, &cfg);
        if cfg.shadows > 0 || cfg.ao {
            self.recv.compute(&self.surf, &mut self.bd, &cfg, inp.view.f);
            self.recv.apply(out, &self.bd, &cfg, &mut self.dirty);
        } else {
            self.recv.clear();
        }
        shade::resolve(out, &self.gb, &self.surf, &self.bd, &self.recv, &mut self.terms, tabs, inp, &cfg, &mut self.dirty);
        self.composite_overlay(out, inp.pal32, s);
        for d in self.dirty.iter_mut() {
            if d.0 >= d.1 {
                *d = (0, 0);
            } else {
                *d = (d.0.max(0), d.1.min(w as i32));
            }
        }
    }

    fn composite_overlay(&mut self, out: &mut [u32], pal: &[u32; 256], s: usize) {
        if self.ov_mask.len() != PIXELS {
            return;
        }
        let w = WIDTH * s;
        for (y, &(a, b)) in self.ov_rows.iter().enumerate() {
            if b <= a {
                continue;
            }
            for x in a as usize..b as usize {
                let i = y * WIDTH + x;
                if self.ov_mask[i] == 0 {
                    continue;
                }
                let c = pal[self.ov_colour[i] as usize];
                for yy in 0..s {
                    let o = (y * s + yy) * w + x * s;
                    out[o..o + s].fill(c);
                }
            }
            for yy in 0..s {
                let d = &mut self.dirty[y * s + yy];
                d.0 = d.0.min((a as usize * s) as i32);
                d.1 = d.1.max((b as usize * s) as i32);
            }
        }
    }

    /// Nearest-neighbour upscale of a full 320×200 palette picture (title screen and menus
    /// without a scene) at the scale of `e`.
    pub fn present_indexed(&mut self, out: &mut Vec<u32>, colour: &[u8], pal: &[u32; 256], e: &Enhancements) {
        let s = scale_of(e);
        let w = WIDTH * s;
        out.resize(w * HEIGHT * s, 0xff00_0000);
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let c = pal[colour[y * WIDTH + x] as usize];
                for yy in 0..s {
                    let o = (y * s + yy) * w + x * s;
                    out[o..o + s].fill(c);
                }
            }
        }
        self.out_key = None;
    }
}

// ───────────── small f32 vector helpers ─────────────

#[inline]
pub(crate) fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
#[inline]
pub(crate) fn vsub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
#[inline]
pub(crate) fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
#[inline]
pub(crate) fn vadd(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
#[inline]
pub(crate) fn vmul(a: V3, k: f32) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
#[inline]
pub(crate) fn norm(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l > 1e-20 {
        vmul(a, 1.0 / l)
    } else {
        [0.0, 0.0, -1.0]
    }
}
#[inline]
pub(crate) fn mv(m: &M3, v: V3) -> V3 {
    crate::math::xf(m, v)
}
#[inline]
pub(crate) fn mtv(m: &M3, v: V3) -> V3 {
    crate::math::xft(m, v)
}
#[inline]
pub(crate) fn clamp01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}
#[inline]
pub(crate) fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp01((x - e0) / (e1 - e0));
    t * t * (3.0 - 2.0 * t)
}

/// 3×3 inverse (None if singular).
pub(crate) fn inv3(m: &M3) -> Option<M3> {
    let [[a, b, c], [d, e, f], [g, h, i]] = *m;
    let c0 = e * i - f * h;
    let c1 = f * g - d * i;
    let c2 = d * h - e * g;
    let det = a * c0 + b * c1 + c * c2;
    if det.abs() < 1e-12 || !det.is_finite() {
        return None;
    }
    let k = 1.0 / det;
    Some([
        [c0 * k, (c * h - b * i) * k, (b * f - c * e) * k],
        [c1 * k, (a * i - c * g) * k, (c * d - a * f) * k],
        [c2 * k, (b * g - a * h) * k, (a * e - b * d) * k],
    ])
}

#[cfg(test)]
mod tests;
