# 04 · Actions, timing, interpolation, root motion, input

Confidence: read from code (timer rate to be confirmed live). VA = Ghidra address.

## Time base — GameFrame 0x1cf59
```
prev = Now; do Now = GetTicks() while Now == prev     # GetTicks 0x156c1 = INT 1Ah AH=0 (BIOS tick, 18.2065 Hz)
dt = (Now − prev) * 3                                 # [0x47b4c] is never set → always ×3
if [0x454ee]: dt = 0, [0x454ee] = 0                   # set after view loads / menus (no catch-up)
```
**One game tick = 1/(3·18.2065) s ≈ 18.3 ms (54.6 ticks/s)**; frames are paced to BIOS-tick changes, so the
game runs at ≤18.2 fps with dt = 3, 6, 9… (unless a sound driver reprograms the PIT and keeps the BIOS
counter at the faster rate — check live). Global time [0x47b60] is in BIOS ticks, not game ticks.
PSEUDO_ACTION a (duration) is in game ticks (1…2016, median 96 ≈ 1.76 s). → README's "1/70 s" is wrong.

## Records
Action (built from the FANT action chunk): `+2 duration, +4 first key, +0xc flags (PSEUDO_ACTION b),
+0x10 next action (PSEUDO_ACTION_2 a; −1 none), +0x12 last-used tick`.
Key: `+0 time u16, +2 next key, +6 first event (events linked by +0xa)`.
In-memory event: `+0 index (part/point/tri id), +2 type, +4 a, +6 b, +8 c`.
Running action ("AI") embedded in the thing at +0xa0: `+0 action*, +4 duration, +6 t (u16), +8 next key*,
+0xc flags (action flags, bit0 cleared, 0x40 set when started by the behaviour code), +0xd bit 4 = finished,
+0x10 repeat count`.

PSEUDO_ACTION(i = action id, a = duration, b = flags, c = next action or −1 (always −1 in the data)).
PSEUDO_ACTION_2(a = follow-on action index, ≥0 in 61 actions). Flag values used: 0,1,4,5,8,9,0xc,0xd,0x1c,0x1d,
0x800,0x804,0x805,0x808,0x80d,0x81c,0x81d.
| flag | meaning (code) |
|---|---|
| 0x01 | loop: at the end wrap to the start (else hold the last pose unless a follow-on action exists) |
| 0x02 | scripted/scene timing: t and key times are in **ticks**, not fractions; ABSOLUTE_POS = world; never set in action files |
| 0x04 | at every wrap re-base the root-motion frame (ResetActionFrame) — continuous walking |
| 0x40 | (runtime) started by the behaviour code; actions in repertoire slots 36–45 also get it |
| 0x08, 0x10, 0x800 | rev 3: no runtime test found — the running copy (thing+0xac) is only ever tested for 0x01 and 0x40 (0x1bbef, 0x1c6af, 0x1c7ac, 0x1c8cf), and no `test …+0xc` of an action record with 8/0x10/0x800 exists in the game code; probably editor/tool-only (inferred) |

## Advancing an action — 0x1d4e7 (normal), 0x1d3ea (flag 2)
```
# normal (fractional) actions, dt in game ticks
remaining = ((0x10000 − t) * dur) >> 16
while dt > remaining:
    if next < 0 and !(flags & 1):  t = 0xffff; Interpolate(t); return            # hold at end
    dt −= remaining
    FinishAndRewind()   # 0x1d603: apply every remaining key event in full, next key = first, t = 0,
                        #          if flags&4: ResetActionFrame()
    if next >= 0: switch to action[next] (dur, keys, flags; t = 0)
    remaining = dur
t = min(0xffff, t + (dt << 16) / dur)
Interpolate(t)
```
Flag-2 actions: `t += dt` (ticks) and finish when `t > dur`.

## Interpolate(t) — 0x1d777  (this is how blending works)
```
for each key k (from AI.next) with k.time ≤ t:
    apply all events of k in full (ApplyEvent 0x1dc62)        # target values reached
    AI.tPrev = k.time ; AI.next = k.next
if AI.next exists:
    f = ((t − AI.tPrev) << 14) / (AI.next.time − AI.tPrev)   # 1.14
    for each event e of AI.next:  InterpEvent(e, f)          # 0x1e5ea: cur += (target − cur)·f >> 14
    if first key and !(flags&2): RelaxUntouched(f)           # 0x1d8b9
AI.tPrev = t                                                 # !! next frame interpolates from here
```
Because `tPrev` is advanced to `t` every frame and the update is `cur += (target − cur)·f`, every channel moves
**linearly from whatever value it had when the key segment started to the key value** — the previous action's
pose is the start of the first segment, so there is no explicit cross-fade: switching actions blends
automatically over the new action's first key interval.

InterpEvent per type:
* ROTATE: `rot_i += (int16)(target_i − rot_i)·f >> 14` (16-bit wrap ⇒ shortest way); marks +0x134 |= 2.
  (If the part had absolute flag 0x200 it is first converted back to a relative rotation, 0x1f5da.)
* OFFSET, VECTOR1, VECTOR2, POSITION: plain linear (no wrap).
* SCRIPT_MOVE: thing pos linear; SCRIPT_TURN: thing angles with 16-bit wrap.
* ROTATE_THING / MOVE_THING: root motion, below.
`RelaxUntouched` (0x1d8b9): parts whose change mask from previous actions (+0x136) is not touched by the current
action move towards their DEF_* values with the same f (POSITION snaps to DEF_POSITION).

## Root motion
At action start (and at every wrap if flag 4) **ResetActionFrame** 0x1d67c:
```
T.M = Ry(ang.y)·Rx(ang.x)·Rz(ang.z);  T.refM (+0xc0) = T.M;  T.refPos (+0x84) = T.pos
T.lastRot (+0x26..+0x2a) = 0;  T.lastMove (+0x2c..+0x30) = 0
for parts: changedMaskOld(+0x136) |= changedMask(+0x134); changedMask = 0
```
MOVE_THING(a,b,c) and ROTATE_THING(a,b,c) values are **cumulative from the action start**:
```
ROTATE_THING (applied or interpolated):  d = (target − lastRot)[·f>>14];  lastRot += d;  T.ang += d   (per component, no wrap)
MOVE_THING:                              d = (target − lastMove)[·f>>14]; lastMove += d;
                                         MoveThing(T, T.refM · d)   # 0x2db4e: collision + floor (05)
                                         UpdateThingSector(T)       # 0x2f3f7
```
So displacement is expressed in the actor frame at action start (x right, y down, z forward), rotated by the
start orientation — not by the current one.

## Repertoire slots and keyboard (player behaviour mode 4, 0x1c4d0)
Keyboard ISR 0x34364 keeps make/break flags (scan set 1, extended E0 keys ignored):
`0xb8690..0xb8698` = numpad 7,8,9,4,5,6,1,2,3 (NumLock-off numpad / arrows on the keypad), `0xb8699` space,
`0xb869a` Z, one-shot flags: Q,A,D,C,P(pause),W,M, F1–F4/F5–F8/F9–F12 (run codes `Key_F1_4`, `Key_F5_8`,
`Key_F9_12` with the hero), Esc (menu).
Slot chosen each update (first match wins):
| keys | slot |
|---|---|
| KP4+KP8 or KP6+KP8 | 1 (keep walking while turning) |
| KP7 | 0 | 
| KP8 | 1 (forward) |
| KP9 | 2 |
| KP4 | 3 (turn left — **yaw decreases**, rev 4 live) |
| KP5 | 4 |
| KP6 | 5 (turn right) |
| KP1 | 36 + PickupCandidate(part 1 = left hand) (36–40; keeps current if already in 36–40 and still running) — rev 4: 0 low/1 medium/2 high pick-up, 3 nothing in reach, 4 hand full → put down (09) |
| KP2 | 7 (back) |
| KP3 | 41 + PickupCandidate(part 0 = right hand) (41–45) |
| none | 1000 = idle: random one of slots 18–23 (24–29 while space is held) |
Repertoire record: `rep+2+2·slot` = action index (REP_ENTRY), −1 = none (→ idle). Starting an action (0x1c7c6):
AI = {action, dur, t=0, keys, flags (|0x40 for slots 36–45)}, ResetActionFrame, thing.slot(+0x90) = slot.
A new slot is only taken when it differs from the current one and the current action is interruptible
(thing flag 0x40 or AI flag 0x40 clear) — see 0x1c78c.
rev 4: complete behaviour/AI/combat description in **09-ai-combat.md** (supersedes this paragraph).
Other behaviour modes (thing +0x7c): 0 idle(1000), 1/10 turn toward target (slot 1, 3 or 5 by angle
±0x1000), 2 approach (±0x6000), 3 follow script (0x1c946), 4 player, 5/9 hit reactions (slots 31–35),
7 fight AI (random slots 9–11 or 0/2/4 by distance < 700), 8 stun (34/35), 11 dead (state set by 0x1ba58),
12 → slot 3, 13 → slot 5.

## Live verification (rev 2, 2026-11-27, DOSBox)
* dt: a scene (flag-2) action's t advanced by exactly 3 per BIOS tick; frames paced at each BIOS tick.
* Keyboard: KP8 → flag 0xb8691 → hero slot 1 (walk). Hero walk action: dur 60, flags 0x1d, last MOVE_THING
  (16,0,672) ⇒ 672 units per cycle; measured ≈ 658/cycle incl. one dt=0 frame at a view cut. A second walk with
  dur 41 was also seen (other repertoire entry / surface). KP4 turns towards larger yaw, KP6 smaller.
  **rev 4 corrections:** KP4 *decreases* yaw (the rev-2 numbers 0xb800 → 0x6caf are a decrease; re-measured
  0xc800 → 0x7779). The 41- vs 60-tick walks are the walk actions of *different repertoires* (f_walk / f_run /
  f_steal … selected by the F-key mode codes and `fdinhe_rep`), see 09 "Player".
* Displacement = Ry(yaw)·(0,0,+z) i.e. (x,z) += (sin yaw, cos yaw)·dz ✔.
* Startup: main → 0x23581(0) = reset world, PlayScene(scene 0 "Start_scene"), hero behaviour mode := 4.
  Player control begins when the last flag-2 script action of the hero ends (≈ 2210-tick final script).

## rev 4 — additions
* Running-action record: `+0xe` = high byte of SPAWN_ACTION c (unused otherwise), `+0x10` repeat count: 0 = loop
  forever, n = play n times (StartRunningAction sets 0 if the action has flag 1 else 1; SPAWN_ACTION sets c & 0xff).
  The `+0xd & 4` (= flags 0x400) "finished" bit is set by AdvanceScript when a flag-2 action passes its duration or a
  counted action played its last pass.
* Idle actions are started with `flags & ~1` (never loop) and re-picked at random when they end; forced actions
  (ForceAction) get `(flags & ~1) | 0x40` (must finish). See 09 "Starting a slot".
* Action `+0x12` last-used BIOS tick is written every frame the action runs (used by the action cache).
* poseSource word 0xcba28[thing] = action id + 1 when an action whose first key has events is started — used to
  rebuild the pose when the thing is swapped back in (07).

## rev 6 — follow-on actions (PSEUDO_ACTION_2) and ForceAction, re-read (0x1d4e7, 0x1c657…0x1c8f7, 0x1bbc2, 0x31e7f)
### Advance 0x1d4e7 exactly
```
if ai.action == 0: T.flags |= 0x0400 (static); return
rem = ((0x10000 − t) · dur) >> 16
if dt > rem and action.next(+0x10) < 0 and !(ai.flags & 1):  Interpolate(0xffff); T.flags &= ~0x0400; return
while dt > rem:
    dt −= rem
    FinishAndRewind 0x1d603          # apply all remaining keys in full, key = first, t = 0, flag 4 → ResetActionFrame
    if action.next >= 0:             # FOLLOW-ON: taken whenever the record has one — ai flags are NOT consulted
        LoadAction(next) 0x31cfa;  A = actions[next] ("following action not found" if missing)
        ai.action = A; ai.dur = A.dur; ai.t = 0; ai.key = A.firstKey
        ai.flags = A.flags            # !! replaces the whole word: the runtime 0x40 bit (and bit 0 handling) is lost
    rem = ((0x10000 − t) · dur) >> 16        # = dur after a rewind
t = min(0xffff, t + (dt << 16) / dur);  Interpolate(t);  T.flags &= ~0x0400
```
Consequences (read from code):
* The follow-on is taken for **every** action that has one, including actions started with ai flag 0x40 (hand slots
  36–45, ForceAction) — but the follow-on runs with the follow-on record's own flags, **without 0x40**. It is therefore
  interruptible by the next slot request, and thing flag 0x40 ("finished") is *not* set at the switch (it is set only
  when ai == 0 or a non-looping action sits at t = 0xffff, 0x1c8c0).
* The "hold at the end" test is done once, before the loop: only the first action is checked for "no follow-on and
  not looping". A follow-on that itself has no follow-on and no loop flag, reached with dt left over, wraps
  (FinishAndRewind) instead of holding if dt exceeds its whole duration — practically never (dt ≤ a few ticks).
* `pickuplow r` → `putdownlow r`: the pick-up finishes with the grab key applied (FinishAndRewind applies the
  INTERACT 1), then `putdownlow r` starts with flags without 0x40. On the next Behaviour call with KP3 released the
  player rule asks for slot 1000; `canSwitch` = `slot != T.slot and !(ai.flags & 0x40)` is true → the idle replaces
  the put-down before its INTERACT 2 key, and the hero keeps the sword (matches the live observation). While KP3 is
  still held the rule keeps slot 41–45 (current slot in range and thing flag 0x40 clear), so holding the key long
  enough plays the put-down and drops the object again. (inferred from code; consistent with the rev-5 live pick-up)

### ForceAction (keyword handler 0x30950 → 0x31e7f)
`ForceAction t a`: t = thing ref (things[] 0x4800a), a = action id < 1000; LoadAction(a); **T+0x120 = pointer to the
action record** (0x31e7f is just that store). Nothing else happens at once. The forced action starts at the
thing's next Behaviour call (step 2, 0x1bbc2):
```
f = T+0x120
if T.mode in {5, 11} or T.hp <= 0: f = 0       # note: hp must be > 0 (hp == 0 also blocks)
if f and T.ai.action and (T.ai.flags & 0x40) and !(T.flags & 0x40): f = 0   # a must-finish action is still running
if f:  ai = {f, f.dur, t 0, f.firstKey, flags = (f.flags & ~1) | 0x40};  ResetActionFrame
       if mode not 8/9: T.flags &= ~0x2000;   T.slot = −1;  T.flags &= ~0x40;  T+0x120 = 0
```
When blocked, +0x120 is **kept** (retried every frame, not dropped) — and while it is non-zero the thing cannot be
struck (HitPart skips V+0x120 ≠ 0, 09). After the start the same Behaviour call continues with the mode rules; the
slot request cannot replace the forced action (ai flag 0x40), and Advance with this frame's dt runs at the end of the
same call, so the first frame already advances the forced action by dt. A forced action with a follow-on drops the
0x40 protection when it chains (see above).
