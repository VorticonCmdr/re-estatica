# 01 · Camera, projection and depth compositing

Confidence: **verified live** for the view matrix and point projection; the rest read from code. VA = Ghidra address; file offset in `re/work/ecst8.bin` = VA − 0x10000.

## Camera records
* Loaded by LoadWorld (0x2cb07…0x2cb7a): count u16 at [0xcc232], records of **26 bytes** at 0x10f48c:
  `+0 x, +2 y, +4 z, +6 ax, +8 ay, +10 az, +12 f` (the 7 file words, LE) then `+0x12, +0x14` (init −1),
  `+0x16` u32 = tick when this camera was last active (written every frame, 0x16ac3).
* Camera index = view index: `views\NNNN.raw` with NNNN = decimal camera index (LoadView 0x2e41f).
* Camera 0 is a dummy (`0,−400,0x800, 0,0x8000,0, f=0x400`, 0x2f2d7) used when no view is loaded.

## SetCamera(cam) — 0x2f085
```
CamPos[3] (0xb86f0) = cam.x, cam.y, cam.z
CamAng[3] (0xb8d90) = cam.ax, cam.ay, cam.az
F (0x450e1, int32)  = cam.f << 12
BuildViewMatrix()   # 0x16591 → 0x180d6
```
## View matrix — 0x180d6
```
V = I · Rz(az) · Rx(ax) · Ry(ay)          (post-multiplied in that order: V = Rz(az)·Rx(ax)·Ry(ay))
```
with the standard matrices (1.14 fixed point, `c = CosTab[a>>8]`, `s = SinTab[a>>8]`):
```
Rx = [1 0 0; 0 c −s; 0 s c]   Ry = [c 0 s; 0 1 0; −s 0 c]   Rz = [c −s 0; s c 0; 0 0 1]
```
Stored at 0xb8708 (copy at 0xb873e). Camera-space: **x right, y down, z forward (into the screen)**.
(Check: ax = ay = az = 0 gives forward = +z world. With only yaw ay, the world direction mapped to +z is
the third row of Ry = (−sin ay, 0, cos ay) — i.e. camera forward in the map plane (x,z) is (−sin yaw, cos yaw) ✔.)

## World → screen — WorldToScreen 0x185b6, Project 0x18668
```
d   = p − CamPos                     (int16 wrap-around arithmetic)
v   = V · d   (>>14 per component)   # MatVec 0x34f1d
if v.z < 0x80: v.z = 0  → point invalid (not drawn)
k   = F / v.z                         # F = f<<12, integer division
k'  = k − (k >> 3)                    # vertical scale 7/8 (pixel aspect)
X16 = (k  · v.x) >> 10                # screen x in 1/16 pixel, relative to centre
Y16 = (k' · v.y) >> 10
if |X16| ≥ 0x7fff or |Y16| ≥ 0x7fff: v.z = 0 (invalid)
screen_x = (X16 >> 4) + 160 ;  screen_y = (Y16 >> 4) + 100
```
So in floating point: **sx = 160 + x·f/(4z), sy = 100 + y·(7/8)·f/(4z)**, z in the same world units.
Variant 0x186dc: if any |d| > 0x4000 the three components are pre-divided by 4 (and z, x, y re-multiplied
by 4 after rotation) to avoid int16 overflow.

## Ellipsoids use weak perspective
A part is projected by transforming only its **centre** with the full perspective (above); its shape
(silhouette ellipse rx, ry, shear, depth slopes, depth radius — computed in 0x21cca from `V·M_part` and the
normalised half-axes) is scaled by the **single factor** `k_c = (F>>4)/z_c` (x) and `k_c − k_c>>3` (y), i.e. the
ellipse is the silhouette scaled by f/(4·z_centre). **rev 3:** the silhouette is taken along the eye→centre ray
(the depth-conjugate radius is slid onto the z = 0 plane by `−(vx,vy)·Cz/vz`), and Mv is built as
Rz·(Rx·(Ry·M)) with three truncating products, not V·M — exact transcription and live verification in 02.

## Depth units and comparison
* View depth plane: LoadView unpacks 64000 words into 0x8c978 (`UnpackDepth` 0x35085 multiplies every stored
  word by 4, i.e. file words are depth>>2). **After the ×4 the depth is camera-space z in world units**, the
  same quantity as `v.z` above; 0x7fff = far / empty.
* Frame z-buffer: 0x4e178 (320×200 int16, row-major), seeded from the view depth in dirty rectangles;
  a second one at 0x6d578 is used for things flagged BACKGROUND (rendered once into the background layer).
* Rasteriser test (0x34ac4): `depth = (base + profile·K) >> 16; if depth > zbuf[i]: skip; else zbuf[i] = depth,
  draw`. **Draw if depth ≤ stored (signed int16), smaller = nearer.**

## The view trailer (u16 N = 1503, then N words) — LoadView 0x2e5b3 / 0x2e696
A **bit set over all world sections**: bit k of word j (LSB first) ⇒ section index `16·j + k` gets flag 0x40 in
byte +3 of its in-memory record (0xcc28d + 8·idx), cleared otherwise. 1503·16 = 24048 ≥ section count. Meaning:
"this floor section is visible in / belongs to this view" (used by the walk/visibility logic — see 05).

## How the active view is chosen — UpdateCameraFromHero 0x2ee1d (called every frame from 0x16ab0)
```
sec = FindSection(hero.pos)          # 0x2d8ce, −1 if none
cam = (sec >= 0) ? section[sec].camera : 0     # byte +4 of the 8-byte in-memory record (file byte 2)
if &Camera[cam] != CurrentCamera (0xcc228) and cam > 0:
    SetCamera(cam); LoadView(cam); full redraw
```
While a scripted scene runs with its own camera, 0x2eb8f(cameraIndex) is used instead (0x16aa9).

## Live verification
**Verified live** (DOSBox, intro scene, camera 226 = (26343,−1760,11407, ax 0x100, ay 0x1000, az 0, f 571)):
V read from 0xb8708 = (15137,0,6270 / 153,16379,−372 / −6269,402,15132) equals Rz·Rx·Ry computed with the
256-entry tables bit-exactly; F = 571<<12; a part with centreW (25863,−905,15858) has view (1259,749,4315) and
+0x92 = (666, 347, 4315) = (X16, Y16, z) from the formulas above. Screenshots: re/work/shots/.
