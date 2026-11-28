# 09 · Behaviour modes, AI, combat, hit points, death (rev 4)

Confidence: **read from code** (Behaviour 0x1bb1a…0x1c8f7, wander 0x1c946, avoid 0x1cc32, regen 0x1cee2, hit test
0x1fde8/0x1fff3, pickup 0x1faed/0x1fc92, GameFrame death check 0x1d251) unless marked **verified live** (DOSBox,
2026-11-27, see re/work/shots/shots.md shot09/shot10). VA = Ghidra address. `rand()` = Watcom `rand` 0x36a37 (15-bit);
the code always uses `r = (u16)(rand()*2)` i.e. a 16-bit value with bit 0 clear; `rand(n)` below = `(r*n) >> 16`.

## Thing fields used here (thing record)
| off | field |
|---|---|
| +0x02 | flags: 0x0001 in world · 0x0002 **wanderer** (BlockWanderers, CheckActor, survives swap-out) · 0x0004 stuck (MoveThing could not move) · 0x0008 active/drawn · 0x0010 re-base root motion before next MOVE/ROTATE_THING · 0x0020 **pickable** (weapons/objects: flags 0x0361) · 0x0040 **action finished / interruptible** · 0x0080 hidden from enemies (MakeHidden; cleared every frame) · 0x0200 prepared this frame · 0x0400 static (background cache) · 0x0800 already baked into the background layer (rev 5; not "hidden") · 0x4000 forgettable when far (ForgetDistant 0x2fbdf, rev 5) · 0x1000 **solid** (collides) · 0x2000 **invulnerable** (CantBeHit; also set while reacting to a hit) |
| +0x7c | behaviour mode (table below) |
| +0x90 | current repertoire slot (−1 none, 1000 idle) |
| +0x92 | wander turn direction (0 = walking straight, >0 turning right/slot 5, <0 left/slot 3) |
| +0x94 | radius R (collision, reach) |
| +0xa0… | running action (04) |
| +0xe2 | mode timer in game ticks (idle/wander duration; death timer 200 for the hero) |
| +0xe4 | aggression, init 0x7fff; a thing attacks/approaches only if > 0x3000; set to 0x7fff when hit (mode 8) |
| +0xe6 / +0xe8 | hit points / maximum (init 100/100, scripts set e.g. hero 400, werewolf 10000) |
| +0xea | hero hand state (pickup bookkeeping: 0/1/2 → 3/4/5 while holding, see below) |
| +0xec | holder part (this thing is carried) |
| +0x118 | pointer to the current repertoire record (cached from +0x11c each frame; record +2+2·slot = action index, +0x6a bit 2 in-use, +0x6c last used tick) |
| +0x11c / +0x11e | repertoire index / default repertoire (ACTOR_REP) |
| +0x120 | pending forced action (ForceAction) |
| +0x124 | pickup candidate (set by PickupCandidate) |
| +0x128 | scene whose script the thing runs |
| +0x12c / +0x12e / +0x130 | codes (0-based, −1 none): **"gethit"** (run with the thing itself when its HP change), **"hit"** (run when this thing's strike lands, ctx = victim), **start** (InitThing). THING_CODE a/b/c minus 1 |
| +0x132 | "bumped" timer: set to rand 0…99 by MoveThing when the move is blocked within ±0x1000 of the walking direction; decremented by dt |
| +0x134 | decision timer (ticks) |
| +0x136 | subtitle colour (THING_FLAGS c in the actor file) |

## Behaviour modes (+0x7c) — complete
| mode | name | decision rule (when +0x134 < 0, see below) | slot chosen every frame |
|---|---|---|---|
| 0 | idle | target & target.hp ≥ 0 & aggression > 0x3000: dist < 900 → 7, dist < 4000 → 1. Else timer: `e2 >= 0: e2 -= dt`; expired → mode 3, e2 = rand(1200)+60 (demo `-d` and mode 0: mode 12 or 13 at random, e2 = rand(60)) | 1000 (idle) |
| 1 | approach (turn+walk to target) | target & hp ≥ 0: dist < 900 → 7; dist < 8000 → 10; else → 3. No target → 0, e2 = rand(600)+60 (hero: rand(60)+60) | bumped ≠ 0 → Avoid(); else \|dturn\| < 0x1000 → 1 (walk) else dturn > 0 → 3, < 0 → 5 |
| 2 | evade (turn away + walk) | target & aggressive: dist < 900 → 7; dist < 2000 → 1. Then dist > 1800 → 3 | \|dturn\| > 0x6000 → 1, else dturn < 0 → 3, else 5 |
| 3 | wander / free | target & aggressive: dist < 900 → 7, dist < 8000 → 1; then dist < 900 → 2 (non-aggressive things evade); else e2 timer as mode 0, expired → 0 with e2 = rand(600)+60 | hero or flags & 0x4002: Wander(); else 1000 |
| 4 | **player** | stays 4 while [0x451c4] (player has control) and T is the hero; else → 3 | keyboard (04; corrected table below) |
| 5 | dying | when the action finished (flag 0x40): MakeDead → 11 | keep current slot |
| 6 | dormant | when flag 8 (active) is set → 3 | 1000 |
| 7 | fight | target & hp ≥ 0: dist < 900 → 7; dist < 8000 → 10; else 3. No target → 0 | see "Fight" |
| 8 | got hit (set by the hit code / CauseGetHit) | aggression = 0x7fff | hp ≥ 0: slot 34 (p≈1/3) or 35 (p≈2/3), mode := 9; hp < 0: slot 31 (1/3) or 32 (2/3), mode := 5, dead bit 0xc7e64[id] \|= 4 |
| 9 | hit reaction playing | when finished (flag 0x40): mode 0, e2 = −1 (decide at once) | keep current slot |
| 10 | chase (= 1 with longer range) | target & hp ≥ 0: dist < 700 → 7; dist < 8000 → 10; else 3. No target → 0 | as mode 1 |
| 11 | dead | hero only: e2 -= dt down to 0 (death timer, GameFrame ends the game at 0) | none (−1) |
| 12 / 13 | turn in place (demo idle) | as mode 0 | 3 / 5 |
Any other value: fatal "unknown behaviour mode". Verified live: hero 4 → 9 (slot 35) when struck by dragon2 →
5 (slot 31) when hp < 0; NPCs chasing the hero are in mode 10 (dragon2, two bats, the rampant knight; shot09).

## Behaviour(T, dt) 0x1bb1a — exact order
```
1. repertoire cache: if T.rep >= 0: if T.repPtr(+0x118) is not reps[T.rep]: release old (+0x6a &= ~2), LoadRep(T.rep)
       0x31e90, T.repPtr = reps[T.rep];  repPtr.+0x6c = now.   T.rep < 0: release, repPtr = 0
2. forced action: f = T.+0x120; ignored if mode 5/11 or hp <= 0.  If f and not (T.ai running with ai.flags & 0x40 and
       !(T.flags & 0x40)): start f with ai.flags = (f.flags & ~1) | 0x40 (forced actions never loop and must finish),
       ResetActionFrame; unless mode 8/9: T.flags &= ~0x2000; slot = −1; T.flags &= ~0x40; +0x120 = 0
3. target:  T == hero: if [0x451c4] (player in control): target = none; (mode := 4 unless 5/8/9/11)
                       else (demo autoplay): nearest thing with a repertoire whose slot 34 exists, not held by the hero,
                       within dist < 1000, repertoire name != "rampant"; stop searching at dist < 700
            T != hero: target = hero if hero exists and hero.mode not 5/11
            target.flags & 0x80 (MakeHidden) → no target
   with a target: dx,dy,dz = target.pos − T.pos;  ang = Atan2(dx, dz)   (0 = +z, 0x4000 = +x)
                  dist = max(|dx|,|dz|) + min(|dx|,|dz|)/2             (octagonal approximation, C division)
                  dturn = (int16)(T.yaw − ang)
                  if |dy| > 0x300: dist = 0x7fff, dturn = 0             (target on another level: ignored)
   no target: dist = 0x7fff, dturn = 0
4. timers: bumped(+0x132) = max(0, bumped − dt)
   decision timer +0x134: if T is not the hero and mode not in {5,8,9,11} and not ((mode 1 or 10) and bumped):
        +0x134 −= dt (only while >= 0);  otherwise +0x134 = −1 (decide every frame)
   if mode != 3 and not ((mode 1 or 10) and bumped): +0x92 = 0
5. if +0x134 < 0: +0x134 = rand(20); mode transition (table above, column "decision")
6. slot = per-mode slot rule (table above) — evaluated every frame, with dist/dturn of this frame
7. start the slot's action (below);  8. advance the running action by dt (04), set flag 0x40 when it ends
```
Perception: there is no line-of-sight or facing test. The only limits are the distance thresholds (700/900/2000/
4000/8000), the |dy| ≤ 0x300 level test, the 0x80 hidden flag and the aggression threshold. Things not in the world
list (swapped out, 07) do not run at all; wanderers keep running off-screen.

## Starting a slot (0x1c657…0x1c865)
```
if slot < 0: skip (no change)
if T.repPtr == 0 or rep[slot] < 0: slot = 1000
canSwitch = (T.flags & 0x40) or (slot != T.slot and (T.ai.action == 0 or !(T.ai.flags & 0x40)))
if slot == 1000:
    if canSwitch (note: for idle the "slot != T.slot" test is against 1000):
        a = rep[18 + rand(6)]  (rep[24 + rand(6)] while the SPACE key is held, [0x44d79] — global, affects all things)
        if a >= 0: load, ai = a with flags = a.flags & ~1 (idle animations play once, then a new one is picked)
        else ai = 0
        ResetActionFrame; unless mode 8/9: T.flags &= ~0x2000
elif canSwitch:
    a = rep[slot]; load; ai = a with its own flags (loop allowed); if 36 <= slot <= 45: ai.flags |= 0x40
    ResetActionFrame; unless mode 8/9: T.flags &= ~0x2000
T.slot = slot (also for 1000)
T.flags &= ~(0x40 | 0x04)
if ai: ai.action.lastUsed(+0x12) = now; if its first key has events: poseSource 0xcba28[id] = actionId + 1
Advance(ai, T, dt) 0x1d4e7
if ai == 0: T.flags |= 0x40      elif !(ai.flags & 1) and ai.t == 0xffff: T.flags |= 0x40; ai = 0
```
So looping actions (walk/run, flag 1) are replaced as soon as another slot is requested; non-looping ones started with
0x40 (pickup slots 36–45, forced actions) always play to the end; other non-looping ones (attacks, turns, get-hit) can
be replaced only when a *different* slot is requested — the per-mode rules keep requesting the same slot, so in
practice they finish. Invulnerability (0x2000) set by a hit is removed by the next action start outside modes 8/9.

## Fight (mode 7) slot rule
```
if |dturn| >= 0x800: turn (dturn > 0 → slot 3, else 5)
else if T is not the hero:
    cur = T.slot;  if cur in 9.. (and != 1000) and !(T.flags & 0x40): keep cur          # attack still playing
    r = rand16
    dist < 700:  r > 0xc000 → 9, r > 0x8000 → 10, r > 0x4000 → 11, else 1000
    dist >= 700: r > 0xc000 → slot 1 and mode 10, r > 0x9000 → 9, > 0x6000 → 10, > 0x3000 → 11, else 1000
    if slot in 9..11 and rep[slot] < 0: slot = 41 + PickupCandidate(right hand)          # creatures without attacks use the hand slots
else (hero in demo autoplay): same with attack slots 0, 4, 2 (keypad 7, 5, 9) instead of 9, 10, 11
```

## Wander (mode 3) 0x1c946 and Avoid 0x1cc32
Probe three points with FloorYForThing (05) and set a bit when `|floor − T.y| > 0x100` (wall/step/void):
```
s = sin(yaw)·R, c = cos(yaw)·R   (>>14 for Wander, >>15 = half distance for Avoid)
p0 = (x + 2s, z + 2c)                                   bit 1  straight ahead
+0x92 == 0: p1 = p0 + (−c, +s), p2 = p0 + (+c, −s)      bits 2, 4  (one R to each side)
+0x92 != 0: p1 = p0 + (−c − c/4, +s + s/4), p2 = p0 + (c + c/4, −s − s/4)   (wider while turning)
not turning (+0x92 == 0): mask 0 → walk (1) | 1 or 7 → +0x92 = rand16, stop (1000) | 2,3 → +0x92 = 1, slot 5 |
                          4,5 → +0x92 = −1, slot 3 | 6 → walk
turning (+0x92 != 0):     mask 0 → +0x92 = 0, walk | else keep turning (+0x92 > 0 → 5, < 0 → 3)
```
Avoid (modes 1/10 while bumped) is the same routine at half the probe distance. MoveThing (05) itself slides along
obstacles. BlockWanderers in a section code makes those sections walls for flag-2 things only (05).

## Repertoire slot meaning (hero rep `f_walk`, rep 0; others follow the same layout)
| slot | f_walk action | used by |
|---|---|---|
| 0 / 2 / 4 | hit left / hit right swing / dodge | KP7 / KP9 / KP5 (hero attacks); NPC demo autoplay |
| 1 | walk 7 start (→ walk loop via PSEUDO_ACTION_2) | KP8, approach |
| 3 / 5 | turn start l / r | KP4 / KP6, turning AI |
| 7 | walk backward start | KP2 |
| 9–11 | (hero: to_frog…; creatures: attacks, e.g. werewolf hit/hit3/hit2) | fight mode |
| 12–17 | special (frog, dragon, armour, swap) | ForceAction from codes |
| 18–23 | stand 1–6 | idle |
| 24–29 | fight stands | idle while SPACE is held |
| 30–32 | end face / belly / back (deaths) | 31/32 chosen when hp < 0 |
| 33–35 | get hit face / belly / back | 34/35 chosen when struck |
| 36–40 | left hand: pick up low / medium / high / nothing / put down | KP1 + PickupCandidate(part 1) |
| 41–45 | right hand: same | KP3 + PickupCandidate(part 0); creatures without attack actions |
| 46, 47 | !!!!pickup, !!!!pickup2 | not referenced by the behaviour code |
**A thing can only be struck if its repertoire has slot 34** (rep+0x46 ≥ 0) — hit test and autoplay targeting both
require it. The walk/run/sneak variants are separate repertoires (see "Player"); the 41-tick and 60-tick walks of
rev 2 are the walk actions of two different repertoires (f_walk vs f_run …), not two slots.

## Player (mode 4) — corrected and completed
Keyboard → slot (0x1c4d0), first match wins:
| keys | slot |
|---|---|
| KP4 + KP8, or KP6 + KP8 | 1 |
| KP7 | 0 (attack: hit left) |
| KP8 | 1 (walk/run forward) |
| KP9 | 2 (attack: hit right swing) |
| KP4 | 3 (turn left = **yaw decreases**, verified live 0xc800 → 0x7779) |
| KP5 | 4 (dodge) |
| KP6 | 5 (turn right, yaw increases) |
| KP1 | left hand: if the current slot is 36–40 and the action is still running (flag 0x40 clear) keep it; else 36 + PickupCandidate(part 1) |
| KP2 | 7 (back) |
| KP3 | right hand: same with 41–45 and part 0 |
| none | 1000 (idle: stands 18–23, or fight stands 24–29 while SPACE is held) |
* **SPACE** ([0xb8699] → [0x44d79] each input poll 0x12441) only switches the idle set to the "fight stand" slots
  24–29 (and counts for AnyKeyPressed). It has no other effect in the engine.
* **The three mode keys are the F-key groups**: F1–F4 run code `Key_F1_4` = SetSceneFlag "mode_stealth" (clear
  mode_walk, mode_run), F5–F8 → "mode_walk", F9–F12 → "mode_run"; each then runs code `fdinhe_rep`, which picks the
  hero repertoire from the flags: weapon in right hand (sword/goldsword/warhammer/knife) → `f_stel_s`/`f_walk_s`/
  `f_run_s`; holding the relic after "altar_g" → `f_holy_s/w/r`; HP ≤ 200 → tired `f_trd_rs` (`f_trd_rl` with relic);
  broom → `f_bal_w`; special flags → frog/hermine/armour reps; otherwise `f_steal` / `f_walk` / `f_run`
  (default = run when no mode flag is set). `fdinhe_rep` also runs as the hero's "gethit" code, i.e. after every HP
  change, and from the pickup/drop codes. Live: after the start scene the hero has rep 0 = f_walk.
  Slot 1 per repertoire (start action → loop via PSEUDO_ACTION_2): **f_walk** "walk 7 start" 75 ticks → "walk 7"
  **60** ticks (flags 0x1d); **f_run** "run 3 start" 55 → "run 3" **41** ticks (flags 5); **f_steal** "=startwalk"
  156 → "=walk" **186** ticks (0x1d). So the rev-2 41-tick walk was the run (F9–F12 / default), 60 = walk (F5–F8),
  186 = sneak (F1–F4).
* `ActivatedBelow n` (cond 0x18) = the number of parts of all drawn things is below n (a performance guard used by
  codes before starting extra scenes) — not related to the player.

## Picking up and using objects
PickupCandidate(handPart) 0x1faed → 0…4 (result added to slot 36 or 41):
```
if handPart == 0 or handPart.held: return 4                       # hand full → slot 40/45 "put down"
front = (T.x + 2R·sin(yaw), T.z + 2R·cos(yaw))                    # R = T.+0x94 (sin·R >> 13)
best = nearest thing O with O.flags & 0x20 (pickable), O != T, O not held, |O.x − front.x| <= 2R,
       |O.z − front.z| <= 2R, approx dist <= 2R
T.+0x124 = best; if none: return 3                                 # slot 39/44 "nothing"
dy = (T.y − 2R) − O.y:  dy < −R → 0 (low, near the floor)  |  dy > R → 2 (high)  |  else 1 (medium)
```
The chosen pick-up action then contains `INTERACT part=hand kind=1` at the grab key (07): the candidate is attached
to the hand (PlaceHeld follows the hand every frame, 07) and the INTERACT code b−1 runs; "put down" actions contain
`INTERACT kind=2` which leaves the thing where the hand is. Hero hand state +0xea: pick up 0→3/1→4/2→5, drop
3→0/4→1/5→2 (bookkeeping only; nothing else reads it besides save games). `SwapHands` swaps the held things of
parts 0 and 1 (code `swap` = SwapHands + `fdinhe_rep`; the `swap` action is forced when a weapon is in the left
hand). `InRightHand t` / `InLeftHand t` always test the **hero's** hands (parts 0 / 1), whatever the ctx thing.
There is no "use" verb: objects act through their INTERACT cues and the codes run by section triggers (e.g.
`IF InLeftHand "relic" …`).

## Hit detection — INTERACT kind 0 (0x1fff3 → 0x1fde8 per part)
A strike is an `INTERACT i=part a=0 b=code` cue in an attack action (758 in actions, 456 in scenes). When the key
is applied:
```
Strike(part P, code b): re-solve the attacker's chain to P (0x1f0e6 + 0x1954e);  HitPart(P, b)
    if P holds a thing W: Solve(W); for every part Q of W: HitPart(Q, b)          # the weapon's parts strike too
HitPart(P, b):  A = P.thing;  carrier = A.holder ? A.holder.thing : none          # A may be a held weapon
  for V in world list:
    skip V if: V has no repertoire or rep slot 34 < 0 | V == A | V == carrier | V is held by A
    (ang, d) = AngleDist(P.joint.x − V.x, P.joint.z − V.z)                         # P.joint = part +0x18 (world)
    skip unless d < V.R(+0x94) and −0xa00 < P.joint.y − V.y < 0x200
    skip if V.mode in {5, 11} or V.flags & 0x2000 (invulnerable) or V.+0x120 (forced action pending) or V.scene
    if carrier/attacker "hit" code exists (A.+0x12e >= 0):  ExecCode(A.hitCode, ctx = V)    # replaces the default
        then if V.gethit code (+0x12c) exists: ExecCode(V.gethit, ctx = V)
    elif b != 0: ExecCode(codes[b−1], thing 0)            # cue-specific code, no context, no default damage
    else:  V.mode = 8; V.flags |= 0x2000; V.hp −= 40; V.gethit code (ctx V)        # default
```
* The hurt volume is a vertical cylinder: radius = the victim's thing radius +0x94 around its position, from
  0x200 below to 0xa00 above the victim's origin (y grows downwards, origin at the feet). The striking point is the
  **joint position (+0x18) of the cue's part** (and of each part of a held weapon), not its ellipsoid surface.
* Whose "hit" code: `A = P.thing`. For the hand part A is the hero (weapon damage via `fdinhe hit`); for the parts
  of a held weapon A is the *weapon thing*, which has no codes → if only the weapon (not the hand joint) reaches the
  victim, the cue's code b / the default 40 applies. When the hand already hit, the victim is invulnerable (0x2000
  from CauseGetHit) and the weapon parts skip it.
* Multiple victims can be hit by one cue; one victim can be hit once per cue per strike (the default path makes
  it invulnerable until its reaction ends).
* Weapons: the hero's "hit" code (`fdinhe hit`, actor fdinhe THING_CODE b) is, from its tokens:
  `CauseGetHit; IF SceneFlagged "hithit" AdjustHitPoints −2000 ELSEIF InRightHand "sword" −40 ELSEIF "goldsword" −50
  ELSEIF "warhammer" −40 ELSEIF thing 99 (knife) −30 ELSE −15 ENDIF` — ctx = victim. **Damage dealt by the hero:
  fists 15, knife 30, sword/warhammer 40, gold sword 50.** (Note: the formats crate's `Code.lines` source text is
  truncated for this code; the token stream is authoritative.) Creatures without a "hit" code deal the default 40.
* **Verified live**: dragon2 (no codes) striking the hero: hp 400 → 210 → 15 → −20 within ~10 s, all steps
  ≡ −40 per hit + 5 per regeneration tick; hero mode 9/slot 35 after a hit, mode 5/slot 31 at hp < 0.

## Hit points, regeneration, death
* InitThing: hp = maxHp = 100 (07); scripts override (`start fdinhe`: SetHitPoints 400 / SetFullHitPoints 400;
  werewolf 10000; the start code runs at InitThing and on first LoadSceneActors). Live: hero 400/400.
* AdjustHitPoints/SetHitPoints/regeneration run the thing's "gethit" code (+0x12c) after changing hp (06).
* **Regeneration** 0x1cee2, called from GameFrame whenever `now/100` (BIOS ticks) changes, i.e. every 100 BIOS
  ticks ≈ 5.49 s: every world thing with hp < maxHp gets hp += 5 (clamped) and its gethit code runs. (Dead things
  too — they are only skipped by being out of the world.)
* Hit reaction: mode 8 → slot 34/35, mode 9 until the action ends → mode 0 (decides immediately). The victim is
  invulnerable (0x2000) from the hit until its next action start outside modes 8/9 — i.e. for the whole reaction.
  `CauseGetHit` (script) = the same as the default hit without damage.
* hp < 0 when mode 8 is processed → slot 31/32 (death action), mode 5, dead bit 0xc7e64[id] |= 4 (persistent: the
  thing is restored dead after swap-out/load, and scenes containing it can no longer start — 07). hp == 0 is still
  alive (`hp >= 0` test).
* MakeDead 0x1ba58 (end of mode 5, or `MakeDead t`): mode 11, release the repertoire, rep = −1, flags |= 0x400
  (static), +0xe2 = 200, dead bit. A dead thing is no longer solid for MoveThing (state 11 skipped), cannot be hit
  (mode 11) and is swapped out when off-view.
* **Hero death / game over** (GameFrame 0x1d251, after drawing): if hero.mode == 11 and hero.e2 <= 0 (200 game ticks
  ≈ 3.7 s after MakeDead): pick an ending by the current camera index (camera records 26 bytes at 0x10f48c,
  [0xcc228] = active camera): cameras {5, 6, 42} → `EndScen2` (female `EndScn2F`); cameras {44, 85, 103, 111} →
  `EndScen1` (female `EndScn1F`); otherwise random 50/50 between the two. PlayEndScene 0x2374e: dt = 0, abort the
  rest of the frame ([0x45291] = 1), reset the world state (0x234a1), LoadScene, LoadSceneActors, **hero pointer
  := the thing of the scene's first script**, StartScene. The end codes chain: EndScen1 → `RepeatScene "End1";
  ForceEscapeKey` (End1's end code repeats End1 and forces Esc again), i.e. the death scene loops behind the
  main menu until the player starts or loads a game. **Verified live**: hero died in view 17 → EndScen2 (camera 111,
  werewolf as "hero", subtitle "What are you looking at, you?!...", shot10).

## Targeting summary for implementers
Enemy = any non-hero thing with a repertoire running Behaviour. All of them target the hero; whether they attack is
decided by aggression (+0xe4 > 0x3000, initial 0x7fff → every creature is aggressive unless a script lowers it —
no keyword does, so effectively always) and by having attack actions (slots 9–11 or the hand slots). Peaceful
NPCs are kept peaceful by codes/scenes (scripts, ForceAction, MakeRep to repertoires whose slots are idles) and by
lacking slot 34 (cannot be hit). Targets with flag 0x80 (MakeHidden, re-applied every frame by section codes) are
ignored.

## rev 5 — live pick-up and strike (DOSBox, `re/work/shots/combat/`, see shots.md)
* Sword (thing 22) appears only through scene 23 `forge3` (section code `forge3`, forge cell (79,58), camera 82),
  ending at (7040,−512,−3696). Hero 3–4 hundred units away facing it, **KP3 → right-hand pick-up** worked: sword
  holder = hero part 0, hero +0xea 0 → 3, hero repertoire switched to 35 (sword set, via fdinhe_rep), sword keeps
  mode 7 and flags 0x0329 (0x20 pickable, 0x08 drawn). (verified live)
* KP9 (slot 2, 81-tick right swing) next to the rampant knight (max hp 0 from `rampantstart`): the knight went mode
  7 → 11 (dead), dead bit 0xc7e64 & 4 set, +0xe2 = 200, its hp field stayed 100 — the hit landed but the exact
  death path for max hp 0 was not traced (inferred: MakeDead from the hit/HP check).
* The held sword is itself hittable: dragon2's attacks reduced the **sword's** hp to 25 and put it into mode 9 /
  slot 35 while the hero lost 155 hp. (verified live) An engine must keep held weapons in the world list as
  ordinary things (HP, behaviour mode) — they are only placed by PlaceHeld.

## rev 6 — answers to the engine's open questions (read from code unless marked)

### Correction: the per-mode slot rule runs only on decision frames (0x1bfaa)
`if T+0x134 >= 0: slot = T.slot` (0x1c64c) — the mode-transition switch (0x1bfe1) **and** the slot switch
(0x1c287) are both skipped. So the table column "slot chosen every frame" is wrong for NPCs: on non-decision frames
the requested slot is the current one, which (via `canSwitch = T.flags & 0x40 or …`) only restarts the same slot
when its action has finished (thing flag 0x40) — a finished turn/attack/idle is replayed (idle: re-picked at
random) until the next decision. The hero (+0x134 forced to −1), things in modes 5/8/9/11 and modes 1/10 while
bumped decide every frame.
Decision timer: at each decision `+0x134 = rand(20)` (0..19, before the mode switch); each later Behaviour call
`if +0x134 >= 0: +0x134 −= dt`, and the decision happens in the same call once it is < 0. With dt = 3 a decision
comes every ⌈(r+1)/3⌉ frames (r = 0..2 → next frame).

### Mode timers (+0xe2) are decremented per decision, not per frame
Modes 0/12/13 (0x1c02b) and 3 (0x1c0e8 → 0x1c035): `if e2 >= 0: e2 −= dt` happens **inside the decision branch**,
i.e. only on decision frames and only by that frame's dt. An idle/wander period of e2 game ticks therefore lasts
≈ e2 × (frames per decision) frames — about 3–4× longer in real time than e2 ticks. Expiry: mode 0/12/13 → 3 with
e2 = rand(1200)+60 (demo `-d` and mode 0: mode 12 + (rand16 <= 0x7fff), e2 = rand(60)); mode 3 → 0 with
e2 = rand(600)+60 (hero rand(60)+60). The hero's death timer (mode 11) decides every frame → per frame.

### Evade (mode 2, 0x1c19a) — one chain
```
if target and target.hp >= 0 and aggression > 0x3000:
    if dist < 900: mode 7;  elif dist < 2000: mode 1          (done)
if mode unchanged and dist > 1800: mode 3                      # reached when not aggressive, or 2000 <= dist
```
(`jl 0x1c00e` / `jl 0x1c020` leave the switch; the 1800 test is the fall-through.) No target → dist 0x7fff → 3.
Mode 2 slot (decision frames): |dturn| > 0x6000 → 1 (walk, i.e. facing away), else dturn < 0 → 3, else 5.
Other decision rules re-checked: mode 1 and 7 (same code 0x1c137): no aggression test — dist < 900 → 7, < 8000 →
10, else 3; no target/hp < 0 → 0 with e2 = rand(600)+60 (hero rand(60)+60). Mode 10 (0x1c173): < 700 → 7, < 8000 →
10, else 3. Mode 4 (0x1c1db): [0x451c4] == 0 → 3; else stays 4 only for the hero. Mode 6 (0x1c212): flag 8 set → 3.

### Who sets thing flag 8 (drawn/active) again for an off-screen wanderer
* **UpdateThingSector 0x2f3f7**, called after every MOVE_THING application (ApplyEvent 0x1de2d, InterpEvent
  0x1e7a6): thing playing a flag-2 script → flag 8 set; else flag 8 set and its section's visible bit (code word
  bit 14 of FindSection(pos), 0x2f3d2) clear → clear flag 8 (0x2f967); flag 8 clear and section visible → set it
  (0x2f952). So a wanderer that walks back into the visible area is re-flagged by its own root motion.
* **SwapIn 0x2f55d** at every view load (0x2ef63 loop over known things): a thing already loaded, not held, is the
  hero or plays a flag-2 script → flag 8 + AddToWorld; otherwise if its section is visible → same. Thus a wanderer
  standing still is re-flagged when the view changes to one in which its section is visible.
* SwapOut 0x2f460 (view load, first loop): not held, not hero, no flag-2 script, section not visible → detach what
  it holds, clear flag 8; then wanderers (flag 2) that are not dead, and dying things (mode 5), **stay in the
  world**; everyone else is saved (pos/angles/rep/hp arrays) and removed.
* AddToWorld 0x1b5f6 itself sets flags 8|1 and zeroes ai, scene, repPtr, +0x132. Held things get flag 8 from the
  holder (0x2f89c).
Behaviour still runs for things without flag 8 (only drawing and the mode-6 wake-up test use it).

### Death path with max hp 0 — the rampant knight (re-traced)
* Nothing in the engine kills on `maxHp`: regeneration (0x1cee2) only adds while hp < max (with max 0 it never
  runs), AdjustHitPoints (0x30e80) is `hp += n` without clamp, SetHitPoints only stores. Death happens only by
  (a) mode 8 processed with hp < 0 → slot 31/32, mode 5, dead bit, then MakeDead when that action finishes, or
  (b) `MakeDead t` (0x1ba58 directly).
* The knight (thing 400, rep `rampant` 74, no gethit/hit codes) has slots 9/10/11 = action 725 `rampant_stand`, and
  that action contains **`INTERACT part 17 kind 4 code 1342 = endrampant` = `MakeDead "rampant"`**; slots 30–35 are
  all `ramp_end`. So as soon as the knight enters fight mode (dist < 900) and picks an "attack" slot, the cue kills
  it directly: mode 11, rep −1, flags |= 0x0400, +0xe2 = 200, dead bit 0xc7e64 |= 4 — hp untouched (100). That is
  the rev-5 observation (mode 7 → 11, hp 100); the sword swing was coincidental (a knight in mode 11 is skipped by
  HitPart). Confirmed by the rev-5 dumps: c03 shows the knight in mode 7 **slot 11 running a 256-tick action** (=
  rampant_stand, dur 256) at t 4608, c04 shows mode 11 with slot still 11, hp 100 (read from code + data, consistent
  with the live dumps). `rampantstart` = `SetFullHitPoints 0` only
  suppresses regeneration. If the hero's strike lands first (mode 7, knight not yet dead): `fdinhe hit` →
  CauseGetHit + AdjustHitPoints −40 → hp 60 ≥ 0 → slot 34/35 = `ramp_end` as a "get hit" reaction, mode 9 → 0.
* Roles: +0xe6 hp (signed, death test `hp < 0` in mode 8 only; ForceAction needs hp > 0; Behaviour target test
  `target.hp >= 0`), +0xe8 max (regeneration cap only, set by SetFullHitPoints/X100), +0xe2 timer (MakeDead = 200;
  only the hero's is counted down in mode 11 → game over at 0). Dead bit 0xc7e64[id] & 4: set by mode-8 death and
  MakeDead; makes SwapIn restore the thing as mode 11 and blocks scenes containing it (07).

### HitPart 0x1fde8 exact (supersedes the rev-4 pseudo-code where they differ)
```
A = P.thing;  carrier = A.holder(+0xec) ? A.holder.thing : 0
for V in world list:
  skip unless V.repPtr and rep slot 34 >= 0
  skip if V == A or V == carrier or (V.holder and V.holder.thing == A)
  (a, d) = AngleDist(P.joint.x − V.x, P.joint.z − V.z);  skip unless d < V.R and −0xa00 < P.joint.y − V.y < 0x200
  skip if V.mode in {5,11} or V.flags & 0x2000 or V+0x120 (forced action pending) or V+0x128 (in a scene)
  if A.hitCode(+0x12e) >= 0:
      if codes[A.hitCode]: ExecCode(codes[A.hitCode], ctx V)   else: V.hp −= 40   (no mode change!)
      if V.gethit: ExecCode(V.gethit, ctx V)
  elif cue code b != 0:  ExecCode(codes[b−1], ctx none) via 0x30585 ("Can't find code in Hit" if missing)
  else:  V.mode = 8; V.flags |= 0x2000; V.hp −= 40; if V.gethit: ExecCode(V.gethit, ctx V)
```
(The `cmp V, hero` before both `hp −= 40` has no branch — a removed hero exception; the hero takes damage.)
Strike 0x1fff3: re-solve chain to P, HitPart(P, b); then if P holds W (+0x138): solve W, HitPart(Q, b) for each
part Q of W (list +0x1e / +0x4c). **Held-weapon damage:** the hand-part pass uses A = hero → `fdinhe hit`
(weapon-dependent 15/30/40/50 + CauseGetHit); the weapon-part pass uses A = the weapon thing, which has no hit code
→ the cue code b (0 in all 1213 hero/creature strike cues but one, b = 958) → **default: mode 8, 0x2000, −40,
whatever the weapon**. A victim hit by the hand pass is already invulnerable (CauseGetHit) and is skipped by the
weapon pass, so per cue a victim takes either the hero's weapon damage (hand joint in the cylinder) or 40 (only
the weapon's parts reach). The carrier (hero) and anything held by the weapon are never hit by it.

### rand — Watcom `rand` 0x36a37 (exact)
```
state (u32) at 0x47414, initial value 1 (DATA), per-thread pointer from 0x36a31
rand(): state = state·0x41c64e6d + 0x3039 (mod 2^32);  return (state >> 16) & 0x7fff
```
`srand` (0x36a5f) has **no caller**: the generator is never seeded — the sequence starts at state 1 when the program
starts and is never reset (NewGame/Load do not touch it). The game always uses `r16 = (u16)(rand() << 1)` and
`rand(n) = (r16·n) >> 16`. All 18 call sites (the complete list; no script keyword uses rand):
| call | use |
|---|---|
| 0x1bfb8 | decision timer +0x134 = rand(20) — every decision of every thing (the hero: every frame) |
| 0x1c05b | mode 0/12/13 timer expired → mode 3, e2 = rand(1200)+60 |
| 0x1c071, 0x1c08c | demo/attract only: mode 12/13 choice (r16 <= 0x7fff → 13), e2 = rand(60) |
| 0x1c104 | → mode 0 (from 3, or 1/7 without target): e2 = rand(600)+60 |
| 0x1c127 | same for the hero: e2 = rand(60)+60 |
| 0x1c375, 0x1c3a7 | NPC fight slot (mode 7): dist < 700 / ≥ 700 thresholds |
| 0x1c45b, 0x1c49a | hero fight slot in demo autoplay |
| 0x1c5df | mode 8, hp >= 0: slot 35 if r16 <= 0xaaaa else 34 (the `cmp 0x5555` before is dead code) |
| 0x1c606 | mode 8, hp < 0: slot 32 if r16 <= 0xaaaa else 31 |
| 0x1c6de, 0x1c6fc | idle choice: rep[18 + rand(6)] / rep[24 + rand(6)] (SPACE held) — only when an idle is (re)started |
| 0x1cbbb | Wander mask 1/7: +0x92 = r16 (sign → turn direction; r16 == 0 → "not turning") |
| 0x1ceb4 | Avoid mask 1/7: same |
| 0x1d2fa | hero death in a camera outside both lists: ending 50/50 (r16 > 0x8000 vs ≤ 0x8000) |
| 0x2e03c | MoveThing: bumped +0x132 = rand(100) |
Call order = world-list order of the Behaviour/MoveThing calls within GameFrame; to be deterministic the same way an
engine must start from state 1 at program start, keep the state across games, and make exactly these calls in the
same order (including the intro, which runs Behaviour for every thing in the world).
