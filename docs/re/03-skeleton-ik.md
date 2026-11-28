# 03 · Skeleton solve and two-bone IK (as the game does it)

Confidence: **read from code** (not yet verified live) unless noted. Addresses are VAs in the flat image
(file offset in `ecst8.bin` = VA − 0x10000).

## Fixed-point conventions (apply to everything below)
* Matrices: 3×3 **int16, 1.14 fixed point** (0x4000 = 1.0), row-major, column vectors: `v' = M·v`, every product `>>14`
  (truncating arithmetic shift) — `MatMul` 0x34d96, `MatVec` 0x34f1d.
* Angles: u16, 65536 = 360°. **Trig uses a 256-entry table indexed by `angle >> 8`** (SinTab 0x4ca42, CosTab 0x4cc42,
  value = sin·16384 rounded). No interpolation → every rotation is quantised to 1/256 turn (≈1.4°).
* `Atan2(a, b)` 0x21a22 = atan2(a, b) (angle whose sine ∝ a, cosine ∝ b), result also quantised to 256 steps
  (`byte << 8`). `Asin(s)` 0x21b82: s in 1.14, result u16 angle (256 steps, table based).
* Vectors/positions: int16 world units.

## Part structure (offsets inside a part record; thing record shares the first fields)
| off | field | set by |
|---|---|---|
| +0x00 | part id | ADD_PART a |
| +0x02 | flags u16 | FLAGS: `flags = (flags & ~b) | a` (b = mask; actors use b=0xffff) |
| +0x04 | type (always 4 = ellipsoid in actors; 7 = thing root) | TYPE |
| +0x06 | M: 3×3 world orientation (computed) | |
| +0x18 | joint world position (computed) | |
| +0x1e | first child | |
| +0x22 | owning thing | |
| +0x26 | ROTATE (x,y,z) | ROTATE / ABSOLUTE_ROT |
| +0x2c | OFFSET | OFFSET |
| +0x44 | parent part | |
| +0x4c | next part in the thing's flat list | |
| +0x50 | M_parent·(parentCentre+OFFSET) (computed) | |
| +0x56 | DISP_PNT | DISP_PNT |
| +0x68 | VECTOR1 half-axes (u16) | VECTOR1 (also recomputes +0xd0..+0xd6) |
| +0x6e | VECTOR2 centre (part-local) | VECTOR2 |
| +0x80 | ellipsoid centre, world (computed) = M·VECTOR2 + pos | |
| +0x9e/+0xa4/+0xb0/+0xb6 | DEF_ROTATE / DEF_OFFSET / DEF_VECTOR1 / DEF_VECTOR2 | DEF_* |
| +0xc4/+0xc6 | DEF_COLOUR / DEF_FLAGS | |
| +0xc8 | next sibling | |
| +0xcc | colour (0..15) | COLOUR a (b ignored by the executor) |
| +0xd0 | max half-axis; +0xd2..+0xd6 = r_i·16384/rmax | 0x21bfe |
| +0xea | saved matrix used when flag 0x10 (loose joint) | LOOSEN_JOINT |
| +0x10e | POSITION | POSITION / ABSOLUTE_POS |
| +0x114 | DEF_POSITION | |
| +0x11c | list of points attached to this part | ADD_POINT |
| +0x12c | POINT_TO_POINT target point (or 0) | POINT_TO_POINT a (a<0 clears) |
| +0x134 | "changed" mask: 1 POSITION, 2 ROTATE, 4 OFFSET, 8 VECTOR2, 0x10 VECTOR1, 0x20 COLOUR | |
| +0x138 | thing held by this part | INTERACT 3 |

Thing fields used here: +0x06 thing matrix M_T, +0x7e position (x,y,z), +0x8a/+0x8c/+0x8e angles (x,y,z),
+0x84 / +0xc0: position and matrix of the reference frame for ABSOLUTE_POS (set at action start, see 04),
+0xb6 anchor part, +0xba anchor reference point.

## Part flag bits (FLAGS a; observed values in actors: 0, 1, 0x20, 0x21, 0x80, 0xa0, 0x400, 0x420, 0x800,
0x1000, 0x1001, 0x2000, 0x2020, 0x2080, 0x20a0, 0x3000)
| bit | meaning (from code) |
|---|---|
| 0x0010 | loose joint: orientation taken from saved +0xea instead of parent (LOOSEN_JOINT sets, UNLOOSEN clears) |
| 0x0020 | 2-part limb root (2_PART_LIMB sets; UNMAKE_LIMB clears) |
| 0x0040 | end part "fixed": its world pos/orientation is frozen (FIX_PART computes it once then sets; UNFIX clears) |
| 0x0080 | (on a limb root) add an automatic roll so the bend plane follows the end part's orientation |
| 0x0200 | POSITION/ROTATE of the end part are absolute (ABSOLUTE_POS/ROT). Cleared by ROTATE and POSITION events |
| 0x4000 | with 0x200: absolute in the action reference frame (+0x84, +0xc0) rather than in world |
| 0x0001, 0x0400, 0x0800, 0x1000, 0x2000 | not used by the solver — rendering flags (see 02) |

## Thing orientation
`M_T = Ry(ang.y)·Rx(ang.x)·Rz(ang.z)` (0x168f5; angles +0x8c, +0x8a, +0x8e). Same order as parts. ✔ matches actor.ts.

## Solve(node, skipFirstChild) — 0x18d0c (called as Solve(thing,0) from 0x168f5)
```
if node.type != 7:                       # a part
    node.flags |= 0x8000 (solved)
    for pt in node.points: pt.world = node.M · pt.offset + node.centreW      # points hang off the CENTRE
children = node.firstChild; if skipFirstChild: children = children.nextSibling
for c in children (via +0xc8):
    base = (node.type != 7) ? node.VECTOR2 + c.OFFSET : c.OFFSET          # top-level parts: no centre term
    c.pos = node.pos + node.M · base
    c.M   = (c.flags & 0x10) ? c.savedM : node.M
    if c.flags & 0x20:  SolveLimb(c)  (below)
    elif c.pointToPoint:  AimAt(c)    (below)
    else: c.M = c.M · Ry(c.rot.y) · Rx(c.rot.x) · Rz(c.rot.z)
          c.centreW = c.M · c.VECTOR2 + c.pos
          Solve(c, 0)
```
(post-multiplication by Y, then X, then Z ⇒ local rotation R = Ry·Rx·Rz; ✔ actor.ts, and child joint at
parent centre + OFFSET ✔ — except **children of the thing root use OFFSET alone** — and the root part's own
OFFSET is relative to the thing position.)

### POINT_TO_POINT aim (c.+0x12c = point p) — 0x18e3b
Only if p's part is already solved (else c is deferred to a pending list and retried, up to 5 passes, 0x169d1).
```
l = Mᵀ · (p.world − c.pos)            # M = c.M (parent orientation)
c.rot.y = Atan2(l.x, l.z);  l = Ry(−rot.y)·l
c.rot.x = Atan2(−l.y, l.z)
c.M = c.M · Ry(rot.y) · Rx(rot.x)
c.rot.z = Atan2(c.M[0][1], c.M[1][1]);  c.M = c.M · Rz(rot.z)     # remove roll
centre, Solve(c,0)
```
The part's +z axis points at the target point. ROTATE values of the part are overwritten.

## SolveLimb(root) — 0x19004…0x19409
`mid = root.firstChild`, `end = mid.firstChild` (errors "2 part limb has no 2nd part / extremity").
```
PlaceEnd(end)                                      # 0x18bba, below
d   = end.pos − root.pos
l   = root.Mᵀ · d                                  # root.M = parent orientation (or saved, flag 0x10)
yaw = Atan2(l.x, l.z);  l = Ry(−yaw)·l
pit = Atan2(−l.y, l.z); l = Rx(−pit)·l;  dist = l.z
L1 = root.DEF_VECTOR2.z + mid.DEF_OFFSET.z         # bone lengths are the z components of the DEFAULT values
L2 = mid.DEF_VECTOR2.z  + end.DEF_OFFSET.z
if L1 + L2 > dist:                                  # reachable: restore default z lengths, then
    root.VECTOR1.z = root.DEF_VECTOR1.z; root.VECTOR2.z = root.DEF_VECTOR2.z
    mid.OFFSET.z = mid.DEF_OFFSET.z; mid.VECTOR1.z = mid.DEF_VECTOR1.z; mid.VECTOR2.z = mid.DEF_VECTOR2.z
    end.OFFSET.z = end.DEF_OFFSET.z
    if dist == 0:            A = B = 0x4000
    elif L1 == 0 or L2 == 0: A = B = 0
    else:
        t  = ((L1*L1 − L2*L2) / dist) >> 1          # integer division
        a1 = (dist>>1) + t ;  a2 = (dist>>1) − t
        A  = 0x4000 − Asin((a1<<14) / L1)           # = acos(a1/L1): upper bone off the line
        B  = 0x4000 − Asin((a2<<14) / L2)           # lower bone off the line
else:                                               # out of reach: STRETCH, keep straight
    A = B = 0;  k = (dist<<13) / (L1+L2)            # 2.13 fixed
    root.VECTOR1.z = root.DEF_VECTOR1.z*k>>13; root.VECTOR2.z = root.DEF_VECTOR2.z*k>>13
    mid.OFFSET.z, mid.VECTOR1.z, mid.VECTOR2.z, end.OFFSET.z likewise scaled from their DEF values
mid.rot = (−(A+B), 0, 0)                            # (0x8000 kept as is)
root.M = root.M · Ry(yaw) · Rx(pit)
roll = root.rot.z                                   # ONLY the z angle of the root's ROTATE is used
if root.flags & 0x80:
    e = root.Mᵀ · (end.M · (0,−1,1))               # end.M columns 2 − 1
    roll += Atan2(e.x, −e.y)
root.M = root.M · Rz(roll) · Rx(A)
root.centreW = root.M·root.VECTOR2 + root.pos
PlaceMid(root, mid)                                 # 0x1942a: mid.M = root.M·Ry·Rx·Rz(mid.rot);
                                                    # mid.pos = root.pos + root.M·(root.VECTOR2 + mid.OFFSET)
Solve(root, 1); Solve(mid, 1); Solve(end, 0)        # remaining children of each
```
Geometry: bones lie along local **+z**; Rx(A) tilts the upper bone towards local −y, the lower bone ends up
tilted towards +y by B, so the elbow/knee points to local **−y of the rolled root frame** (y is down in the
actor, so with roll 0 the knee points "up" of the yaw/pitch frame — the actual direction is set by the root's
ROTATE z, i.e. **the root's x and y angles are ignored for limbs, its z angle is the bend-plane roll**).

### PlaceEnd(end) — 0x18bba  (end-effector placement; orientation is NOT inherited from the chain)
```
if end.flags & 0x40: return                         # fixed (FIX_PART)
if !(flags & 0x200):  end.pos = T.pos + M_T·POSITION;   end.M = M_T          # actor (thing) space
elif flags & 0x4000:  end.pos = T.ref + T.refM·POSITION; end.M = T.refM      # action reference frame
else:                 end.pos = POSITION;               end.M = I            # absolute world
end.M = end.M · Ry(rot.y)·Rx(rot.x)·Rz(rot.z);  end.centreW = end.M·VECTOR2 + end.pos
```
So the hand/foot orientation is its own ROTATE relative to the thing (✔ actor.ts uses `rotFromAngles(es.rotate)`).

## Other part events (handlers in ApplyEvent 0x1dc62)
* `2_PART_LIMB` (0x1f2c1): sets end.POSITION from the current pose (`M_Tᵀ·(end.pos − T.pos)`), then flag 0x20.
* `UNMAKE_LIMB` (0x1f393): converts the solved limb back to ordinary ROTATE angles (via 0x1f10f), clears 0x20.
* `FIX_PART` (0x1f6dd): recompute thing matrix, PlaceEnd(part), set 0x40. `UNFIX_PART` clears it.
* `LOOSEN_JOINT` (0x1eeee): savedM(+0xea) = parent's current M, flag 0x10; `UNLOOSEN_JOINT` (0x1ef46) converts
  back to ROTATE relative to the parent, clears 0x10.
* `ANCHOR_PART` (0x1ee38): thing.anchor = part; `T.pos += T.anchorRef − newAnchor.centreW`;
  `T.anchorRef = newAnchor.centreW` — keeps the anchored part's world position continuous (see 04 for per-frame use).
* `ABSOLUTE_POS`/`ABSOLUTE_ROT`: store POSITION/ROTATE and set flags 0x4200 (or only 0x200 if the running
  action has flag bit 2 = world-absolute).
* `DISP_PNT` is only stored (+0x56); not used by the solver (used by display / picking, see 02).

## Corrections to src/lib/actor.ts
1. IK: bone lengths come from the **z components** of DEF_VECTOR2 / DEF_OFFSET, and the limb is **stretched**
   (z radii, centres and offsets scaled) when the target is out of reach — actor.ts just clamps.
2. Bend plane: `root.M = parent·Ry(yaw)·Rx(pitch)·Rz(rot.z [+auto roll if 0x80])·Rx(A)`; the root's ROTATE x/y are
   ignored; actor.ts's "arc" rotation + sign heuristic should be replaced by this exact construction.
3. Children of the thing root are offset by OFFSET only (no parent-centre term).
4. Points (ADD_POINT) hang off the part's centre: `pt = M·offset + centreW` (same as actor.ts ✔).
5. All angles are 8-bit quantised in the original; reproduce with `angle & 0xff00` before table lookup for
   pixel-exact poses.
