#!/usr/bin/env python3
"""Bit-exact reference of the Ecstatica (ECST8MEG) ellipsoid pipeline.

Transcribed from: DrawEllipsoid 0x1a2e0, Project 0x18668, EllipseSetup 0x21cca,
RasterEllipsoid 0x2074b and the column loops 0x34ac4 (colour) / 0x34b99 (lighten).
See docs/re/02-ellipsoid-raster.md (rev 3) for the prose version.

All arithmetic mimics 32-bit x86: `>>` on Python ints == SAR, idiv() truncates toward
zero, s16() is the store of a 16-bit register.
"""
import math, struct, sys, os

def s16(x):
    return ((x + 0x8000) & 0xFFFF) - 0x8000

def idiv(a, b):
    q = abs(a) // abs(b)
    return q if (a >= 0) == (b > 0) else -q

# ---------------------------------------------------------------- tables
class Tables:
    """sin/cos (int16 x256), atan byte tables, SHADE/PROF, MAPPAL, LIGHT.
    Loaded from a live memory dump if given (exact), else rebuilt."""
    def __init__(self, dump_dir=None, shademap=None):
        self.sin = [round(math.sin(2 * math.pi * i / 256) * 16384) for i in range(256)]
        self.cos = [round(math.cos(2 * math.pi * i / 256) * 16384) for i in range(256)]
        self.at_lo = None; self.at_hi = None
        if dump_dir and os.path.exists(os.path.join(dump_dir, 'trig.bin')):
            b = open(os.path.join(dump_dir, 'trig.bin'), 'rb').read()
            self.sin = list(struct.unpack('<256h', b[0:512]))
            self.cos = list(struct.unpack('<256h', b[512:1024]))
        if dump_dir and os.path.exists(os.path.join(dump_dir, 'atan.bin')):
            b = open(os.path.join(dump_dir, 'atan.bin'), 'rb').read()   # 0x47bfe..0x47efe
            self.at_hi = list(struct.unpack('<256b', b[0:256]))       # 0x47bfe, index r>>6
            self.at_lo = list(struct.unpack('<256b', b[512:768]))     # 0x47dfe, index r>>2
        if self.at_lo is None:   # approximation: angle byte of atan(r/256)
            self.at_lo = [round(math.atan((i << 2) / 256) * 128 / math.pi) for i in range(256)]
            self.at_hi = [round(math.atan((i << 6) / 256) * 128 / math.pi) for i in range(256)]
        if shademap is None:
            shademap = os.path.join(os.path.dirname(__file__), '..', 'work', 'iso', 'SHADEMAP.DAT')
        b = open(shademap, 'rb').read()
        self.shade = bytes(b[i * 3] for i in range(16384))
        self.prof = [struct.unpack('>h', b[i * 3 + 1:i * 3 + 3])[0] for i in range(16384)]
        ramps = [(0,0),(1,80),(1,48),(1,0),(2,48),(2,0),(3,48),(3,0),(4,48),(4,0),(5,48),(5,0),(6,48),(6,0),(7,48),(7,0)]
        self.mappal = []
        for ramp, bias in ramps:
            row = []
            for s in range(128):
                t = s // 2 + 63 - bias
                row.append(ramp * 32 + (t >> 2) if 0 <= t <= 127 else 0)
            self.mappal.append(row)
        self.light = [0x61] + [((i & 0xe0) + 31) if (i & 31) > 29 else i + 2 for i in range(1, 256)]

    def atan2(self, a, b):
        """Atan2 0x21a22(eax=a, edx=b): u16 angle (256 steps) whose sine ~ a, cosine ~ b."""
        a = s16(a); b = s16(b)
        def mag(a, b):            # a > 0, b > 0 -> (byte or None, special)
            r = idiv(a << 8, b)
            if r < 0x400: return self.at_lo[r >> 2], None
            if r < 0x4000: return self.at_hi[r >> 6], None
            return None, r
        if a > 0:
            if b > 0:
                v, r = mag(a, b)
                if v is None: return 0x3f00 if r < 0x5200 else 0x4000
                return (v << 8) & 0xFFFF
            if b == 0: return 0x4000
            v, r = mag(a, -b)
            if v is None: return 0x4100 if r < 0x5200 else 0x4000
            return ((-v - 0x80) << 8) & 0xFFFF
        a = -a
        if b > 0:
            v, r = mag(a, b) if a else (self.at_lo[0], None)
            if v is None: return 0xc100 if r < 0x5200 else 0xc000
            return ((-v) << 8) & 0xFFFF
        if b == 0: return 0xc000
        v, r = mag(a, -b) if a else (self.at_lo[0], None)
        if v is None: return 0xbf00 if r < 0x5200 else 0xc000
        return ((v - 0x80) << 8) & 0xFFFF

def matvec(m, v):
    return [s16((m[3*i]*v[0] + m[3*i+1]*v[1] + m[3*i+2]*v[2]) >> 14) for i in range(3)]

def matmul(a, b):
    return [s16(sum(a[3*i+k]*b[3*k+j] for k in range(3)) >> 14) for i in range(3) for j in range(3)]

def rot(T, axis, ang):
    i = (ang & 0xFFFF) >> 8; c = T.cos[i]; s = T.sin[i]
    if axis == 'x': return [0x4000,0,0, 0,c,s16(-s), 0,s,c]
    if axis == 'y': return [c,0,s, 0,0x4000,0, s16(-s),0,c]
    return [c,s16(-s),0, s,c,0, 0,0,0x4000]

def view_matrix_for_part(T, M, cam_ang):
    """DrawEllipsoid 0x1a327: Mv = Rz(az)·(Rx(ax)·(Ry(ay)·M)), each step >>14, zero angles skipped."""
    ax, ay, az = cam_ang
    for axis, a in (('y', ay), ('x', ax), ('z', az)):
        if a & 0xFFFF:
            M = matmul(rot(T, axis, a), M)
    return M

def project(F, v):
    """Project 0x18668 on (x,y,z) camera space; returns (X16, Y16, z) or None (z set 0)."""
    x, y, z = v
    if z < 0x80: return None
    k = idiv(F, z); ky = k - (k >> 3)
    X = (k * x) >> 10
    if abs(X) >= 0x7fff: return None
    Y = (ky * y) >> 10
    if abs(Y) >= 0x7fff: return None
    return s16(X), s16(Y), z

def ellipse_setup(T, Mv, n, rmax, vx, vy, vz):
    """EllipseSetup 0x21cca. Mv = part+0x32 (V·M), n = (+0xd2,+0xd4,+0xd6), rmax = +0xd0,
    (vx,vy,vz) = camera-space centre (+0x126, +0x128, +0x96).
    Returns dict rx(+0xd8) ry(+0xda) sh(+0xdc) dzdx(+0x120) dzdy(+0x122) zr(+0x124)."""
    S, C = T.sin, T.cos
    m = Mv; n0, n1, n2 = n
    hi = lambda a: (a & 0xFFFF) >> 8
    # A: conjugate radius lying in the screen plane (A.z = 0)
    t1 = (-T.atan2(s16((m[6]*n0) >> 14), s16((m[7]*n1) >> 14))) & 0xFFFF
    A = matvec(m, [s16((C[hi(t1)]*n0) >> 14), s16((S[hi(t1)]*n1) >> 14), 0])
    c1 = (-T.atan2(s16((m[7]*n1) >> 14), s16((m[8]*n2) >> 14))) & 0xFFFF
    d1 = (-T.atan2(s16((m[6]*n0) >> 14), s16((m[8]*n2) >> 14))) & 0xFFFF
    if ((t1 + 0x2000) & 0x7fff) < 0x4000:
        ax_ = (0x4000 + t1) & 0xFFFF; dx_ = c1
    else:
        ax_ = (0x8000 + t1) & 0xFFFF; dx_ = d1
    dx_ = (-dx_) & 0xFFFF
    e = s16((C[hi(dx_)] * S[hi(ax_)]) >> 14)
    t2 = (-T.atan2(S[hi(dx_)], e)) & 0xFFFF
    # B: second conjugate radius (B.z ~ 0), C: the third one
    ecx = (n0 * C[hi(t2)]) >> 14
    B = matvec(m, [s16(-((S[hi(t1)] * ecx) >> 14)),
                   s16((((C[hi(t2)] * n1) >> 14) * C[hi(t1)]) >> 14),
                   s16((S[hi(t2)] * n2) >> 14)])
    e2 = hi(t2 + 0x4000)
    Cv = matvec(m, [s16(-((((n0 * C[e2]) >> 14) * S[hi(t1)]) >> 14)),
                    s16((((C[e2] * n1) >> 14) * C[hi(t1)]) >> 14),
                    s16((S[e2] * n2) >> 14)])
    # project C along the view ray through the centre onto the z=0 plane
    Cv[0] = s16(Cv[0] - idiv(vx * Cv[2], vz))
    Cv[1] = s16(Cv[1] - idiv(vy * Cv[2], vz))
    Ac, Bc, Cc = list(A), list(B), list(Cv)
    # rotate so that C lies on +x (the ==0x8000 test in the code can never succeed)
    r = (-s16(T.atan2(Cv[1], Cv[0]))) & 0xFFFF
    Rz = matmul(rot(T, 'z', r), [0x4000,0,0, 0,0x4000,0, 0,0,0x4000])
    Cr = matvec(Rz, Cv); Ar = matvec(Rz, A); Br = matvec(Rz, B)
    psi = (T.atan2(Br[1], Ar[1]) + 0x4000) & 0xFFFF
    i = hi(psi)
    dlen = ((Ar[0] * C[i]) >> 14) + ((S[i] * Br[0]) >> 14)        # D = A cos psi + B sin psi (on the C line)
    D = [s16((C[hi(r)] * dlen) >> 14), s16((-S[hi(r)] * dlen) >> 14), 0]
    i = hi(psi - 0x4000)
    E = [s16(((Ac[0] * C[i]) >> 14) + ((Bc[0] * S[i]) >> 14)),
         s16(((Ac[1] * C[i]) >> 14) + ((Bc[1] * S[i]) >> 14))]
    g = T.atan2(Cr[0], s16(dlen))
    sg, cg = S[hi(g)], C[hi(g)]
    Fv = [s16(((D[0] * cg) >> 14) + ((Cc[0] * sg) >> 14)),
          s16(((D[1] * cg) >> 14) + ((Cc[1] * sg) >> 14))]
    Fz = s16((sg * Cc[2]) >> 14)
    Gz = s16((cg * Cc[2]) >> 14)
    dl = T.atan2(Fv[0], E[0])
    cd, sd = C[hi(dl)], S[hi(dl)]
    sh = s16(((((E[1] * cd) >> 14) + ((Fv[1] * sd) >> 14)) * rmax) >> 14)
    rx = s16(((((cd * E[0]) >> 14) + ((Fv[0] * sd) >> 14)) * rmax) >> 14)
    e3 = hi(dl + 0x4000)
    ry = s16(((((C[e3] * E[1]) >> 14) + ((S[e3] * Fv[1]) >> 14)) * rmax) >> 14)
    dzdx = s16((((sd * Fz) >> 14) * rmax) >> 14)
    dzdy = s16((((S[e3] * Fz) >> 14) * rmax) >> 14)
    if ry < 0: ry = s16(-ry); dzdy = s16(-dzdy)
    zr = s16((rmax * Gz) >> 14)
    if zr < 0: zr = s16(-zr)
    return dict(rx=rx, ry=ry, sh=sh, dzdx=dzdx, dzdy=dzdy, zr=zr)

CLIP = (0, 320, 0, 200)          # bf820 xmin, bf824 xmax(excl), bf828 ymin, bf82c ymax(excl)
CX, CY = 160, 100                # bf814, bf810

def raster_ellipsoid(T, F, X, Y, z, p, colour, screen, zbuf, lighten=False, rect=None):
    """RasterEllipsoid 0x2074b + column loop 0x34ac4 / 0x34b99.
    screen: bytearray 320*200 palette indices; zbuf: list of int16 320*200 (smaller = nearer)."""
    k = idiv(F >> 4, z); ky = k - (k >> 3)
    RX = (k * p['rx']) >> 6
    RY = (ry_ := (p['ry'] * ky)) >> 6
    SH = (p['sh'] * ky) >> 6
    if RY < 4 or RX < 4: return 0
    ytop = (Y - SH - RY + CY * 16) << 16                     # [ebp-0x44] 12.20: y16 << 16
    ystep = idiv(SH << 20, RX)                              # per column
    vstep = idiv(0x4000000, RY)                             # table column per pixel row (16.16)
    ustep = idiv(0x4000000, RX)                             # table row per pixel column (16.16)
    xl = s16(X - RX + CX * 16)                              # left edge, 1/16 px
    dzx = idiv(p['dzdx'] << 20, RX)
    dzy = idiv(p['dzdy'] << 20, RY)
    ash = abs(SH)
    ymin = ((Y - RY - ash) >> 4) + CY; ymax1 = ((Y + RY + ash) >> 4) + CY + 1
    xmin = ((X - RX) >> 4) + CX; xmax1 = ((X + RX) >> 4) + CX + 1
    zc = (z - p['dzdx'] - p['dzdy']) << 16                  # depth at the (a=-1,b=-1) corner, 16.16
    if xmin >= CLIP[1] or xmax1 < CLIP[0] or ymin >= CLIP[3] or ymax1 < CLIP[2]: return 0
    zr2 = 2 * p['zr']
    f = 15 - (xl & 0xf)
    u = (ustep * f) >> 4
    zc += (f * dzx) >> 4
    pal = T.mappal[colour & 15]
    drawn = 0
    col = xl >> 4
    xend = (xl + 2 * RX) >> 4
    while col < xend:
        if col >= CLIP[1]: break
        if col >= CLIP[0]:
            yp = ytop >> 20
            g = 15 - ((ytop >> 16) & 0xf)
            v = (vstep * g) >> 4
            acc = v + ((u >> 16) << 23)
            d = ((g * dzy) >> 4) + zc
            y0 = yp
            dd = CLIP[2] - yp
            if dd > 0:
                acc += vstep * dd; d += dzy * dd; y0 = CLIP[2]
            yend = s16(((ytop >> 16) + 2 * RY) >> 4)
            if yend > CLIP[3]: yend = CLIP[3]
            for y in range(y0, yend):
                idx = acc >> 16
                e = T.shade[idx]
                if not e & 0x80:
                    dep = s16((T.prof[idx] * zr2 + d) >> 16)
                    o = y * 320 + col
                    if dep <= zbuf[o]:
                        if lighten:
                            zbuf[o] = 0; screen[o] = T.light[screen[o]]
                        else:
                            zbuf[o] = dep; screen[o] = pal[e]
                        drawn += 1
                acc += vstep; d += dzy
        ytop += ystep; u += ustep; zc += dzx
        col += 1
    return drawn

# ---------------------------------------------------------------- view files / palette
def decode_view(path):
    """views\\NNNN.RAW -> (colour bytes 64000, depth list 64000 int16 with the x4 applied)."""
    b = open(path, 'rb').read()
    la, lb = struct.unpack_from('<II', b, 2)
    col = bytearray(64000); dep = [0] * 64000
    p, end, o, last = 10, 10 + la, 0, 0
    while p < end and o < 64000:
        c = b[p]; p += 1; n = c >> 2; mode = c & 3
        if n == 0: break
        if mode == 0:
            while n > 0:
                v = b[p]; p += 1
                for d in (v & 15, v >> 4):
                    if n == 0: break
                    if d & 8: d -= 16
                    last = (last + d) & 255; col[o] = last; o += 1; n -= 1
        elif mode == 2:
            for _ in range(n): last = b[p]; p += 1; col[o] = last; o += 1
        else:
            last = b[p]; p += 1
            for _ in range(n): col[o] = last; o += 1
    p, end, o, last = 10 + la, 10 + la + lb, 0, 0
    while p < end and o < 64000:
        c = b[p]; p += 1; n = c >> 2; mode = c & 3
        if n == 0: break
        if mode == 0:
            while n > 0:
                v = b[p]; p += 1
                for d in (v & 15, v >> 4):
                    if n == 0: break
                    if d & 8: d -= 16
                    last = (last + (d << 2)) & 0xffff; dep[o] = last; o += 1; n -= 1
        elif mode == 1:
            for _ in range(n):
                d = b[p]; p += 1
                if d & 0x80: d -= 256
                last = (last + (d << 2)) & 0xffff; dep[o] = last; o += 1
        elif mode == 2:
            for _ in range(n):
                last = ((b[p] | (b[p+1] << 8)) << 2) & 0xffff; p += 2; dep[o] = last; o += 1
        else:
            last = ((b[p] | (b[p+1] << 8)) << 2) & 0xffff; p += 2
            for _ in range(n): dep[o] = last; o += 1
    return col, [s16(x) for x in dep]

def palette(path=None):
    path = path or os.path.join(os.path.dirname(__file__), '..', 'work', 'iso', 'TITLE_S.RAW')
    return open(path, 'rb').read()[32:800]

# ---------------------------------------------------------------- driver: live part dump
def draw_dumped_thing(T, F, parts, screen, zbuf):
    """parts: list of dicts with the raw part words (see raster-check/render_live.py)."""
    for q in parts:
        fl = q['flags']
        if fl & 0x0400: continue
        if q['vz'] == 0: continue
        pr = project(F, (q['vx'], q['vy'], q['vz']))
        if pr is None: continue
        X, Y, z = pr
        p = ellipse_setup(T, q['Mv'], q['n'], q['rmax'], q['vx'], q['vy'], q['vz'])
        raster_ellipsoid(T, F, X, Y, z, p, q['colour'], screen, zbuf, lighten=bool(fl & 2))

# ---------------------------------------------------------------- DrawTriangle 0x20f59
def draw_triangle(T, P1, P2, P3, flags, front, back, screen, zbuf, clip=CLIP):
    """P* = (X16, Y16, z) projected points (point+0x16). Returns pixels written."""
    (x1, y1, z1), (x2, y2, z2), (x3, y3, z3) = P1, P2, P3
    if z1 == 0 or z2 == 0 or z3 == 0: return 0
    if (min(x1,x2,x3) >> 4) + CX >= 320 or (max(x1,x2,x3) >> 4) + CX < 0: return 0
    if (min(y1,y2,y3) >> 4) + CY >= 200 or (max(y1,y2,y3) >> 4) + CY < 0: return 0
    a6, a2, am2 = x1 - x3, y1 - y3, z1 - z3
    am6, dy2, dz2 = x2 - x3, y2 - y3, z2 - z3
    nx = a2 * dz2 - am2 * dy2
    ny = -(a6 * dz2 - am6 * am2)
    nz = a6 * dy2 - am6 * a2
    if nz > 0: colour = front
    elif flags & 1: nx, ny, nz = -nx, -ny, -nz; colour = back
    else: return 0
    for which in range(3):
        while True:
            v = (nx, ny, nz)[which]
            if -0x4000 <= v <= 0x4000: break
            nx >>= 1; ny >>= 1; nz >>= 1
    w = [s16(nx), s16(ny), s16(nz)]
    a = T.atan2(w[0], w[2])
    if a: w = matvec(rot(T, 'y', (-a) & 0xFFFF), w)
    b = T.atan2(s16(-w[1]), w[2])
    if b: w = matvec(rot(T, 'x', (-b) & 0xFFFF), w)
    if w[2]:
        uu = min(127, max(0, idiv((-nx) << 6, w[2]) + 64))
        vv = min(127, max(0, idiv((-ny) << 6, w[2]) + 64))
    else:
        uu = vv = 64
    pix = T.mappal[colour & 15][T.shade[vv * 128 + uu] & 0x7f]
    if x2 < x1:
        A, B, C = (P3, P2, P1) if x2 > x3 else ((P2, P3, P1) if x1 > x3 else (P2, P1, P3))
    else:
        A, B, C = (P1, P2, P3) if x2 < x3 else ((P1, P3, P2) if x1 < x3 else (P3, P1, P2))
    (xa, ya, za), (xb, yb, zb), (xc, yc, zc) = A, B, C
    dAB, dAC, dBC = xb - xa, xc - xa, xc - xb
    n1 = (xb >> 4) - (xa >> 4); n = (xc >> 4) - (xa >> 4)
    zAB = 0
    if dAB:
        sAB = idiv((yb - ya) << 16, dAB); zAB = idiv((zb - za) << 20, dAB)
    else:
        sAB = 0x7fffffff if ya < yb else -0x7fffffff
    sAC = zAC = sBC = zBC = 0
    if dAC: sAC = idiv((yc - ya) << 16, dAC); zAC = idiv((zc - za) << 20, dAC)
    if dBC: sBC = idiv((yc - yb) << 16, dBC); zBC = idiv((zc - zb) << 20, dBC)
    h = (((sAC * dAB) >> 16) + ya - yb) >> 4
    e = za + ((dAB * zAC) >> 20) - zb
    dzy = idiv(e << 16, h) if h else 0
    yT = yBo = (ya << 12) + (CY << 16)
    zT = za << 16
    col = (xa >> 4) + CX
    f = 15 - (xa & 15)
    drawn = 0
    def column(col, yT, yBo, zT):
        nonlocal drawn
        yt = yT >> 16
        d = zT + (((15 - (yt & 15)) * dzy) >> 4)
        if clip[2] - yt > 0: d += (clip[2] - yt) * dzy; yt = clip[2]
        yb_ = min(yBo >> 16, clip[3])
        for y in range(yt, yb_):
            dep = s16(d >> 16); o = y * 320 + col
            if dep <= zbuf[o]:
                zbuf[o] = dep; screen[o] = pix; drawn += 1
            d += dzy
    if sAB > sAC:
        yT += (sAC * f) >> 4; zT += (f * zAC) >> 4; yBo += (sAB * f) >> 4
        steps1 = (sAC, zAC, sAB)
    else:
        yT += (sAB * f) >> 4; zT += (f * zAB) >> 4; yBo += (sAC * f) >> 4
        steps1 = (sAB, zAB, sAC)
    i = 0
    while i < n1:
        if col >= clip[1]: break
        if col >= clip[0]: column(col, yT, yBo, zT)
        yT += steps1[0]; zT += steps1[1]; yBo += steps1[2]; i += 1; col += 1
    f2 = 15 - (xb & 15)
    if sAB > sAC:
        yBo = (yb << 12) + (CY << 16) + ((f2 * sBC) >> 4)
        steps2 = (sAC, zAC, sBC)
    else:
        yT = (yb << 12) + (CY << 16) + ((sBC * f2) >> 4)
        zT = (zb << 16) + ((f2 * zBC) >> 4)
        steps2 = (sBC, zBC, sAC)
    while i < n:
        if col >= clip[1]: break
        if col >= clip[0]: column(col, yT, yBo, zT)
        yT += steps2[0]; zT += steps2[1]; yBo += steps2[2]; i += 1; col += 1
    return drawn
