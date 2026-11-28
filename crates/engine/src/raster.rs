//! 8-bit framebuffer with the signed 16-bit z-buffer, and the original's rasterisers ported
//! line by line from docs/re/02-ellipsoid-raster.md rev 3 (verified bit-exact live through
//! `re/tools/raster_ref.py`): view matrix, Project 0x18668, DrawEllipsoid 0x1a2e0 (part matrix
//! pre-multiplied by Ry, Rx, Rz of the camera angles, each step truncated), EllipseSetup 0x21cca,
//! RasterEllipsoid 0x2074b with the column loops 0x34ac4 (colour) / 0x34b99 (lighten), DrawBox
//! 0x1a052 and DrawTriangle 0x20f59. All arithmetic is integer (i64 intermediates, x86 SAR / IDIV
//! semantics, 16-bit stores where the original stores 16 bits).
use crate::assets::ShadeMap;
use crate::fixed::{idiv, matmul, matvec, rot, s16, Atan, M9, ID9};
use crate::{HEIGHT, PIXELS, WIDTH};

pub struct Frame {
    pub colour: Vec<u8>,
    /// Camera-space z (world units), signed 16-bit as in the original; smaller = nearer.
    pub depth: Vec<i16>,
}

impl Default for Frame {
    fn default() -> Self {
        Self::new()
    }
}

impl Frame {
    pub fn new() -> Frame {
        Frame {
            colour: vec![0; PIXELS],
            depth: vec![0x7fff; PIXELS],
        }
    }
    pub fn clear(&mut self, c: u8) {
        self.colour.fill(c);
        self.depth.fill(0x7fff);
    }
    /// Load a backdrop; depth words (already ×4) are stored as signed 16-bit like the original.
    pub fn load(&mut self, colour: &[u8], depth: &[u16]) {
        if colour.len() == PIXELS && depth.len() == PIXELS {
            self.colour.copy_from_slice(colour);
            for (d, &s) in self.depth.iter_mut().zip(depth) {
                *d = s as i16;
            }
        } else {
            self.clear(0);
        }
    }
}

/// Shared read-only tables used while drawing.
pub struct Tables<'a> {
    pub shade: &'a ShadeMap,
    pub mappal: &'a [u8],
    pub light: &'a [u8; 256],
    pub atan: &'a Atan,
}

/// Clip rectangle globals ([0xbf820] xmin, [0xbf824] xmax excl., [0xbf828] ymin, [0xbf82c] ymax).
const CLIP: (i64, i64, i64, i64) = (0, WIDTH as i64, 0, HEIGHT as i64);
const CX: i64 = 160;
const CY: i64 = 100;

/// Integer camera: V = Rz(az)·Rx(ax)·Ry(ay) (0x180d6), CamPos, CamAng, F = f << 12.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IView {
    pub v: M9,
    pub pos: [i64; 3],
    pub ang: [i64; 3],
    pub f: i64,
}

impl IView {
    pub fn from_camera(c: &ecstatica_formats::fant::Camera) -> IView {
        let ang = [c.ax as u16 as i64, c.ay as u16 as i64, c.az as u16 as i64];
        // BuildViewMatrix: I post-multiplied by Rz, Rx, Ry
        let v = matmul(&matmul(&matmul(&ID9, &rot(b'z', ang[2])), &rot(b'x', ang[0])), &rot(b'y', ang[1]));
        IView {
            v,
            pos: [c.x as i64, c.y as i64, c.z as i64],
            ang,
            f: (c.f as i64) << 12,
        }
    }

    /// Camera-space vector of a world point (int16 wrap-around subtraction, MatVec).
    pub fn to_cam(&self, p: [i64; 3]) -> [i64; 3] {
        matvec(&self.v, [s16(p[0] - self.pos[0]), s16(p[1] - self.pos[1]), s16(p[2] - self.pos[2])])
    }

    /// Project 0x18668 → (X16, Y16, z), `None` when culled.
    pub fn project(&self, v: [i64; 3]) -> Option<[i64; 3]> {
        let [x, y, z] = v;
        if z < 0x80 {
            return None;
        }
        let k = idiv(self.f, z);
        let ky = k - (k >> 3);
        let xx = (k * x) >> 10;
        if xx.abs() >= 0x7fff {
            return None;
        }
        let yy = (ky * y) >> 10;
        if yy.abs() >= 0x7fff {
            return None;
        }
        Some([s16(xx), s16(yy), z])
    }

    /// WorldToScreen 0x185b6.
    pub fn world_to_screen(&self, p: [i64; 3]) -> Option<[i64; 3]> {
        self.project(self.to_cam(p))
    }
}

/// One part as the rasteriser sees it (the fields of the part record it reads).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartIn {
    /// World orientation (+6), 1.14.
    pub m: M9,
    /// Ellipsoid centre, world (+0x80).
    pub centre: [i64; 3],
    /// VECTOR1 half-axes (+0x68).
    pub v1: [i64; 3],
    pub colour: u8,
    pub flags: u16,
}

impl PartIn {
    /// +0xd0 = max half-axis, +0xd2..+0xd6 = r_i·16384 / rmax (0x21bfe).
    pub fn norm(&self) -> (i64, [i64; 3]) {
        let rmax = self.v1.iter().map(|v| v.abs()).max().unwrap_or(0);
        let n = |i: usize| idiv(self.v1[i] << 14, rmax);
        (rmax, [n(0), n(1), n(2)])
    }
}

/// EllipseSetup output (+0xd8 rx, +0xda ry, +0xdc sh, +0x120 dzdx, +0x122 dzdy, +0x124 zr).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Setup {
    pub rx: i64,
    pub ry: i64,
    pub sh: i64,
    pub dzdx: i64,
    pub dzdy: i64,
    pub zr: i64,
}

/// DrawEllipsoid's Mv: Rz(az)·(Rx(ax)·(Ry(ay)·M)), each product truncated, zero angles skipped.
pub fn view_matrix_for_part(m: &M9, ang: [i64; 3]) -> M9 {
    let mut m = *m;
    for (axis, a) in [(b'y', ang[1]), (b'x', ang[0]), (b'z', ang[2])] {
        if a & 0xffff != 0 {
            m = matmul(&rot(axis, a), &m);
        }
    }
    m
}

/// EllipseSetup 0x21cca (exact transcription).
pub fn ellipse_setup(t: &Atan, m: &M9, n: [i64; 3], rmax: i64, vx: i64, vy: i64, vz: i64) -> Setup {
    use crate::fixed::{cos as c, hi, sin as s};
    let (n0, n1, n2) = (n[0], n[1], n[2]);
    let at = |a: i64, b: i64| t.atan2(a, b);
    let t1 = (-at(s16((m[6] * n0) >> 14), s16((m[7] * n1) >> 14))) & 0xffff;
    let a_ = matvec(m, [s16((c(t1) * n0) >> 14), s16((s(t1) * n1) >> 14), 0]);
    let c1 = (-at(s16((m[7] * n1) >> 14), s16((m[8] * n2) >> 14))) & 0xffff;
    let d1 = (-at(s16((m[6] * n0) >> 14), s16((m[8] * n2) >> 14))) & 0xffff;
    let (ax, dx) = if ((t1 + 0x2000) & 0x7fff) < 0x4000 {
        ((0x4000 + t1) & 0xffff, c1)
    } else {
        ((0x8000 + t1) & 0xffff, d1)
    };
    let dx = (-dx) & 0xffff;
    let e = s16((c(dx) * s(ax)) >> 14);
    let t2 = (-at(s(dx), e)) & 0xffff;
    let ecx = (n0 * c(t2)) >> 14;
    let b_ = matvec(
        m,
        [
            s16(-((s(t1) * ecx) >> 14)),
            s16((((c(t2) * n1) >> 14) * c(t1)) >> 14),
            s16((s(t2) * n2) >> 14),
        ],
    );
    let e2 = (t2 + 0x4000) & 0xffff;
    let mut cv = matvec(
        m,
        [
            s16(-((((n0 * c(e2)) >> 14) * s(t1)) >> 14)),
            s16((((c(e2) * n1) >> 14) * c(t1)) >> 14),
            s16((s(e2) * n2) >> 14),
        ],
    );
    cv[0] = s16(cv[0] - idiv(vx * cv[2], vz));
    cv[1] = s16(cv[1] - idiv(vy * cv[2], vz));
    let (ac, bc, cc) = (a_, b_, cv);
    let r = (-s16(at(cv[1], cv[0]))) & 0xffff;
    let rz = matmul(&rot(b'z', r), &ID9);
    let cr = matvec(&rz, cv);
    let ar = matvec(&rz, a_);
    let br = matvec(&rz, b_);
    let psi = (at(br[1], ar[1]) + 0x4000) & 0xffff;
    let dlen = ((ar[0] * c(psi)) >> 14) + ((s(psi) * br[0]) >> 14);
    let d = [s16((c(r) * dlen) >> 14), s16((-s(r) * dlen) >> 14)];
    let b2 = (psi - 0x4000) & 0xffff;
    let ev = [
        s16(((ac[0] * c(b2)) >> 14) + ((bc[0] * s(b2)) >> 14)),
        s16(((ac[1] * c(b2)) >> 14) + ((bc[1] * s(b2)) >> 14)),
    ];
    let g = at(cr[0], s16(dlen));
    let (sg, cg) = (s(g), c(g));
    let fv = [
        s16(((d[0] * cg) >> 14) + ((cc[0] * sg) >> 14)),
        s16(((d[1] * cg) >> 14) + ((cc[1] * sg) >> 14)),
    ];
    let fz = s16((sg * cc[2]) >> 14);
    let gz = s16((cg * cc[2]) >> 14);
    let dl = at(fv[0], ev[0]);
    let (cd, sd) = (c(dl), s(dl));
    let e3 = (dl + 0x4000) & 0xffff;
    let _ = hi;
    let sh = s16(((((ev[1] * cd) >> 14) + ((fv[1] * sd) >> 14)) * rmax) >> 14);
    let rx = s16(((((cd * ev[0]) >> 14) + ((fv[0] * sd) >> 14)) * rmax) >> 14);
    let mut ry = s16(((((c(e3) * ev[1]) >> 14) + ((s(e3) * fv[1]) >> 14)) * rmax) >> 14);
    let dzdx = s16((((sd * fz) >> 14) * rmax) >> 14);
    let mut dzdy = s16((((s(e3) * fz) >> 14) * rmax) >> 14);
    if ry < 0 {
        ry = s16(-ry);
        dzdy = s16(-dzdy);
    }
    let mut zr = s16((rmax * gz) >> 14);
    if zr < 0 {
        zr = s16(-zr);
    }
    Setup { rx, ry, sh, dzdx, dzdy, zr }
}

/// RasterEllipsoid 0x2074b + column loop 0x34ac4 / 0x34b99. Returns pixels written.
#[allow(clippy::too_many_arguments)]
pub fn raster_ellipsoid(
    fb: &mut Frame,
    t: &Tables,
    f: i64,
    x: i64,
    y: i64,
    z: i64,
    p: &Setup,
    colour: u8,
    lighten: bool,
) -> usize {
    if z <= 0 {
        return 0;
    }
    let k = idiv(f >> 4, z);
    let ky = k - (k >> 3);
    let rx = (k * p.rx) >> 6;
    let ry = (p.ry * ky) >> 6;
    let sh = (p.sh * ky) >> 6;
    if ry < 4 || rx < 4 {
        return 0;
    }
    let mut ytop = (y - sh - ry + CY * 16) << 16;
    let ystep = idiv(sh << 20, rx);
    let vstep = idiv(0x400_0000, ry);
    let ustep = idiv(0x400_0000, rx);
    let xl = s16(x - rx + CX * 16);
    let dzx = idiv(p.dzdx << 20, rx);
    let dzy = idiv(p.dzdy << 20, ry);
    let ash = sh.abs();
    let ymin = ((y - ry - ash) >> 4) + CY;
    let ymax1 = ((y + ry + ash) >> 4) + CY + 1;
    let xmin = ((x - rx) >> 4) + CX;
    let xmax1 = ((x + rx) >> 4) + CX + 1;
    let mut zc = (z - p.dzdx - p.dzdy) << 16;
    if xmin >= CLIP.1 || xmax1 < CLIP.0 || ymin >= CLIP.3 || ymax1 < CLIP.2 {
        return 0;
    }
    let zr2 = 2 * p.zr;
    let f0 = 15 - (xl & 15);
    let mut u = (ustep * f0) >> 4;
    zc += (f0 * dzx) >> 4;
    let pal = &t.mappal[(colour as usize & 15) * 128..(colour as usize & 15) * 128 + 128];
    let shade = &t.shade.shade;
    let prof = &t.shade.prof;
    let mut drawn = 0;
    let mut col = xl >> 4;
    let xend = (xl + 2 * rx) >> 4;
    // columns left of the clip rect only advance the walk (same result as stepping one by one)
    if col < CLIP.0 && xend > CLIP.0 {
        let n = CLIP.0 - col;
        ytop += ystep * n;
        u += ustep * n;
        zc += dzx * n;
        col = CLIP.0;
    }
    while col < xend {
        if col >= CLIP.1 {
            break;
        }
        if col >= CLIP.0 {
            let yp = ytop >> 20;
            let g = 15 - ((ytop >> 16) & 15);
            let mut acc = ((vstep * g) >> 4) + ((u >> 16) << 23);
            let mut d = ((g * dzy) >> 4) + zc;
            let mut y0 = yp;
            let dd = CLIP.2 - yp;
            if dd > 0 {
                acc += vstep * dd;
                d += dzy * dd;
                y0 = CLIP.2;
            }
            let yend = s16(((ytop >> 16) + 2 * ry) >> 4).min(CLIP.3);
            let mut yy = y0;
            while yy < yend {
                let idx = acc >> 16;
                if (0..16384).contains(&idx) {
                    let e = shade[idx as usize];
                    if e & 0x80 == 0 {
                        let dep = s16((prof[idx as usize] as i64 * zr2 + d) >> 16) as i16;
                        let o = yy as usize * WIDTH + col as usize;
                        if dep <= fb.depth[o] {
                            if lighten {
                                fb.depth[o] = 0;
                                fb.colour[o] = t.light[fb.colour[o] as usize];
                            } else {
                                fb.depth[o] = dep;
                                fb.colour[o] = pal[e as usize & 127];
                            }
                            drawn += 1;
                        }
                    }
                }
                acc += vstep;
                d += dzy;
                yy += 1;
            }
        }
        ytop += ystep;
        u += ustep;
        zc += dzx;
        col += 1;
    }
    drawn
}

/// DrawEllipsoid 0x1a2e0 for one part (ProjectParts 0x19ed7 included).
pub fn draw_ellipsoid(fb: &mut Frame, t: &Tables, iv: &IView, p: &PartIn) -> usize {
    let v = iv.to_cam(p.centre);
    if v[2] < 0x80 {
        return 0;
    }
    let Some([x, y, z]) = iv.project(v) else {
        return 0;
    };
    let (rmax, n) = p.norm();
    if rmax == 0 {
        return 0;
    }
    let mv = view_matrix_for_part(&p.m, iv.ang);
    let s = ellipse_setup(t.atan, &mv, n, rmax, v[0], v[1], v[2]);
    raster_ellipsoid(fb, t, iv.f, x, y, z, &s, p.colour, p.flags & 2 != 0)
}

/// DrawParts' per-part dispatch (pass 2 = all detail levels): skip 0x0400, box if flag 1.
pub fn draw_part(fb: &mut Frame, t: &Tables, iv: &IView, p: &PartIn) -> usize {
    if p.flags & 0x0400 != 0 {
        return 0;
    }
    if p.flags & 1 != 0 {
        draw_box(fb, t, iv, p)
    } else {
        draw_ellipsoid(fb, t, iv, p)
    }
}

/// DrawBox 0x1a052: a cuboid of half extents VECTOR1 as 12 single-sided triangles.
pub fn draw_box(fb: &mut Frame, t: &Tables, iv: &IView, p: &PartIn) -> usize {
    let [dx, dy, dz] = p.v1;
    let corners = [
        [dx, dy, dz],
        [-dx, dy, dz],
        [dx, -dy, dz],
        [-dx, -dy, dz],
        [dx, dy, -dz],
        [-dx, dy, -dz],
        [dx, -dy, -dz],
        [-dx, -dy, -dz],
    ];
    let mut scr = [None; 8];
    for (k, c) in corners.iter().enumerate() {
        let w = matvec(&p.m, *c);
        let wp = [s16(w[0] + p.centre[0]), s16(w[1] + p.centre[1]), s16(w[2] + p.centre[2])];
        scr[k] = iv.world_to_screen(wp);
    }
    const T0: [usize; 12] = [0, 3, 4, 7, 4, 2, 5, 0, 7, 2, 7, 1];
    const T1: [usize; 12] = [2, 1, 5, 6, 6, 0, 4, 1, 3, 6, 5, 3];
    const T2: [usize; 12] = [1, 2, 6, 5, 0, 6, 1, 4, 6, 3, 3, 5];
    let mut n = 0;
    for k in 0..12 {
        let pt = |i: usize| scr[i].unwrap_or([0, 0, 0]);
        let flags = if k & 1 != 0 { 8 } else { 0 };
        n += draw_triangle(fb, t, pt(T0[k]), pt(T1[k]), pt(T2[k]), flags, p.colour, p.colour);
    }
    n
}

/// DrawTriangle 0x20f59. Points are (X16, Y16, z); z = 0 = not visible.
#[allow(clippy::too_many_arguments)]
pub fn draw_triangle(
    fb: &mut Frame,
    t: &Tables,
    p1: [i64; 3],
    p2: [i64; 3],
    p3: [i64; 3],
    flags: u16,
    front: u8,
    back: u8,
) -> usize {
    let ([x1, y1, z1], [x2, y2, z2], [x3, y3, z3]) = (p1, p2, p3);
    if z1 == 0 || z2 == 0 || z3 == 0 {
        return 0;
    }
    if (x1.min(x2).min(x3) >> 4) + CX >= 320 || (x1.max(x2).max(x3) >> 4) + CX < 0 {
        return 0;
    }
    if (y1.min(y2).min(y3) >> 4) + CY >= 200 || (y1.max(y2).max(y3) >> 4) + CY < 0 {
        return 0;
    }
    let (a6, a2, am2) = (x1 - x3, y1 - y3, z1 - z3);
    let (am6, dy2, dz2) = (x2 - x3, y2 - y3, z2 - z3);
    let (mut nx, mut ny, mut nz) = (a2 * dz2 - am2 * dy2, -(a6 * dz2 - am6 * am2), a6 * dy2 - am6 * a2);
    let colour = if nz > 0 {
        front
    } else if flags & 1 != 0 {
        nx = -nx;
        ny = -ny;
        nz = -nz;
        back
    } else {
        return 0;
    };
    for which in 0..3 {
        loop {
            let v = [nx, ny, nz][which];
            if (-0x4000..=0x4000).contains(&v) {
                break;
            }
            nx >>= 1;
            ny >>= 1;
            nz >>= 1;
        }
    }
    let mut w = [s16(nx), s16(ny), s16(nz)];
    let a = t.atan.atan2(w[0], w[2]);
    if a != 0 {
        w = matvec(&rot(b'y', (-a) & 0xffff), w);
    }
    let b = t.atan.atan2(s16(-w[1]), w[2]);
    if b != 0 {
        w = matvec(&rot(b'x', (-b) & 0xffff), w);
    }
    let (uu, vv) = if w[2] != 0 {
        (
            (idiv((-nx) << 6, w[2]) + 64).clamp(0, 127),
            (idiv((-ny) << 6, w[2]) + 64).clamp(0, 127),
        )
    } else {
        (64, 64)
    };
    let pix = t.mappal[(colour as usize & 15) * 128 + (t.shade.shade[(vv * 128 + uu) as usize] & 0x7f) as usize];
    let (a_, b_, c_) = if x2 < x1 {
        if x2 > x3 {
            (p3, p2, p1)
        } else if x1 > x3 {
            (p2, p3, p1)
        } else {
            (p2, p1, p3)
        }
    } else if x2 < x3 {
        (p1, p2, p3)
    } else if x1 < x3 {
        (p1, p3, p2)
    } else {
        (p3, p1, p2)
    };
    let ([xa, ya, za], [xb, yb, zb], [xc, yc, zc]) = (a_, b_, c_);
    let (dab, dac, dbc) = (xb - xa, xc - xa, xc - xb);
    let n1 = (xb >> 4) - (xa >> 4);
    let n = (xc >> 4) - (xa >> 4);
    let mut zab = 0;
    let sab = if dab != 0 {
        zab = idiv((zb - za) << 20, dab);
        idiv((yb - ya) << 16, dab)
    } else if ya < yb {
        0x7fff_ffff
    } else {
        -0x7fff_ffff
    };
    let (mut sac, mut zac, mut sbc, mut zbc) = (0, 0, 0, 0);
    if dac != 0 {
        sac = idiv((yc - ya) << 16, dac);
        zac = idiv((zc - za) << 20, dac);
    }
    if dbc != 0 {
        sbc = idiv((yc - yb) << 16, dbc);
        zbc = idiv((zc - zb) << 20, dbc);
    }
    let h = (((sac * dab) >> 16) + ya - yb) >> 4;
    let e = za + ((dab * zac) >> 20) - zb;
    let dzy = if h != 0 { idiv(e << 16, h) } else { 0 };
    let mut yt_ = (ya << 12) + (CY << 16);
    let mut yb_ = yt_;
    let mut zt = za << 16;
    let mut col = (xa >> 4) + CX;
    let f = 15 - (xa & 15);
    let mut drawn = 0;
    let mut column = |fb: &mut Frame, col: i64, yt_: i64, yb_: i64, zt: i64| {
        let mut yt = yt_ >> 16;
        let mut d = zt + (((15 - (yt & 15)) * dzy) >> 4);
        if CLIP.2 - yt > 0 {
            d += (CLIP.2 - yt) * dzy;
            yt = CLIP.2;
        }
        let yb = (yb_ >> 16).min(CLIP.3);
        let mut y = yt;
        while y < yb {
            let dep = s16(d >> 16) as i16;
            let o = y as usize * WIDTH + col as usize;
            if dep <= fb.depth[o] {
                fb.depth[o] = dep;
                fb.colour[o] = pix;
                drawn += 1;
            }
            d += dzy;
            y += 1;
        }
    };
    let steps1 = if sab > sac {
        yt_ += (sac * f) >> 4;
        zt += (f * zac) >> 4;
        yb_ += (sab * f) >> 4;
        (sac, zac, sab)
    } else {
        yt_ += (sab * f) >> 4;
        zt += (f * zab) >> 4;
        yb_ += (sac * f) >> 4;
        (sab, zab, sac)
    };
    let mut i = 0;
    while i < n1 {
        if col >= CLIP.1 {
            break;
        }
        if col >= CLIP.0 {
            column(fb, col, yt_, yb_, zt);
        }
        yt_ += steps1.0;
        zt += steps1.1;
        yb_ += steps1.2;
        i += 1;
        col += 1;
    }
    let f2 = 15 - (xb & 15);
    let steps2 = if sab > sac {
        yb_ = (yb << 12) + (CY << 16) + ((f2 * sbc) >> 4);
        (sac, zac, sbc)
    } else {
        yt_ = (yb << 12) + (CY << 16) + ((sbc * f2) >> 4);
        zt = (zb << 16) + ((f2 * zbc) >> 4);
        (sbc, zbc, sac)
    };
    while i < n {
        if col >= CLIP.1 {
            break;
        }
        if col >= CLIP.0 {
            column(fb, col, yt_, yb_, zt);
        }
        yt_ += steps2.0;
        zt += steps2.1;
        yb_ += steps2.2;
        i += 1;
        col += 1;
    }
    drawn
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::{build_light_table, build_map_palette};
    use ecstatica_formats::fant::Camera;

    fn iview() -> IView {
        IView::from_camera(&Camera { x: 0, y: 0, z: 0, ax: 0, ay: 0, az: 0, f: 800 })
    }

    fn sphere(z: i64, r: i64, colour: u8) -> PartIn {
        PartIn { m: ID9, centre: [0, 0, z], v1: [r, r, r], colour, flags: 0 }
    }

    fn with_tables(f: impl FnOnce(&Tables)) {
        let shade = ShadeMap::synthetic();
        let mappal = build_map_palette();
        let light = build_light_table();
        let atan = Atan::new();
        f(&Tables { shade: &shade, mappal: &mappal, light: &light, atan: &atan });
    }

    #[test]
    fn sphere_setup_is_round() {
        let at = Atan::new();
        let (rmax, n) = sphere(2000, 100, 3).norm();
        let s = ellipse_setup(&at, &ID9, n, rmax, 0, 0, 2000);
        assert!((s.rx - 100).abs() <= 1 && (s.ry - 100).abs() <= 1, "{s:?}");
        assert!(s.sh.abs() <= 1 && (s.zr - 100).abs() <= 1, "{s:?}");
    }

    #[test]
    fn depth_ordering() {
        with_tables(|t| {
            let v = iview();
            let mut fb = Frame::new();
            assert!(draw_part(&mut fb, t, &v, &sphere(1500, 100, 5)) > 0);
            let near_px = fb.colour[100 * WIDTH + 160];
            draw_part(&mut fb, t, &v, &sphere(3000, 300, 13));
            assert_eq!(fb.colour[100 * WIDTH + 160], near_px);
            let z = fb.depth[100 * WIDTH + 160];
            assert!((z as i32 - 1400).abs() < 6, "{z}");
            let mut fb = Frame::new();
            fb.depth.fill(1000);
            assert_eq!(draw_part(&mut fb, t, &v, &sphere(1500, 100, 5)), 0);
        });
    }

    #[test]
    fn triangle_and_box_fill() {
        with_tables(|t| {
            let mut fb = Frame::new();
            // counter-clockwise in screen space with y down: nz > 0 → front
            let p = |x: i64, y: i64| [(x - 160) * 16, (y - 100) * 16, 100];
            let n = draw_triangle(&mut fb, t, p(10, 10), p(10, 30), p(30, 10), 0, 7, 7)
                + draw_triangle(&mut fb, t, p(10, 10), p(30, 10), p(10, 30), 0, 7, 7);
            assert!((150..=260).contains(&n), "{n}");
            let v = iview();
            let mut fb = Frame::new();
            let b = PartIn { m: ID9, centre: [0, 0, 2000], v1: [100, 100, 100], colour: 5, flags: 1 };
            assert!(draw_part(&mut fb, t, &v, &b) > 100);
            // huge / degenerate inputs do not panic
            let big = PartIn { m: ID9, centre: [0, 0, 200], v1: [30000, 30000, 30000], colour: 5, flags: 0 };
            draw_part(&mut fb, t, &v, &big);
            draw_part(&mut fb, t, &v, &PartIn { v1: [0, 0, 0], ..big });
            draw_part(&mut fb, t, &v, &PartIn { flags: 1, ..big });
        });
    }
}
