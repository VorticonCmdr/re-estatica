# 02 · Ellipsoid rasteriser, shading tables, boxes, triangles

Confidence: **rev 3 — the whole ellipsoid path (draw order, view matrix, projection, EllipseSetup,
RasterEllipsoid, column loop) is verified bit-exact live**: a Python port (`re/tools/raster_ref.py`) fed with
the 43 hero parts dumped from DOSBox reproduces the stored setup values of all 43 parts, the whole 320×200
z-buffer and the whole drawn VRAM page (64000/64000 palette indices) of the same frame (see "Verification").
Triangles/boxes: rev 3 transcription below, **verified bit-exact live in rev 5** (see end of file).
VA = Ghidra address (file offset in ecst8.bin = VA − 0x10000).

Arithmetic conventions for everything below: 32-bit two's complement; `>>` = arithmetic shift (SAR, floor);
`/` = x86 IDIV (truncate toward zero); `s16(x)` = keep the low 16 bits as signed (a store to a 16-bit
variable). Angles are u16; table index = `angle >> 8`. Matrices 1.14, `MatVec`/`MatMul` sum the three
products in 32 bits and then `>> 14` once (0x34f1d / 0x34d96).

## Per-frame draw order (GameFrame 0x1cf59 → DrawThings 0x176eb) — rev 3
```
for thing in display list (head [0xb86ec], next = thing+0x4c):
    if !(thing.flags & 0x0008) or (thing.flags & 0x0800): continue
    if [0x454da] and thing == hero: continue
    allocate dirty rect (thing+0xde → 8-byte {x0,x1,y0,y1} in 0xb8750 + page·0x320, init 0x7fff/0x8001)
    ProjectParts(thing)    0x19b5f   recursive over the part tree (+0x1e first child, +0xc8 sibling)
    DrawParts(thing)       0x19d6f   flat list: first = thing+0x1e, next = part+0x4c  (ADD_PART order)
    DrawTriangles(thing)   0x19dfb   list thing+0xd2, next = tri+0x1a
```
**No sorting** of things, parts or triangles: draw order is display-list order, then part list order; the
z-buffer test `depth <= zbuf` (ties: later wins) resolves everything.

DrawParts filters (per part, flags = part+2):
```
skip if flags & 0x0400
if [0x45254] and ![0x4527d]: skip unless flags & 0x2000
pass = [0x45279]  (detail level; 2 in the live session = all parts)
  pass 0: skip if flags & 0x1800      pass 1: skip if flags & 0x1000      pass 2: draw everything
draw: flags & 1 ? DrawBox(part) : DrawEllipsoid(part)
```
**Correction (rev 3):** flags 0x0800/0x1000 are *detail-level* bits (parts omitted at low/medium detail), not
"held/alternative parts". In the live game [0x45279] = 2, and 30 of the hero's 43 parts carry 0x1000 — all are
drawn. A reimplementation should use pass 2.
Triangles: pass 0 skips tri.flags & 6, pass 1 skips tri.flags & 4, pass 2 draws all.

Target page/z-buffer: if `thing.flags & 0x0400` (BACKGROUND) and not in editor mode → page 2 + z-buffer
0x6d578; otherwise back page `1 − [0x450c8]` + z-buffer 0x4e178. Pages: [0x4e160 + 4·page] = 0xa0000,
0xa4b00, 0xa9600 (Mode X plane offsets). Clip rect globals: [0xbf820] xmin=0, [0xbf824] xmax=320 (exclusive),
[0xbf828] ymin=0, [0xbf82c] ymax=200, centre [0xbf814]=160, [0xbf810]=100.

## ProjectParts per part — 0x19ed7 (rev 3)
```
part.v[0..2] (+0x92) = MatVec(V, centreW(+0x80) − CamPos)      # int16 wrap subtraction, V = 0xb8708
if part.v.z < 0x80: part.v.z = 0                                  # culled
part.vx(+0x126) = part.v.x ; part.vy(+0x128) = part.v.y           # camera-space copy kept for EllipseSetup
for pt in part.points (+0x11c, next +0x26): WorldToScreen(pt+0x16, pt+0x10)   # (X16,Y16,z) of points
```

## DrawEllipsoid 0x1a2e0 (rev 3, exact)
```
if part.v.z != 0: Project(&part.v)              # 0x18668, in place: v.x,v.y become X16,Y16 (01)
if part.v.z == 0: return
Mv = part.M (+6)                                # copy into +0x32
if CamAng.y: Mv = Ry(CamAng.y)·Mv               # 0x17e07 = pre-multiply, MatMul >>14 each step
if CamAng.x: Mv = Rx(CamAng.x)·Mv               # 0x17dbd
if CamAng.z: Mv = Rz(CamAng.z)·Mv               # 0x17e26
EllipseSetup(part)                               # 0x21cca
RasterEllipsoid(part, page)                      # 0x2074b
```
Note the three separate products (each truncated) — **not** `V·M` with the stored V: verified live, the
sequential product equals the stored +0x32 for all 43 parts while `MatMul(V, M)` differs in the last bits.
Zero angles are skipped (no multiplication by an identity).

## EllipseSetup 0x21cca — exact transcription (rev 3, verified bit-exact on 43/43 parts)
Inputs: `m = Mv` (+0x32, row-major m0..m8), `n0,n1,n2` = +0xd2,+0xd4,+0xd6 (half-axes/rmax, 1.14),
`rmax` = +0xd0, `vx,vy` = +0x126,+0x128, `vz` = +0x96. `S[i], C[i]` = SinTab/CosTab, `hi(a) = (a & 0xffff) >> 8`.
Atan2(a, b) = 0x21a22 (see below; `a` ~ sine, `b` ~ cosine).
```
# 1. conjugate semi-axis A in the screen plane (A.z = 0)
t1 = −Atan2(s16(m6·n0 >> 14), s16(m7·n1 >> 14))                         (u16)
A  = MatVec(m, [s16(C[hi t1]·n0 >> 14), s16(S[hi t1]·n1 >> 14), 0])
# 2. angle t2 for the second conjugate axis B
c1 = −Atan2(s16(m7·n1 >> 14), s16(m8·n2 >> 14))
d1 = −Atan2(s16(m6·n0 >> 14), s16(m8·n2 >> 14))
if ((t1 + 0x2000) & 0x7fff) < 0x4000:  a = 0x4000 + t1 ; d = c1
else:                                   a = 0x8000 + t1 ; d = d1
d  = −d
e  = s16(C[hi d]·S[hi a] >> 14)
t2 = −Atan2(S[hi d], e)
k  = n0·C[hi t2] >> 14
B  = MatVec(m, [s16(−(S[hi t1]·k >> 14)),
                s16((C[hi t2]·n1 >> 14)·C[hi t1] >> 14),
                s16(S[hi t2]·n2 >> 14)])
u  = hi(t2 + 0x4000)
Cv = MatVec(m, [s16(−((n0·C[u] >> 14)·S[hi t1] >> 14)),
                s16((C[u]·n1 >> 14)·C[hi t1] >> 14),
                s16(S[u]·n2 >> 14)])
# 3. perspective correction: slide C along the eye→centre ray onto the z = 0 plane
Cv.x = s16(Cv.x − (vx·Cv.z) / vz)
Cv.y = s16(Cv.y − (vy·Cv.z) / vz)
Ac, Bc, Cc = A, B, Cv                                                   # unrotated copies
# 4. rotate the 2-D frame so that C lies on +x
r  = −s16(Atan2(Cv.y, Cv.x))      (u16)  # the code tests Atan2(..)==0x8000 after CWDE: never true
R  = MatMul(Rz(r), I)             # = Rz(r) exactly
Cr = MatVec(R, Cv); Ar = MatVec(R, A); Br = MatVec(R, B)
psi = Atan2(Br.y, Ar.y) + 0x4000
dlen = (Ar.x·C[hi psi] >> 14) + (S[hi psi]·Br.x >> 14)               # 32-bit, not truncated
D  = [s16(C[hi r]·dlen >> 14), s16((−S[hi r])·dlen >> 14)]            # A,B combination on the C line
b  = psi − 0x4000
E  = [s16((Ac.x·C[hi b] >> 14) + (Bc.x·S[hi b] >> 14)),               # its conjugate (depth 0)
      s16((Ac.y·C[hi b] >> 14) + (Bc.y·S[hi b] >> 14))]
g  = Atan2(Cr.x, s16(dlen))
F  = [s16((D.x·C[hi g] >> 14) + (Cc.x·S[hi g] >> 14)),                # D and C merged into one radius
      s16((D.y·C[hi g] >> 14) + (Cc.y·S[hi g] >> 14))]
Fz = s16(S[hi g]·Cc.z >> 14)                                           # depth of F
Gz = s16(C[hi g]·Cc.z >> 14)                                           # the pure-depth radius
# 5. convert the conjugate pair (E, F) to column form
dl = Atan2(F.x, E.x);  cd = C[hi dl]; sd = S[hi dl];  u = hi(dl + 0x4000)
part.sh  (+0xdc)  = s16(((E.y·cd >> 14) + (F.y·sd >> 14))·rmax >> 14)
part.rx  (+0xd8)  = s16(((cd·E.x >> 14) + (F.x·sd >> 14))·rmax >> 14)
part.ry  (+0xda)  = s16(((C[u]·E.y >> 14) + (S[u]·F.y >> 14))·rmax >> 14)
part.dzdx(+0x120) = s16((sd·Fz >> 14)·rmax >> 14)
part.dzdy(+0x122) = s16((S[u]·Fz >> 14)·rmax >> 14)
if ry < 0: ry = −ry; dzdy = −dzdy
part.zr  (+0x124) = |s16(rmax·Gz >> 14)|
(editor/map modes [0x4517e]&&[0x4519a] then halve or offset +0x92/+0x94/rx/ry/sh — ignore for the game)
```
Meaning: the ellipsoid is written as `{a·H + b·J + c·G : a²+b²+c² ≤ 1}` with three conjugate radii in
(screen-x, screen-y, depth): **H = (rx, sh, dzdx)** (the point of maximal x; its y offset is the shear),
**J = (0, ry, dzdy)** (vertical), **G = (0, 0, zr)** (pure depth). The silhouette is the image of the unit disc
under `(a,b) → (a·rx, a·sh + b·ry)`; the visible surface depth is `z + a·dzdx + b·dzdy − zr·√(1−a²−b²)`.
All values are world units at the centre depth; the rasteriser scales them by k = (F>>4)/z (weak perspective).
The "perspective correction" in step 3 means the silhouette is that of the ellipsoid seen along the
eye→centre ray, not along +z.

### Atan2 0x21a22 (exact)
```
Atan2(a, b):  a = s16(a), b = s16(b)
  q(a,b) for a>0,b>0:  r = (a<<8) / b
        r < 0x400  → AtanLo[r>>2] ;  r < 0x4000 → AtanHi[r>>6] ;  else "big"
  a>0,b>0:  byte<<8                          big: r<0x5200 ? 0x3f00 : 0x4000
  a>0,b=0:  0x4000
  a>0,b<0:  (0x80 − q(a,−b))<<8               big: r<0x5200 ? 0x4100 : 0x4000
  a≤0,b>0:  (−q(−a,b))<<8   (a=0 → 0)          big: r<0x5200 ? 0xc100 : 0xc000
  a≤0,b=0:  0xc000   (so Atan2(0,0) = 0xc000)
  a≤0,b<0:  (q(−a,−b) − 0x80)<<8 (a=0 → 0x8000) big: r<0x5200 ? 0xbf00 : 0xc000
  (all results & 0xffff)
```
AtanHi = 0x47bfe, AtanLo = 0x47dfe (tables at the end of this file).

## RasterEllipsoid 0x2074b + column loops (rev 3, exact)
`X, Y` = +0x92, +0x94 (X16, Y16 relative to the screen centre), `z` = +0x96, `colour` = +0xcc.
```
k  = (F >> 4) / z ;  ky = k − (k >> 3)                       # F = [0x450e1] = f<<12
RX = k·rx >> 6 ;  RY = ry·ky >> 6 ;  SH = sh·ky >> 6           # 1/16 px
if RY < 4 or RX < 4: return
ytop  = (Y − SH − RY + 100·16) << 16        # 16.16 in 1/16-px units → pixel = ytop >> 20
ystep = (SH << 20) / RX                      # per screen column
vstep = 0x4000000 / RY                       # SHADEMAP column per pixel row   (16.16)
ustep = 0x4000000 / RX                       # SHADEMAP row    per pixel column (16.16)
xl    = s16(X − RX + 160·16)                 # left edge, 1/16 px
dzx   = (dzdx << 20) / RX ;  dzy = (dzdy << 20) / RY        # depth per column / per row (16.16)
bbox: ymin = ((Y−RY−|SH|)>>4)+100, ymax1 = ((Y+RY+|SH|)>>4)+101,
      xmin = ((X−RX)>>4)+160,      xmax1 = ((X+RX)>>4)+161
reject if xmin ≥ clipXmax or xmax1 < clipXmin or ymin ≥ clipYmax or ymax1 < clipYmin
zc  = (z − dzdx − dzdy) << 16                # depth at (a,b) = (−1,−1), 16.16
f   = 15 − (xl & 15)                         # sample point = sub-pixel 15 of each pixel
u   = ustep·f >> 4 ;  zc += f·dzx >> 4       # (ytop is NOT adjusted by f)
thing rect x0 = min(x0, xl>>4); x1 = max(x1, ((xl + 2RX)>>4) + 1)
for col = xl>>4 while col < (xl + 2·RX) >> 4:
    if col ≥ clipXmax: break
    if col ≥ clipXmin:
        y0  = ytop >> 20
        g   = 15 − ((ytop >> 16) & 15)
        acc = (vstep·g >> 4) + ((u >> 16) << 23)     # acc>>16 = row·128 + column
        d   = (g·dzy >> 4) + zc
        if clipYmin − y0 > 0: acc += vstep·Δ; d += dzy·Δ; y0 = clipYmin
        yend = min(s16(((ytop >> 16) + 2·RY) >> 4), clipYmax)
        if yend > y0:
            rect y0/y1 grown with y0 / yend
            for y in y0 .. yend−1:                     # column loop 0x34ac4 (self-modified constants)
                i = acc >> 16
                e = SHADE[i]                           # 0xac678
                if !(e & 0x80):
                    dep = s16((PROF[i]·2·zr + d) >> 16)   # PROF = 0xb0690 int16
                    if dep <= zbuf[y][col]:              # signed 16-bit compare
                        zbuf[y][col] = dep
                        pixel[y][col] = MAPPAL[colour][e]  # 0x4d842 + colour·128 + e
                acc += vstep ; d += dzy
    ytop += ystep ; u += ustep ; zc += dzx ; col++
write rect back (thing+0xde)
```
The SHADEMAP row index advances with screen x and the column index with screen y (transposed table).
Last sample of a column/row is always inside the table (offset ≤ 2R−1 sub-units).
A dead computation `clamp(0xbf − (z>>5) + part.+0xce, 0..)` precedes the setup (result unused).

### Lighten pass (part flag 0x0002) — 0x34b99 (exact, read from code)
Identical walk (same acc/d stepping), but the per-pixel body is:
```
if !(SHADE[i] & 0x80) and s16((PROF[i]·2·zr + d) >> 16) <= zbuf0x4e178[y][col]:
    zbuf0x4e178[y][col] = 0 ;  pixel = LIGHT[pixel]          # LIGHT = 0x4d742
```
It always uses the main z-buffer 0x4e178 (never the background one), writes depth 0 (so nothing drawn later in
the frame can cover it) and ignores the part colour.

### SHADEMAP.DAT (49152 bytes) — loaded by 0x15620 (straight copy, verified live)
128×128 records of 3 bytes, record (row r, col c) at `(r·128+c)·3`:
* byte 0 → SHADE[r][c] (0xac678): bit 7 set = outside the disc; inside values 0..88 = lightness
  (brightest at r=41,c=41; **row = screen x, column = screen y**).
* bytes 1–2, **big-endian** int16 → PROF[r][c] (0xb0690): 32767 outside, inside −1237…−32765.

### Map palettes 0x4d842 (16 colours × 128 lightness) — built in InitTrigTables 0x12078 (verified live)
```
(ramp, bias) per colour 0..15:
 0:(0,0)  1:(1,80) 2:(1,48) 3:(1,0) 4:(2,48) 5:(2,0) 6:(3,48) 7:(3,0)
 8:(4,48) 9:(4,0) 10:(5,48) 11:(5,0) 12:(6,48) 13:(6,0) 14:(7,48) 15:(7,0)
for s in 0..127:  t = s/2 + 63 − bias          # s/2 truncating
                  MAPPAL[c][s] = (0 ≤ t ≤ 127) ? ramp·32 + (t >> 2) : 0
LIGHT[0] = 0x61; LIGHT[i] = (i&31) > 29 ? (i&0xe0)+31 : i+2      (0x4d742, verified live)
```
Game palette: [0xabd78] (6-bit VGA DAC values) = TITLE_S.RAW palette >> 2 (verified identical live).
DOSBox screenshots expand 6→8 bit with its own rounding (±3 levels vs `p8 = v6<<2`).

## DrawBox 0x1a052 (part flag 0x0001) — rev 3, read from code
```
(dx,dy,dz) = VECTOR1 (+0x68,+0x6a,+0x6c)   (half extents)
corners k = 0..7:  c0 (dx,dy,dz)  c1 (−dx,dy,dz)  c2 (dx,−dy,dz)  c3 (−dx,−dy,dz)
                   c4 (dx,dy,−dz) c5 (−dx,dy,−dz) c6 (dx,−dy,−dz) c7 (−dx,−dy,−dz)
   world_k = MatVec(part.M, c_k) + centreW(+0x80) ;  screen_k = WorldToScreen(world_k)
12 triangles t = 0..11: (A,B,C) = (T0[t], T1[t], T2[t])
   T0 = 0,3,4,7,4,2,5,0,7,2,7,1   T1 = 2,1,5,6,6,0,4,1,3,6,5,3   T2 = 1,2,6,5,0,6,1,4,6,3,3,5
   tri.flags = (t odd) ? 8 : 0 (bit 3 unused by DrawTriangle → single-sided, back faces culled)
   tri.front colour = part colour; owner thing = part thing; DrawTriangle(tri, page) (page as for ellipsoids)
```

## DrawTriangle 0x20f59 — rev 3, read from code (not yet verified live)
Triangle record: `+2 flags, +4/+8/+0xc point*, +0x10 front colour, +0x12 back colour, +0x1a next,
+0x1e owner thing`. Point record: screen coords at `+0x16 X16, +0x18 Y16, +0x1a z` (z = 0 → not visible).
```
(x1,y1,z1),(x2,y2,z2),(x3,y3,z3) = P1,P2,P3 (+0x16..)
if z1 == 0 or z2 == 0 or z3 == 0: return
bg = (page == 2) ; zb = bg ? 0x6d578 : 0x4e178
bbox: xmin = (min x >> 4) + 160, xmax = (max x >> 4) + 160, ymin/ymax likewise (+100)
if xmin ≥ 320 or xmax < 0 or ymin ≥ 200 or ymax < 0: return     # literal 320/200, not the clip globals
grow owner.rect with the (unclipped) bbox
# flat normal in (X16, Y16, z) space
d1 = P1 − P3, d2 = P2 − P3
nx = d1.y·d2.z − d1.z·d2.y ;  ny = −(d1.x·d2.z − d2.x·d1.z) ;  nz = d1.x·d2.y − d2.x·d1.y
if nz > 0: colour = tri.front
elif tri.flags & 1: (nx,ny,nz) = −(nx,ny,nz); colour = tri.back      # two-sided
else: return                                                          # culled (nz == 0 too)
while |nx| > 0x4000: nx,ny,nz >>= 1 ; then the same for ny ; then for nz   (SAR, in that order)
w = (nx, ny, nz) as int16
a = Atan2(nx, nz);   if a: w = Ry(−a)·w          # 0x17d11
b = Atan2(−w.y, w.z); if b: w = Rx(−b)·w         # 0x17cbb   → w.z ≈ |n|
if w.z != 0: uu = clamp(((−nx) << 6) / w.z + 64, 0, 127); vv = clamp(((−ny) << 6) / w.z + 64, 0, 127)
else:        uu = vv = 64
pix = MAPPAL[colour][SHADE[vv·128 + uu] & 0x7f]   # note: row from ny, column from nx here
# sort vertices by X16:  (A, B, C) = left, middle, right
if x2 < x1:  (A,B,C) = x2 > x3 ? (P3,P2,P1) : x1 > x3 ? (P2,P3,P1) : (P2,P1,P3)
else:        (A,B,C) = x2 < x3 ? (P1,P2,P3) : x1 < x3 ? (P1,P3,P2) : (P3,P1,P2)
dAB = xB − xA ; dAC = xC − xA ; dBC = xC − xB                     # 1/16 px
n1 = (xB>>4) − (xA>>4) ; n = (xC>>4) − (xA>>4)                    # columns in first half / total
sAB = dAB ? ((yB−yA)<<16)/dAB : (yA < yB ? 0x7fffffff : 0x80000001);  zAB = ((zB−zA)<<20)/dAB  (if dAB)
sAC = ((yC−yA)<<16)/dAC ; zAC = ((zC−zA)<<20)/dAC                 (if dAC)
sBC = ((yC−yB)<<16)/dBC ; zBC = ((zC−zB)<<20)/dBC                 (if dBC)
h   = ((sAC·dAB >> 16) + yA − yB) >> 4                            # rows between edge AC and B at xB
dzy = h ? (((zA + (dAB·zAC >> 20) − zB)) << 16) / h : 0          # depth per pixel row (16.16)
yT = yB_ = (yA << 12) + (100 << 16)                              # 16.16 pixel rows
zT = zA << 16 ; col = (xA >> 4) + 160 ; f = 15 − (xA & 15)
if sAB > sAC:     # AC is the upper edge
    yT += sAC·f >> 4 ; zT += f·zAC >> 4 ; yB_ += sAB·f >> 4
    first half (i < n1):  top step sAC, depth step zAC, bottom step sAB
    then: yB_ = (yB<<12) + (100<<16) + ((15 − (xB&15))·sBC >> 4);  i < n: top sAC/zAC, bottom sBC
else:             # AB is the upper edge
    yT += sAB·f >> 4 ; zT += f·zAB >> 4 ; yB_ += sAC·f >> 4
    first half: top sAB / depth zAB, bottom sAC
    then: f2 = 15 − (xB&15); yT = (yB<<12)+(100<<16)+(sBC·f2>>4); zT = (zB<<16)+(f2·zBC>>4)
          i < n: top sBC / depth zBC, bottom sAC
per column (col from clipXmin..clipXmax−1, loop exits at clipXmax):
    yt = yT >> 16 ; d = zT + ((15 − (yt & 15))·dzy >> 4)     # quirk: uses the integer row, not a sub-pixel
    if clipYmin > yt: d += (clipYmin − yt)·dzy ; yt = clipYmin
    yb = min(yB_ >> 16, clipYmax)
    for y in yt .. yb−1:  dep = d >> 16 ; if dep <= zbuf[y][col]: zbuf = dep, pixel = pix ; d += dzy
    advance yT, zT, yB_ by the half's steps; col++
```
Fill rule: columns `(xA>>4)+160 … (xC>>4)+159` (right column excluded), rows `top … bottom−1` of the
sampled edges, flat colour, z-test `<=` and z-write. `zAB` is left uninitialised when dAB = 0 (not used then
except in the AB-top branch, where the first half is empty).

## Triangles and shadows
The "flat shadow discs" in actors are ordinary ellipsoids with a tiny y half-axis (no special code path).
An alternative "sphere" entry 0x19e94 (rx = ry = VECTOR1.z, sh = 0, then RasterEllipsoid) exists but has no
direct caller in the analysed code.

## Dirty rectangles
Each thing has a rect (+0xde → x0,x1,y0,y1) grown by the rasterisers; the frame restores background colour
and depth only inside the union of rects, so the original never clears the screen. A reimplementation can
restore the full view colour+depth each frame.

## Verification (rev 3, 2026-11-27, DOSBox live, view 45, first frame of player control)
Paused in the BIOS-tick wait after a frame; dumped the hero thing (0x2afeb0) and its 43 part records
(0x2bf270…, record size 0x154), the frame z-buffer 0x4e178, both VRAM pages (planes read through GC index 4),
trig/atan tables, palette, camera globals (F = 0x3de000, CamAng = (0xfd00, 0x2d00, 0x0100), [0x45279] = 2).
Files: `re/work/raster-check/` (`parts_2bf270.bin`, `zbuf_4e178.bin`, `vram_page0.bin`, `vram_page1.bin`,
`trig.bin`, `atan.bin`, `pal_abd78.bin`, `check_setup.py`, `render_live.py`).
* `check_setup.py`: EllipseSetup port vs stored +0xd8/+0xda/+0xdc/+0x120/+0x122/+0x124 → **43/43 identical**;
  Mv via the sequential Ry,Rx,Rz pre-multiplication → 43/43 identical; Project() → stored X16/Y16 identical.
* `render_live.py`: decoded view 45 colour+depth, all 43 parts in list order → **z-buffer 64000/64000 equal;
  VRAM page 0 (the page drawn last) 64000/64000 palette indices equal.** (`cmp_view45_page0.png`)
* The DOSBox screenshot (`live_view45_start.png`) equals VRAM page 1 = the *previous* frame (display lags one
  frame behind the drawn page); it differs from the reference in 50 pixels of the moving left shin only
  (`cmp_view45_start.png`).
* The hero's 5 triangles (list 0x410818) contributed no visible pixels in this frame, so DrawTriangle is not
  yet verified.

### Exact trig tables (rev 3, dumped live; NOT exactly round(sin·16384): 42 sin / 44 cos entries are 1 lower, and cos[i] ≠ sin[i+64] at 2 entries)
SinTab 0x4ca42 (int16, index = angle>>8):
```
0,402,803,1205,1605,2005,2404,2801,3196,3589,3981,4369,4756,5139,5519,5896,
6270,6639,7005,7366,7723,8075,8423,8765,9102,9434,9760,10080,10394,10701,11003,11297,
11585,11866,12140,12406,12665,12916,13160,13395,13623,13842,14053,14255,14449,14635,14811,14978,
15137,15286,15426,15557,15678,15790,15893,15986,16069,16143,16207,16261,16305,16340,16364,16379,
16384,16379,16364,16340,16305,16261,16207,16143,16069,15986,15893,15790,15678,15557,15426,15286,
15137,14978,14811,14635,14449,14255,14053,13842,13623,13395,13160,12916,12665,12406,12140,11866,
11585,11297,11003,10701,10394,10080,9760,9434,9102,8765,8423,8075,7723,7366,7005,6639,
6270,5896,5519,5139,4756,4369,3981,3589,3196,2801,2404,2005,1606,1205,803,402,
0,-402,-803,-1205,-1605,-2005,-2404,-2801,-3196,-3589,-3981,-4369,-4756,-5139,-5519,-5896,
-6270,-6639,-7005,-7366,-7723,-8075,-8423,-8765,-9102,-9434,-9760,-10080,-10394,-10701,-11003,-11297,
-11585,-11866,-12140,-12406,-12665,-12916,-13160,-13395,-13623,-13842,-14053,-14255,-14449,-14635,-14811,-14978,
-15137,-15286,-15426,-15557,-15678,-15790,-15893,-15986,-16069,-16143,-16207,-16261,-16305,-16340,-16364,-16379,
-16384,-16379,-16364,-16340,-16305,-16261,-16207,-16143,-16069,-15986,-15893,-15791,-15679,-15557,-15426,-15286,
-15137,-14978,-14811,-14635,-14449,-14255,-14053,-13842,-13623,-13395,-13160,-12916,-12665,-12406,-12140,-11866,
-11585,-11297,-11003,-10701,-10394,-10080,-9760,-9434,-9102,-8765,-8423,-8075,-7723,-7366,-7005,-6639,
-6270,-5896,-5519,-5139,-4756,-4370,-3981,-3589,-3196,-2801,-2404,-2005,-1606,-1205,-804,-402,
```
CosTab 0x4cc42:
```
16384,16379,16364,16340,16305,16261,16207,16143,16069,15986,15893,15790,15678,15557,15426,15286,
15137,14978,14811,14635,14449,14255,14053,13842,13623,13395,13160,12916,12665,12406,12140,11866,
11585,11297,11003,10701,10394,10080,9760,9434,9102,8765,8423,8075,7723,7366,7005,6639,
6270,5896,5519,5139,4756,4369,3981,3589,3196,2801,2404,2005,1605,1205,803,402,
0,-402,-803,-1205,-1605,-2005,-2404,-2801,-3196,-3589,-3981,-4369,-4756,-5139,-5519,-5896,
-6270,-6639,-7005,-7366,-7723,-8075,-8423,-8765,-9102,-9434,-9760,-10080,-10394,-10701,-11003,-11297,
-11585,-11866,-12140,-12406,-12665,-12916,-13160,-13395,-13623,-13842,-14053,-14255,-14449,-14635,-14811,-14978,
-15137,-15286,-15426,-15557,-15678,-15790,-15893,-15986,-16069,-16143,-16207,-16261,-16305,-16340,-16364,-16379,
-16384,-16379,-16364,-16340,-16305,-16261,-16207,-16143,-16069,-15986,-15893,-15791,-15679,-15557,-15426,-15286,
-15137,-14978,-14811,-14635,-14449,-14255,-14053,-13842,-13623,-13395,-13160,-12916,-12665,-12406,-12140,-11866,
-11585,-11297,-11003,-10701,-10394,-10080,-9760,-9434,-9102,-8765,-8423,-8075,-7723,-7366,-7005,-6639,
-6270,-5896,-5519,-5139,-4756,-4370,-3981,-3589,-3196,-2801,-2404,-2005,-1606,-1205,-804,-402,
0,402,803,1205,1605,2005,2404,2801,3196,3589,3981,4369,4756,5139,5519,5896,
6270,6639,7005,7366,7723,8075,8423,8765,9102,9434,9760,10080,10394,10701,11003,11297,
11585,11866,12140,12406,12665,12916,13160,13395,13623,13842,14053,14255,14449,14634,14811,14978,
15137,15286,15426,15557,15678,15790,15893,15986,16069,16143,16207,16261,16305,16340,16364,16379,
```
Atan tables (bytes, 1/256 turn): AtanHi 0x47bfe[i] = round(atan(i/4)·128/π) (index (a·256/b)>>6),
AtanLo 0x47dfe[i] = round(atan(i/64)·128/π) (index (a·256/b)>>2) — verified equal for all 256 entries of both tables.

## rev 5 — DrawBox / DrawTriangle verified live, bit-exact (2026-11-27, DOSBox)
**The rev-3 transcriptions of DrawBox 0x1a052 and DrawTriangle 0x20f59 (and `raster_ref.draw_triangle`) are exact;
no correction needed.** Dump sets in `re/work/raster-check/tri/` (all paused in the BIOS-tick wait between frames,
same file conventions as the rev-3 ellipsoid check: `vram_pageN.bin` = 64000 palette indices row-major of Mode-X
page N, `zbuf_*.bin` = 64000 LE int16, `trig.bin`/`atan.bin` as rev 3, `mem.pkl` = sparse live image for
`re/tools/livemem.py`):
* **`view224_bridge/`** — hero teleported to (18600,0,−6800) next to the bridge (thing 2: 10 box parts, flags 0x8001,
  colours 1/2, VECTOR1 half-extents e.g. (588,48,144)); horse (thing 3, 56 ellipsoids + 2 box parts) and gourde
  (237) also static. `scene.json` holds, per world thing in list order, every part's raw fields (flags, colour,
  M, centreW, VECTOR1, Mv, n, rmax, vx/vy/vz) plus view 224, F = 0x330000, V (0xb8708) and CamPos (0xb86f0).
  `extract_render.py`: view colour+depth, then every static (0x400) thing's parts in list order (box → DrawBox
  12 triangles via WorldToScreen; ellipsoid → stored setup) **= VRAM page 2 (background layer) 64000/64000 and
  background z-buffer 0x6d578 64000/64000** (1502 pixels differ from the bare view; 1916 box-triangle pixel writes).
  `render_frame.py`: page 2 + bg z-buffer as the starting point, then the dynamic hero (ellipsoids + 5 triangles,
  1 triangle pixel visible) **= drawn VRAM page 1 64000/64000 and frame z-buffer 0x4e178 64000/64000.**
* `view46_closeup/` and `view46_side/` — hero close-up in view 46 (teleport (10099,0,−13898), yaw 0xa300 / 0xb000):
  whole frame bit-exact (VRAM page 1 + z-buffer), but the hero's 5 face triangles (nose / brows, 4–8 px) lie
  behind the head ellipsoid's depth and write no pixels — useful as a negative test of the triangle z-test.
Details confirmed by the match: corner order/triangle tables (0x450e9/0x45119/0x45149) and back-face culling of
box faces (local tri.flags never has bit 0); corners `world = s16(MatVec(part.M, c) + centreW)` (0x1806d adds in
16 bits) → WorldToScreen 0x185b6 (`d = s16(p − CamPos)`, `v = MatVec(V, d)`, `v.z < 0x80 → z = 0`, else Project in
place); static things go to page 2 + z-buffer 0x6d578 (when not in editor mode), and each frame starts from the
background layer, i.e. the frame z-buffer equals the background z-buffer outside dynamic things.
