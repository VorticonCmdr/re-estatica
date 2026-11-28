# 05 · World: sectors, sections, floor height, blocking, camera choice

Confidence: read from code; height shift verified live ([0x454b2] = 7). VA = Ghidra address.

## In-memory layout (LoadWorld 0x2ca1d…0x2cbe8, `[0xc182c]` = FAN version)
* Sector grid 128×128 u16 at 0x107160 (`grid[z][x]`, row = z): index of the cell's **first** section record,
  0xffff = empty.
* Section records: count [0x454e4], **8 bytes each at 0xcc28a** built from the 10-byte file record:
```
file:  b0 b1 b2 b3 b4 [b5 if ver>=0x15] w (LE u16) [w2 if ver>=10]
mem:   +0 b0  floor top height          +1 b1  shape (coverage)       +2 u16 code word
       +4 b2  camera / view index       +5 b3  bottom height          +6 b4  surface kind
       +7 b0  (working copy of the height; modified at run time e.g. by MapAreaHeight)
code word: bits 0..13 = code index + 1 (0 = none; remapped through the name merge table 0xc2dec),
           bit 14 = "visible in current view" (overwritten by every LoadView from the view trailer),
           bit 15 = last record of this cell (records of one cell are consecutive).
```
## Coordinates
* Cell size **512** world units, world origin at the grid centre: `cx = (x >> 9) + 64`, `cz = (z >> 9) + 64`;
  local `lx = (x & 0x1ff) − 256`, `lz = (z & 0x1ff) − 256` ∈ [−256, 255].
* Heights: byte h ↔ world **y = (0x80 − h) << 7** (y grows downwards; h = 128 is y = 0, one unit = 128).
  Point height in the same units: `hy = (−y >> 7) + 0x80`.

## FindSection(pos) — 0x2d8ce
```
best = −1, bestTop = −1
for rec in cell records (until bit 15):
    covers = by b1: 0 never | 1 always | 2: lx ≥ lz | 3: lx ≤ −lz | 4: lx > −lz | 5: lx < lz
             | ≥6: quadrant mask — bit 4 (lx>0,lz>0), 1 (lx>0,lz≤0), 8 (lx≤0,lz>0), 2 (lx≤0,lz≤0)
    if covers and rec.b3 ≤ hy + 1 and rec.b0 > bestTop: best = rec, bestTop = rec.b0
return best
```
i.e. layered floors: among the records covering (x,z) whose bottom is not above the point, take the highest top.

## Floor height
* `FloorY(pos)` 0x2d9f9: no section → 0x7fff (void); b4 == 1 → −0x8000 (wall); else `(0x80 − b0) << 7`.
* `FloorYForThing(pos, thing)` 0x2da43 (used by MoveThing): blocked (returns −0x8000 and sets thing+0x132 = 150) if
  the section's code contains `BlockActor <thing>` (token 0x40, matching thing id), `0x41` (any thing with
  thing-flag 2) or `BlockAll` (0x42, the hero); also blocked if b4 ∈ {1, 2, 9, 10}; else `(0x80 − rec[+7]) << 7`.
* MoveThing 0x2db4e applies the root-motion delta, probes the floor at the new position and rejects/slides the
  move when the result is a wall; it snaps thing.y to the floor (details not transcribed).

## Section code triggers
Every frame (0x16ab5 → 0x2edb9) the code of the hero's current section (code word bits 0..13) is executed with
the hero as context (ExecCode 0x3059d). Sector codes therefore run continuously while standing in the section
(they use `Started/NotStarted/Finished` scene conditions to avoid re-triggering).

## Camera / view choice
UpdateCameraFromHero 0x2ee1d: camera = b2 of the hero's section (see 01). `DrawScene`/`DrawRoof` are script
keywords (0x14/0x15) only legal inside scene-related code ("Unexpected DrawScene…" otherwise).
`MapAreaHeight` (0x24, handler 0x30bfd) rewrites the working height (+7) of the sections of a MapArea
(MapArea records: name + up to 10 section indices, 0x4c8b2[name]).

## MoveThing(thing, delta) — 0x2db4e  (rev 2, 2026-11-27, read from code)
Only delta.x and delta.z are used (y comes from the floor). R = thing+0x94 (collision radius).
```
blocked = []                                           # list of directions (u16 angles), max 50
for other in things (flag 0x1000 = solid, other != self, state != 11 dead):
    d = other.pos − self.pos;  lim = (R_other + R_self)·3/4
    if |d.x|<lim and |d.y|<lim and |d.z|<lim:
        (ang, dist) = AngleDist(d.x, d.z)    # 0x1b9c6: ang = Atan2(dx,dz), dist ≈ |d| via table
        if dist < lim: blocked += ang
mv = Atan2(delta.x, delta.z)
for k in 5 probe directions a = mv + k·0x1000 … (mv, mv±0x1000, mv±0x2000):
    p = (pos.x + R·cos a, pos.z + R·sin a)     # note cos→x, sin→z here
    if |FloorYForThing(p) − pos.y| > 0x100: blocked += a
# choose response
for b in blocked:
    diff = (int16)(mv − b)
    if |diff| ≤ 0x1000 and thing+0x132 == 0: thing+0x132 = rand(0..99)     # "bumped" timer
    if |diff| ≤ 0x4000:
        if a blocker was already found on the other side: stuck = true
        elif |diff| < |bestDiff|: best = b, bestDiff = diff
if stuck: delta = 0; thing.flags |= 4
elif best: perp = best + (bestDiff < 0 ? −0x4000 : +0x4000)
           s = |cos(perp)·delta.x + sin(perp)·delta.z| >> 14
           delta.x = cos(perp)·s >> 14; delta.z = sin(perp)·s >> 14       # slide along the obstacle
new = (pos.x + delta.x, ?, pos.z + delta.z); new.y = FloorYForThing(new)
if |new.y − pos.y| ≤ 0x100: pos = new                  # step height 256 = 2 height units; instant snap
(else: no movement at all this event)
```
Map edge / empty cell: FloorY = 0x7fff → difference > 0x100 → blocked like a wall. Walls (kind 1/2/9/10 or
BlockActor/BlockAll in the section code) return −0x8000 → blocked.
In editor/"map" modes ([0x4517e]/[0x454a8]/[0x4519a]) the delta is added without collision.

## View cut (rev 2)
UpdateCameraFromHero runs once per frame **before** drawing (0x16ab0); the cut happens on the first frame the
hero's section names another camera — no hysteresis. The frame after a view load gets dt = 0 ([0x454ee]),
which is visible live as one dropped animation step per cut.

## rev 6 — section code word, MoveThing re-read, block tokens (read from code; live check below)

### Section code word (loader 0x2ca9f…0x2cad8, RunSectionCode 0x2edb9, FloorYForThing 0x2da6c)
```
file word w (LE u16, file record bytes 6..7):  bits 0..13 = code NAME index in the FAN file, 0x3fff = none
                                               bits 14/15 copied unchanged (visible / last-of-cell)
loader:   idx = w & 0x3fff
          mem = (idx == 0x3fff) ? 0 : merge[idx] + 1          # merge = name-merge table 0xc2dec (file name idx → global code idx)
          rec+2 = (w & 0xc000) | (mem & 0x3fff)
use:      m = rec+2 & 0x3fff;  if m == 0: none;  code = codes[m − 1]   # code table 0x4a71a (pointers)
```
So the **in-memory** word is "global code index + 1" (that is what the earlier note described), but the **file**
word is the plain name index, with 0x3fff (not 0) meaning "no code". Net effect for an implementation reading the
file: `code = merge[w & 0x3fff]` unless `w & 0x3fff == 0x3fff`. The merge table starts as the identity (0x2a221:
`merge[i] = i` for 1500 entries) and the single ECSTATIC FAN keeps it so, i.e. **code = w & 0x3fff directly** —
exactly what the engine found (start cell runs `intro`, forge cell (79,58) runs `forge3`).
Engine detail to fix: file word 0 is a valid code (name index 0), only 0x3fff is "none" (crates/engine world.rs
`section_code` treats 0 as none).
**Verified live** (rev 6 session, at control start, `re/work/saves/q1_sections_result.txt`): merge table 0xc2dec is
the identity for all 1500 entries; forge cell (79,58) = records 20409–20411 with in-memory words 0x0000, **0x001e**
(→ code 29 = `forge3`), 0x8000; start cell (93,50) = record 19113, word **0xc0a0** (visible + last, → code 159 =
`intro`). In-memory word − 1 = code index = the file's name index, so the file word is used directly.

### MoveThing 0x2db4e — exact probes (corrects the rev-2 transcription)
The rev-2 note "cos→x, sin→z" is right, but the angle it is applied to is **not** a yaw. All MoveThing angles come
from AngleDist 0x1b9c6 / `Atan2(eax = dz, edx = dx)` (0x2e002), i.e. **angle 0 = +x, 0x4000 = +z** (measured from
+x towards +z), while the behaviour code's yaw/target angle is `Atan2(dx, dz)` with 0 = +z, 0x4000 = +x
(0x1bdf5) and the walk direction is (sin yaw, cos yaw). Atan2(a, b) 0x21a22 returns the angle of the vector with
component a along the 0x4000 axis and b along the 0 axis. Inside MoveThing the convention is consistent, so with
`mv = AngleDist(delta.x, delta.z)` the probe in the walking direction is straight ahead. (An implementation that
takes mv from the yaw convention and then uses cos→x / sin→z probes 90°-mirrored points — walls ahead are never
seen, matching the engine's symptom.)
```
R = T+0x94 (200);  y0 = T.y (+0x80);  list B = []   (max 50 entries)
1. solid things: for O in world list, O != T, O.flags & 0x1000, O.mode != 11:
       d = O.pos − T.pos;  lim = (O.R + T.R)·3 >> 2   (= 300)
       if |d.x| < lim and |d.y| < lim and |d.z| < lim:  (a, dist) = AngleDist(d.x, d.z);  if dist < lim: B += a
2. mv = AngleDist(delta.x, delta.z).angle     (delta = the rotated MOVE_THING step; only x and z are used)
   probes, in this order:  mv, mv+0x1000, mv−0x1000, mv+0x3000, mv−0x3000      (±22.5°, ±67.5° — not ±45°)
       p = (T.x + (CosTab[a>>8]·R >> 14), T.z + (SinTab[a>>8]·R >> 14))     (y = y0)
       if |FloorYForThing(p, T) − y0| > 0x100: B += a
       (FloorYForThing with a thing also sets T+0x132 = 150 when the section is blocked by its code, see below)
3. for b in B (in list order):  diff = (int16)(mv − b)
       if |diff| <= 0x1000 and T+0x132 == 0:  T+0x132 = (rand16·100) >> 16          # "bumped" 0..99
       if −0x4000 <= diff <= 0x4000:
           if found and sign(diff) != sign(bestDiff) (diff < 0 vs >= 0):  stuck = 1    # loop continues
           elif !found or |diff| < |bestDiff|:  best = b; bestDiff = diff; found = 1
4. stuck:      delta = 0; T.flags |= 4
   elif found: perp = best + (bestDiff < 0 ? −0x4000 : +0x4000)
               s = |(Cos(perp)·delta.x + Sin(perp)·delta.z) >> 14|     (sign taken on the 16-bit value)
               delta.x = Cos(perp)·s >> 14;  delta.z = Sin(perp)·s >> 14
5. new = (T.x + delta.x, ·, T.z + delta.z);  new.y = FloorYForThing(new, NULL)   # NULL: no code blockers here
   if |new.y − y0| <= 0x100: T.pos = new  (y snaps to the floor)      else no movement
```
* Flag 4 ("stuck") is only set here; it is cleared by the behaviour's slot pass (0x1c869) every frame.
* The final check passes no thing, so only surface kinds 1/2/9/10, voids and steps > 0x100 stop the final move;
  BlockActor/BlockWanderers/BlockAll sections act only through the probes (and the Wander/Avoid probes).

### How "bumped" (+0x132) feeds the AI (Behaviour 0x1bed8…, 0x1c2b0)
* Set by: MoveThing step 3 (rand 0..99, only when 0, blocker within ±0x1000 of the move direction — i.e. the
  straight or ±22.5° probe, or a solid thing ahead) and by FloorYForThing(p, T) = 150 whenever a probe point (MoveThing,
  Wander or Avoid probes) lies in a section whose code blocks T. Decremented by dt every Behaviour call, floor 0.
* Used only in modes 1 and 10 (approach/chase): while bumped ≠ 0 the decision timer is forced to −1 (decide every
  frame), +0x92 is not reset, and the slot comes from **Avoid 0x1cc32** instead of the turn-to-target rule. Avoid =
  Wander's three-probe test at half distance (`>>15`): p0 = pos + (sin yaw, cos yaw)·R (one R ahead), side probes
  ±(cos, −sin)·R/2 (·5/4 while turning); masks as Wander (not turning: 0/6 → walk, 1/7 → +0x92 = rand16 and slot
  1000, 2/3 → +0x92 = 1 slot 5, 4/5 → +0x92 = −1 slot 3; turning: 0 → +0x92 = 0 walk, else keep turning). When the
  bumped timer runs out, the chaser goes back to turning towards its target. Modes 3 (Wander), 7 (fight) and the
  rest ignore +0x132.

### Block tokens (FloorYForThing 0x2da43) — corrections
* Only the **leading** block tokens of the section code are scanned: the loop stops at token 0 or at the first token
  that is not 0x40/0x41/0x42 (0x2dae5). In the data they always come first.
* 0x40 `BlockActor t`: blocks thing id t (`ref & 0xfff`). 0x41 `BlockWanderers`: blocks things with flag 2.
* **0x42 `BlockAll` blocks every thing except the hero** (`cmp thing, hero; je skip` — rev 3/4 said "blocks the
  hero", which is inverted). Used by `blockall` and by scene-trigger sections (`tri30`, …) to keep monsters out.
* Blocked → return −0x8000 and T+0x132 = 150; otherwise surface kind 1/2/9/10 → −0x8000 (no +0x132 change);
  else `(0x80 − rec[+7]) << [0x454b2]` (shift 7). No section → 0x7fff.
