# 07 · Scenes and remaining events

> **rev 4 (2026-11-27): the sections marked "rev 4" below supersede the rev-1 text where they differ.** Read from code
> (FANT loader 0x2b357, StartScene 0x323c6, GameFrame 0x1cf59, ApplyEvent 0x1dc62) + data statistics over all
> 732 scenes / 669 actions / 323 actors (scratch query tool `re/work/q`, see 00-setup).

Confidence: field *types* read from the name-merge loader (0x2c55e table: each event field that is a name index is
remapped through the matching table, which tells what it refers to); runtime semantics partly inferred.

## Field types (from the merge-names pass 0x2c68c)
| event | i | a | b | c |
|---|---|---|---|---|
| PSEUDO_SCENE | scene id | camera (rev 4) | **scene** (linked scene, always −1, unused) | **code** (run at the end, −1 none; 0-based) |
| PSEUDO_SCENE_2 | | **code** | | |
| PSEUDO_SCRIPT | | length | flags | **thing** |
| NEXT_SCENE | | **scene** (+ inline name string when i≠0) | | |
| PSEUDO_ACTION | action id | duration (game ticks) | flags | **action** (next, unused: always −1) |
| PSEUDO_ACTION_2 | | **action** (follow-on) | | |
| SPAWN_ACTION | | **action** | | |
| MOVE_ACT / RAND_ACT | **thing** (if ≥0) | | | **action** |
| RAND_INFO | **thing** | | | |
| INTERACT | part | kind | 0,1,4: **code**; 3: **thing**; 5: **sound** | |
| ADD_THING / ADD_PART_TO_THING | thing/part ids | | | |
| THING_CODE | | **code** (hit) | **code** (get-hit) | **code** (start) |
| ACTOR_REP | | **repertoire** | | |

## Running scenes
`PlayScene`/`RepeatScene` (06) instantiate the scene: every PSEUDO_SCRIPT track becomes a running action of its
thing with **action flag 2** set — so scene key "frames" are **game ticks** (1/54.6 s, same clock as actions,
advanced by dt in 0x1d3ea), SCRIPT_MOVE / SCRIPT_TURN set absolute world position / angles (interpolated
linearly, turn with 16-bit wrap), and ABSOLUTE_POS is world-absolute. When the hero runs a flag-2 action the
camera is taken from the scene (`0x2eb8f(scene camera)`) instead of the hero's section (0x16a85).
When a scene's scripts finish, scene state bit 4 is set (0xc8a1c) and the scene's end code (PSEUDO_SCENE c /
PSEUDO_SCENE_2 a) runs (0x1d134…0x1d22b).

## Other thing/part events (ApplyEvent 0x1dc62 handlers)
* `BACKGROUND a`: a=0 → thing flag 0x0400 (drawn into the static background layer), a=1 → clear.
* `THING_FLAGS a` → thing +2 (flags). Observed: 0x301/0x303/0x305/0x321/0x340/0x341/0x343/0x361/0x1301/0x1303/0x1341.
  Known bits: 0x0008 drawn, 0x0040 interruptible-now, 0x0400 background, 0x0800 hidden, 0x0010 pending re-base.
* `START_POSITION` → +0x96, `HELD_OFFSET/ROTATE` → +0xf0/+0xf6, `HELD_OFF_LEFT/ROT_LEFT` → +0xfc/+0x102 (pose of
  an item when held in the right/left hand; used by INTERACT 3 attach, 0x16789).
* `ADD_PART` (if the part slot is empty) / `CUT_PART` (0x23bd4) add or delete a part at run time.
* `COLOUR a` → +0xcc; `DEF_*` → default values (relaxation targets, IK bone lengths).
* `ADD_POINT`, `OFFSET_POINT`, `ADD_TRIANGLE (3 point ids)`, `COLOUR_TRIANGLE (front, back)`,
  `TRIANGLE_FLAGS (a, mask b)` build the triangle list drawn by DrawTriangle.
* `INTERACT` kinds (rev 4: 0 = strike, 1 = pick up — see the rev-4 table below): 0 → 0x1fff3(part, code), 1 → 0x1fc92(part, code),
  2 → 0x1fa4c(part) (drop), 3 → attach thing b to this part (hold), 4 → run code b, 5 → play sound b with volume
  `clamp((0x2000 − (|dx|+|dz| approx distance to hero + |dy|) [−0x400 for flag-2 actions]) >> 6, 0, 127)·vol/100`.
* `REORIENT_THING` → 0x1fa3d; `SPAWN_ACTION` → 0x1ecd6 (start another action on a thing).


---------------------------------------------------------------------------------------------------------------
## rev 4 — In-memory records built by the loader (0x2b357, scene part 0x2bb22…0x2bd90)
Raw event as read from the file: `+0 i, +2 type, +4 a, +6 b, +8 c` (all i16). Scene record (alloc 0x1adf5):
| off | field | from |
|---|---|---|
| +0x00 | scene id | PSEUDO_SCENE i |
| +0x02 | camera index (used while the hero plays one of the scene's scripts) | PSEUDO_SCENE a |
| +0x04 | first script (linked by script +0x18) | PSEUDO_SCRIPT |
| +0x0c | "linked scene" | PSEUDO_SCENE b — **−1 in all 732 scenes, no runtime reader** |
| +0x0e + 2·i | NEXT_SCENE i: a | NEXT_SCENE (i = 0…4) |
| +0x32 + 25·(i−1) | NEXT_SCENE i ≥ 1: name, ≤ 24 chars + NUL at +0x4a+25(i−1) | inline string |
| +0x96 bit 0 | **in the playing list** (set by StartScene, cleared when the scene completes) | runtime |
| +0x98 | end code (0-based code index, −1 none; −1 if FAN version < 8) | PSEUDO_SCENE c |
| +0x9a | "during" code, run every frame while the scene plays (0-based, −1 none) | PSEUDO_SCENE_2 a |
| +0x9c | next scene in the playing list (head [0xb86c0]) | runtime |
| +0xa0 | BIOS tick of the last frame it was playing | runtime |
**NEXT_SCENE is editor-only:** every scene has exactly five NEXT_SCENE events i = 0…4, all `a = 999`, names empty
(i ≥ 1 carry an empty string). Nothing at run time reads +0x0c/+0x0e/+0x32; chaining is done by the end/during codes
(`RepeatScene`/`PlayScene` statements). An implementation can ignore NEXT_SCENE and PSEUDO_SCENE b.

Script record (alloc 0x1ae8a, appended to scene +4, next = +0x18):
`+0 thing id (PSEUDO_SCRIPT c), +2 embedded action record` — i.e. a script *is* an action: `+2+0 (unused id), +2+2 = +4
duration = PSEUDO_SCRIPT a, +2+4 = +6 first key, +2+0xc = +0xe action flags = PSEUDO_SCRIPT b`.
PSEUDO_KEY a → 0x1b52c inserts a key (sorted by time) into the current script; if the action has flag 2 and the key
time > duration, the duration is raised to it. Every other event goes into the current key via 0x1b496, which keeps
the key's events **sorted by a per-type priority (descending, stable within equal priority)**:
| priority | event types |
|---|---|
| +2 | CUT_PART |
| +1 | ADD_PART, SCRIPT_MOVE, SCRIPT_TURN |
| 0 | everything else (ROTATE, OFFSET, POSITION, VECTOR*, COLOUR, FLAGS, ACTOR_REP, MOVE/ROTATE_THING, …) |
| −1 | ANCHOR_PART, LOOSEN_JOINT, UNLOOSEN_JOINT, 2_PART_LIMB, FIX_PART, UNFIX_PART, UNMAKE_LIMB, REORIENT_THING, INTERACT, DEF_ROTATE…DEF_POSITION |
| −2 | BACKGROUND |
(table at 0x47b78, filled at 0x12f45…; the same insertion is used for action keys). So within one key: parts are cut,
then created, the thing is placed, poses are set, then structural changes / INTERACT cues, BACKGROUND last.

PSEUDO_SCRIPT b (= action flags of the script) values in the data: 2 (1400 scripts), 0x22 (102), 6 (5), 0x26 (1).
* 2 = tick timing (always set for scripts).  4 = re-base root motion at every wrap (irrelevant: scripts do not loop).
* **0x20 = disabled track**: StartScene, LoadSceneActors, the "actors alive" test and both completion tests skip
  scripts with `script+0xe & 0x20` — the thing is neither loaded nor driven, and the scene does not wait for it.

PSEUDO_ADJUNCT (0x205d8, 17 bytes: `+0 a, +2 b, +4 c, +0xc (byte) i`) / PSEUDO_ADJUNCT_2 (`+6 a, +8 b, +0xa c`, then
linked into the current key's adjunct list key+0xa, chained by +0xd). **No scene, action or actor on the disc contains
PSEUDO_ADJUNCT*, and no runtime code reads key+0xa** — editor annotations; ignore.

Event types that never occur in the shipped data (so an implementation may stub them): SPAWN_ACTION, ANCHOR_PART,
LOOSEN_JOINT, UNLOOSEN_JOINT, FIX_PART, UNFIX_PART, UNMAKE_LIMB, POINT_TO_POINT, ABSOLUTE_POS, ABSOLUTE_ROT,
REORIENT_THING, PSEUDO_ADJUNCT(_2), MOVE_ACT, RAND_ACT, RAND_INFO, VECTOR3 (actors only, no handler). 2_PART_LIMB
occurs 4× (scenes 395/746, parts 18 and 39). Their handlers are still described below for completeness.

Counts per container: scenes — ROTATE 105972, POSITION 35584, PSEUDO_KEY 17263, OFFSET 14967, SCRIPT_MOVE 12065,
SCRIPT_TURN 11416, INTERACT 2963 (kinds 0:456 1:3 2:99 3:77 4:723 5:1605), VECTOR1 2357, VECTOR2 1692, DEF_* 705 each,
COLOUR 653, FLAGS 331, ACTOR_REP 318, ADD_PART 51, CUT_PART 40, BACKGROUND 23, ROTATE_THING 19, COLOUR_TRIANGLE 14,
MOVE_THING 3. Actions — ROTATE 53919, POSITION 20171, OFFSET 11099, MOVE_THING 2052, ROTATE_THING 1335, INTERACT 1678
(0:758 1:16 2:16 4:264 5:624), ADD_PART 150, CUT_PART 102, ACTOR_REP 17, OFFSET_POINT 22, DISP_PNT 8, FLAGS 8, BACKGROUND 1.

## rev 4 — Scene state word 0xc8a1c[id] (u16, saved in the save game)
| bit | meaning | set | cleared |
|---|---|---|---|
| 0x2 | started | StartScene | NewGame (0x234cb: `&= 0xf1`) |
| 0x4 | finished | completion (below) | StartScene; NewGame |
| 0x8 | user flag (SetSceneFlag/ClearSceneFlag/SceneFlagged) | script | NewGame |
| 0x1 | "loaded" bookkeeping, cleared by the unloader 0x2a2f7 | | |
"Playing" is not a state bit: `NotPlaying s` = `!(started) || finished`. The playing list membership is scene +0x96 bit 0.

## rev 4 — PlayScene vs RepeatScene (handlers 0x307f3 / 0x3086a)
```
PlayScene s:   if s >= 1000 or state[s] & 2: return            # never restarts a scene that was ever started
RepeatScene s: if s >= 1000: return
               if scene loaded and (scene+0x96 & 1) and (state[s] & 2) and !(state[s] & 4): return   # currently playing
both then:     LoadScene(s) 0x3227f            # scenes\NAME.fan (or archive chunk); sets [0x454ee]=1 (dt=0 next frame)
               if !scene: error "Missing scene"
               if !ScriptActorsAlive(scene) 0x3237f: return     # any enabled script's thing has the dead bit (0xc7e64[id] & 4)
               LoadSceneActors(scene) 0x320a6
               StartScene(scene) 0x323c6
```
(rev-1 text in 06 said "+0x96 bit 0 = once bit" — wrong: it is the in-playing-list bit.) So RepeatScene restarts
from tick 0 any scene that is not currently running, including one that already finished; PlayScene is one-shot
for the whole game (until NewGame/load clears the state).

LoadSceneActors (0x320a6), for every enabled script (thing id ≥ 0):
```
if things[id] not loaded: load actors\NAME.fan / archive chunk; InitThing 0x166c5 (below)
    if per-thing state 0xc7e64[id] & 2 (known before): restore pos 0xca2b8[id], angles 0xcae70[id],
        rep 0xc3f80[id], hp 0xc4368[id]; if 0xc7e64[id] & 4: mode(+0x7c) = 11 (dead)
AddToWorld(thing) 0x1b5f6                        # list [0xb86ec]; flags |= 9; ai = 0, scene = 0, +0x118 = 0, +0x132 = 0
if !(0xc7e64[id] & 2): 0xc7e64[id] |= 2; maxHp = hp = 100; run start code (+0x130)
```
InitThing 0x166c5: `flags &= 0xf3f6` (clears 1, 8, 0x400, 0x800), mode = 0, +0xe4 aggression = 0x7fff, slot = −1,
+0xea hand state = 0, +0xec holder = 0, +0x114 = now − 10000, rep(+0x11c) = default rep (+0x11e, = ACTOR_REP of the
actor file), +0x118 = 0, scene = 0, ai = 0, every part's held thing = 0, hp = maxHp = 100, run start code (+0x130).

## rev 4 — StartScene (0x323c6) — how tracks become running actions
```
state[id] |= 2; state[id] &= ~4
if scene not in playing list: push front ([0xb86c0], link +0x9c); scene+0x96 |= 1
for each enabled script with a loaded thing T:  T.scene(+0x128) = scene; T.ai.action(+0xa0) = &script+2
if the hero has a script: SetSceneCamera(scene+2) 0x2eb8f                      # camera switch at scene start
for each enabled script with thing T:
    ResetActionFrame(T) 0x1d67c                       # refM/refPos = current pose, lastMove/lastRot = 0
    T.flags |= 8 (active/drawn); if !(T.flags & 0x400): AddToWorld(T)
    mark every spawned action of T finished (+0xc = 0x400) and purge them (0x1eda2)
    if script has a key at time 0:                   # "absolute start": reset the actor
        r = T.rep; ResetActorPose(T) 0x1abc6; T.rep = r
        T.anchor(+0xb6) = T.firstPart(+0x1e); T.angles(+0x8a..) = 0; T.refM(+0xc0) = I
    T.scene = scene; T.ai.action = &script+2
    StartRunningAction(&T.ai) 0x1b44c                # t=0, dur=script len, flags, next key = first, +0xe=0,
                                                      # repeat(+0x10) = (flags&1) ? 0 : 1
    if first key has events: poseSource 0xcba28[id] = (sceneId+1) | 0x8000
    AdvanceScript(&T.ai, T, 0) 0x1d3ea               # applies the t=0 key immediately (same frame)
```
The thing's **behaviour mode (+0x7c) is not touched** by a scene. While `T.ai.action` has flag 2 the per-frame
update calls only the script advance (no behaviour, no keyboard, no ForceAction pick-up); so control is suspended
for every thing that has a script in the scene, for exactly the script's length.

## rev 4 — Per-frame scene update (GameFrame 0x1d06e…0x1d237)
```
for T in world list:
    if T.ai.action and T.ai.action.flags & 2:                       # running a scene script
        if !(T.ai.flags & 0x400):                                   # not finished
            for a in T.spawned (+0x9c list): AdvanceScript(a, T, dt)
            AdvanceScript(&T.ai, T, dt);  purge finished spawned actions
        else:                                                       # finished last frame
            T.ai.action = 0; T.flags |= 0x40 | 0x400                 # free for behaviour; static
            sc = T.scene; T.scene = 0
            if no enabled script of sc is still running (things[id].ai.action == &script+2):
                state[sc.id] |= 4; if sc.endCode >= 0: ExecCode(endCode, thing=0, part=0)
    else:
        T.flags &= ~0x80        # MakeHidden flag is cleared every frame; section codes re-set it every frame
        Behaviour(T, dt) 0x1bb1a                                    # 09-ai-combat.md
for sc in playing list:
    if no enabled script of sc still runs: state |= 4; unlink; sc+0x96 &= ~1          # (end code already ran above)
    else: sc+0xa0 = now; if sc.duringCode >= 0: ExecCode(duringCode, 0, 0)
```
Note the order: the end code runs inside the thing loop on the frame after the last script reached its end, **with
no context thing**; the during code runs after all things were updated, every frame including the first frame
(StartScene happens inside some code; the during code first runs in the same GameFrame's scene pass if the start
happened during the thing loop, else next frame).
AdvanceScript 0x1d3ea for flag-2 actions: `t += dt; if t > dur: FinishAndRewind (apply all remaining keys fully),
t = dur, ai.flags |= 0x400 (finished)` else Interpolate(t). Afterwards **thing flag 0x0400 ("static", drawn into the
cached background) is set iff the next key exists and has no events**, else cleared — a held pose is rendered once
into the background layer. (0x400 is also what BACKGROUND a=0/1 sets/clears.)
Camera: while the hero's ai.action has flag 2, the view comes from the scene camera (0x16a85 → 0x2eb8f(scene+2));
after the script ends the next UpdateCameraFromHero picks the section camera again (01/05).
After a scene the thing's ai is empty and flag 0x40 is set, so the behaviour code immediately chooses a slot for the
current mode (hero: mode 4 → keyboard/idle). NewGame sets hero mode 4 after StartScene (06).

## rev 4 — "Swap in / swap out" and the pose source word 0xcba28 (needed to resume scenes correctly)
At every view load (0x2ed43): for every thing with 0xc7e64 bit 2:
* SwapOut 0x2f460: if not held, not the hero, not running a scene script, and its section is not visible in the new
  view (section word bit 14, 0x2f3d2): detach what its parts hold, clear flag 8, and — unless it is a *wanderer*
  (flag 2) that is not dead, or it is dying (mode 5) — save pos/angles/rep/hp to 0xca2b8/0xcae70/0xc3f80/0xc4368
  and RemoveFromWorld 0x1b64c (+0x114 = now−1). Wanderers keep running off-screen.
* SwapIn 0x2f55d: things already loaded but out of the list are re-added if visible (hero / scene actors always);
  unloaded things whose saved position is visible are loaded, InitThing'ed, restored from the arrays (dead bit →
  mode 11), AddToWorld, hp = maxHp = 100 and start code run (sic: the restored hp is overwritten), and then **the
  last animation is replayed instantly to its end**: `src = 0xcba28[id]`; `src & 0x8000` → scene (src&0x7fff)−1:
  find this thing's script, (key at 0 → ResetActorPose), StartRunningAction, FinishAndRewind with [0x45542]=1 (only
  event types whose descriptor has bit 0x100 are applied — pose events, no INTERACT/code/sound), then ai = 0,
  scene = 0. Else action src−1 the same way. 0xcba28[id] is written when a scene script starts (scene|0x8000), when the
  behaviour starts an action whose first key has events (action id+1), and cleared while the thing is held.
* Then 0x2f89c re-adds held things whose holder is drawn.

## rev 4 — Every remaining event handler (ApplyEvent 0x1dc62, jump table 0x1db3e; "part" = thing.parts(+0x54)[i])
Descriptor table 0x4e042[type] (u16): bit 0x10 → `i` is a part id (no-op if absent), 0x20 → `i` is a triangle id
(thing +0xd6 array), 0x40 → `i` is a point id (thing +0xda array), 0x100 → applied during instant replay ([0x45542]).
| event | handler | exact effect |
|---|---|---|
| ROTATE a,b,c | 0x1dfc1 | part.rot(+0x26) = (a,b,c); part.flags &= ~0x4200; changed \|= 2 |
| OFFSET | 0x1dfe8 | part.+0x2c = (a,b,c); 0x29a60 (recompute); changed \|= 4 |
| POSITION | 0x1e012 | part.+0x10e = (a,b,c); flags &= ~0x4200; changed \|= 1 |
| VECTOR1 | 0x1e059 | part.+0x68 = (a,b,c); 0x21bfe (max radius, normalised radii); 0x1ebda; changed \|= 0x10 |
| VECTOR2 | 0x1e08a | part.+0x6e = (a,b,c); 0x29af1; changed \|= 8 |
| COLOUR a | 0x1e0b4 | part.+0xcc = a; changed \|= 0x20 (b ignored) |
| TYPE a | 0x1e0cb | part.+4 = a |
| FLAGS a,b | 0x1e0d8 | part.flags = (flags & ~b) \| a |
| DISP_PNT | 0x1e03c | part.+0x56 = (a,b,c) |
| DEF_ROTATE/OFFSET/VECTOR1/VECTOR2/POSITION | 0x1e52b… | part.+0x9e/+0xa4/+0xb0/+0xb6/+0x114 = (a,b,c) |
| DEF_COLOUR a / DEF_FLAGS a | 0x1e5ab/0x1e5bb | part.+0xc4 / +0xc6 = a |
| ADD_PART a (i = parent part) | 0x1e0f6 | if thing.parts[a] empty: new part = child of part i (0x1affd), id a, thing.parts[a] = it |
| ADD_PART_TO_THING a | 0x1dd36 | new top-level part (child of the thing root), id a |
| CUT_PART (i) | 0x1e111 → 0x23bd4 | delete part i (and its subtree) from the thing |
| ADD_THING a | 0x1dd56 | (actor files) new thing, id a, things[a] = it; becomes the "current thing" [0x452a4] while loading |
| ACTOR_REP a | 0x1e518 | thing.rep(+0x11c) = a (repertoire switch from inside an animation) |
| THING_FLAGS a | 0x1df4b | thing.flags = a (whole word) — only in actor files |
| THING_CODE a,b,c | 0x1df5b | thing.+0x12c = a−1 ("gethit": own HP changed), +0x12e = b−1 ("hit": my strike landed, ctx = victim), +0x130 = c−1 (start) |
| START_POSITION | 0x1dea1 | thing.+0x96..+0x9a = (a,b,c) (actor files) |
| HELD_OFFSET / HELD_ROTATE | 0x1dec3/0x1dee5 | thing.+0xf0 / +0xf6 = (a,b,c): pose when held in part 0 (right hand) |
| HELD_OFF_LEFT / HELD_ROT_LEFT | 0x1df07/0x1df29 | thing.+0xfc / +0x102: pose when held in part 1 (left hand) |
| BACKGROUND a | 0x1df97 | a=0: thing.flags \|= 0x400 (static/background); a=1: clear; other: nothing |
| ROTATE_THING / MOVE_THING | 0x1dd81 / 0x1ddc5 | root motion (04); **first, if thing flag 0x10: ResetActionFrame, clear 0x10** |
| REORIENT_THING | 0x1df8a → 0x1fa3d | thing.flags \|= 0x10 → the next ROTATE_THING/MOVE_THING re-bases the root-motion frame on the current pose |
| SCRIPT_MOVE | 0x1de37 | thing.pos = (a,b,c) (skipped in editor modes unless [0x4519a]==1); then ResetActionFrame |
| SCRIPT_TURN | 0x1de71 | thing.angles(+0x8a) = (a,b,c); ResetActionFrame |
| SPAWN_ACTION a,b,c | 0x1de8f → 0x1ecd6 | take a free slot of the 50-entry pool 0xb8e2c (22 bytes, in-use = +0xc 0x100); action = actions[a], dur(+4) = b, repeat(+0x10) = c & 0xff, +0xe = c >> 8, t = 0, keys; advance it at once by the ApplyEvent dt argument (0x1d3ea); if already finished free it, else append to thing +0x9c (link +0x12). Spawned actions are advanced every frame **only while the thing runs a scene script** (GameFrame) — "can't spawn action" if the pool is full |
| ANCHOR_PART (i) | 0x1e11d → 0x1ee38 | if part ≠ anchor: if old anchor ≠ first part: `T.pos += T.anchorRef(+0xba) − oldAnchor.centreW` (re-solved now, 0x1f0e6+0x1954e); if new ≠ first part: anchorRef = new.centreW; anchor(+0xb6) = part |
| LOOSEN_JOINT / UNLOOSEN_JOINT | 0x1eeee / 0x1ef46 | 03 |
| 2_PART_LIMB / UNMAKE_LIMB | 0x1f2c1 / 0x1f393 | 03 |
| FIX_PART / UNFIX_PART | 0x1f6dd / 0x1f756 | 03 |
| ABSOLUTE_POS / ABSOLUTE_ROT | 0x1e174 / 0x1e1aa | POSITION / ROTATE = (a,b,c); flags \|= 0x200 if the running action has flag 2 (world-absolute) else \|= 0x4200 (action frame) |
| POINT_TO_POINT a | 0x1e4e7 | a ≥ 0: part.+0x12c = thing.points[a]; a < 0: clear (03) |
| ADD_POINT a (i = part) | 0x1e1cd | new point (0x1b233) attached to part i, id a, thing.points[a] |
| OFFSET_POINT (i = point) | 0x1e1ef | point.+4 = (a,b,c) |
| ADD_TRIANGLE a,b,c (i = id) | 0x1e20e | if all three points exist: new triangle (0x1b1b6) over them, thing.triangles[i] |
| COLOUR_TRIANGLE a,b (i) | 0x1e297 | tri.+0x10 = a (front), +0x12 = b (back) |
| TRIANGLE_FLAGS a,b (i) | 0x1e2af | tri.flags = (flags & ~b) \| (a & b) |
| INTERACT | 0x1e2d7 | below |
| PSEUDO_*, NEXT_SCENE, MOVE_ACT, RAND_*, REP_ENTRY, VECTOR3 | 0x1ba52 | no-op at run time |

### INTERACT i=part, a=kind, b (jump table 0x1dc4a) — rev 4 corrects rev 1
| kind | handler | effect |
|---|---|---|
| 0 **strike** | 0x1fff3(part, b) | hit test with this part, and — if the part holds a thing (weapon) — with every part of the held thing (09 "Hit detection"); b = 1-based code run instead of the default damage when the attacker has no "hit" code |
| 1 **pick up** | 0x1fc92(part, b) | take the candidate found by the last PickupCandidate scan (thing +0x124, see 10/09): if the part already holds something it is released at its current pose; part.held(+0x138) = cand; cand.holder(+0xec) = part; run code b−1 (no ctx); hero only: hand state +0xea 0→3, 1→4, 2→5 |
| 2 **drop** | 0x1fa4c(part) | if the part holds T: T placed at its held pose (0x16789), T.holder = 0, part.held = 0; hero: +0xea 3→0, 4→1, 5→2 |
| 3 **attach** | 0x1e31c | thing b (absolute thing id, no range check) is put into the part: previous held thing (if different) released at its pose; part.held = b; b.holder = part. No distance test, b need not be near |
| 4 **code** | 0x1e37d | if b ≠ 0 and not editor: ExecCode(codes[b−1], ctx = part's thing, part 0); "Can't find code in 'Interact Code'" |
| 5 **sound** | 0x1e3c1 | if sound on ([0x452cc] and [0x44d2f]): volume as in rev 1 (hero's own cues = 127), sound b (0x31f79 loads it), `vol·sound.+0x16/100`, flag 2 of the action passed as "scene" flag (0x10f04) |
All INTERACT handlers run when the key is reached (ApplyEvent; InterpEvent ignores INTERACT), i.e. exactly once per
key pass, including FinishAndRewind catch-up — but not during instant replay (descriptor bit 0x100 is clear).

### Carried things follow the hand — PlaceHeld 0x16789(T, part P) (called from PrepareThing 0x168f5 every frame)
```
if T.holder(+0xec):  (PrepareThing of the holder's thing first if not yet done this frame: thing flag 0x200)
    T.pos = P.centreW(+0x80);  T.M = P.M (+6, 3x3)
    if P.id == 1: T.M = T.M·Ry(T.+0x104)·Rx(T.+0x102)·Rz(T.+0x106); off = T.+0xfc     # HELD_ROT_LEFT / HELD_OFF_LEFT
    else:         T.M = T.M·Ry(T.+0xf8)·Rx(T.+0xf6)·Rz(T.+0xfa);  off = T.+0xf0      # HELD_ROTATE / HELD_OFFSET
    T.pos += T.M·off
    T.flags 0x400 := (holder chain's thing has 0x400)        # static only if the holder is static
    poseSource 0xcba28[T] = 0
else: T.M from T.angles; ...
then solve T's skeleton if T.flags & 8
```
(HELD_ROTATE stores (x,y,z) at +0xf6/+0xf8/+0xfa; the multiplication order is Y·X·Z like everything else.) Part 0 =
right hand, part 1 = left hand by convention (hero hands = parts[0]/parts[1], see SwapHands, InRightHand).
The same routine is used to "drop": the dropped thing keeps the world pose it had in the hand (no physics, no
falling — its y is not re-snapped until something moves it).
Example (hero actor fdinhe): HELD_OFFSET (0,224,−32), HELD_ROTATE (0x4800,0,0) for both hands.
**Verified live, bit-exact** (intro dump shot07: the hero riding the horse is attached to horse part 51 by an
INTERACT 3 cue): part.M = (−15678,−4751,−235 / 0,−805,16363 / −4756,15657,768), centreW (22725,−2495,23628) →
hero.M = part.M·Rx(0x4800) = (−15678,696,4705 / 0,16205,−2403 / −4756,−2301,−15506) and hero.pos =
centreW + hero.M·(0,224,−32) = (22725,−2269,23626) — exactly the values read from memory.

---------------------------------------------------------------------------------------------------------------
## rev 5 — World membership: how things enter and leave the world (answers "which things exist at NewGame")
Read from code (LoadSceneActors 0x320a6, InitThing 0x166c5, AllocThing 0x1af4a/0x33026, SwapOut 0x2f460,
SwapIn 0x2f55d, ForgetDistant 0x2fbdf, ResetWorld 0x234a1); live check in `re/work/shots/world_at_start.txt`.

**Rule: a thing is in the world only if a scene put it there** (or it is the hero, or it came from a saved game).
* The per-thing "known" bit `0xc7e64[id] & 2` is set in exactly three places: NewGame for the hero (0x23697),
  LoadSceneActors for every enabled script thing (0x3222d), and Load game (0x33ddd). ResetWorld clears it for all 500.
* SwapOut/SwapIn at a view load (0x2ed43 loops) are **only called for things with the known bit**. A thing that no
  scene has loaded since NewGame is never swapped in, whatever its START_POSITION or saved position.
* **START_POSITION (+0x96) is never read at run time** — only stored by the actor loader (0x1dea1) and written back
  by the editor's actor save (0x2822c) / shown in the editor (0x20164). It is an editor annotation: door2, sign_her,
  kador "at (14336,0,−5632)" are simply never in the world until a scene (doorshop / door_kn / in_knit …) loads them.
* A freshly allocated thing (0x33026 zeroes the 0x138-byte record; 0x1af4a) is at pos (0,0,0), angles 0, M = I,
  **+0x94 = 200**, rep = −1, codes −1, colour (+0x136) 6. The actor file then sets flags/rep/codes etc.; no event of
  an actor file sets +0x7e. Its world position comes from the scene's first key (SCRIPT_MOVE/SCRIPT_TURN at t = 0).
* The saved position arrays (pos 0xca2b8[id]·6 bytes, angles 0xcae70, rep 0xc3f80, hp 0xc4368) are BSS (zero at
  program start) and are **not cleared by ResetWorld**; they are written only by RemoveFromWorld 0x1b64c, SwapOut,
  ForgetDistant and Load. For a never-loaded thing the entry is (0,0,0) (or stale from a previous game) and unused,
  because the known bit is clear.
* LoadSceneActors for a thing that is already loaded (`things[id] != 0`, even if currently out of the world) does
  **not** InitThing it and does not restore it from the arrays: it just AddToWorld's it at its current fields.
  Only when the actor has to be (re)loaded from disc: InitThing, then if known restore pos/angles/rep/hp (dead → mode 11).
  First time known: hp = maxHp = 100 and the start code (+0x130) runs (InitThing already ran it once — the start code
  runs twice for a brand-new thing).

How the reference shots got their extras: **section codes start zero-length "placement" scenes**:
* rampant knight (thing 400): scene 699 `x_ramp` (camera 106, one script of length 0 for thing 400, key 0 =
  SCRIPT_MOVE (8480,0,−9792), SCRIPT_TURN (0,0x2000,0) + a lying pose). Played by section codes `tri8` and `intro1`
  (`PlayScene "x_ramp"`, unconditional at the end) — i.e. as soon as the hero stands in a section with that code.
  Note (8480,−9792) ≠ its START_POSITION (8448,0,−8960).
* liddlegirl (thing 24): scene 29 `liddlegirl` (camera 15, length 0, SCRIPT_TURN (0,26624,0), SCRIPT_MOVE
  (4992,−848,−6976)), started by section code `liddlegirl` (`IF NotStarted "f_teddy" IF NotPlaying "wer_lit2"
  RepeatScene "liddlegirl"`) — every frame while the hero is in that section (RepeatScene of a length-0 scene
  completes on the next frame and is restarted, re-placing her each frame until she is moved by another scene).
After such a scene ends the thing stays in the world (ai = 0, flag 0x40|0x400) and its behaviour runs; it is
swapped out/in by visibility from then on.

**Verified live** (`re/work/shots/world_at_start.txt`, new male game, intro played to the end): when control starts the
world list holds exactly **hero 0 (15310,0,−6748), liddlegirl 24 (5648,0,−6680, mode 3), bridge 2 (19264,128,−6800)
and the horse cheval 3 (23694,32,−6152)**; loaded-but-out-of-world: gourde 237 (known, saved pos (24072,−985,−5800));
nothing else is loaded (things[id] == 0 for all other ids, known bits only for 0, 2, 3, 24, 237). Bridge and horse
are tracks of scene `start` itself (scripts for things 3, 0, 2), so they were not swapped out at the view-45 load;
liddlegirl was loaded by intro scene 138 `intro`. Scenes with state ≠ 0: 0, 741, 500, 502, 503, 506, 507, 138, 497
(= 6, finished) and 649 `ff` (= 8, flag set by endstart). All things have +0x94 = 200. An engine that skips the
intro (SPACE → RepeatScene "start") gets the same minus liddlegirl/gourde (not re-checked live). **rev 6 correction
(verified live, re/work/saves/s0_world.txt): after a SPACE skip liddlegirl 24 is in the world too** (mode 3, same
position), because the start cell's section code `intro` (code 159) loads her once control starts.

**Correction (rev 5) to "Known bits" above: thing flag 0x0800 is "already baked into the background layer"**, not
"hidden": the background pass (0x17237) draws every thing with 0x0400 (static) and without 0x0800 into page 2 and
sets 0x0800; DrawThings skips 0x0800 things (they are in the restored background). 0x0800 is cleared again when a
non-static thing's or a cleared subtitle's dirty rectangle overlaps the static thing's rectangle (0x16c21, 0x16cf2,
0x16d81), at view loads (0x2ed8b) and by InitThing. (Hidden-by-script is 0x0080, MakeHidden, see 06.)

### ForgetDistant 0x2fbdf — called every GameFrame before the thing loop (0x1d069) (new in rev 5)
```
for T in world list, T != hero:
    if !(T.flags & 2 /*wanderer*/) and !(T.flags & 0x4000): continue
    if T.flags & 8 (drawn/visible) or T.mode in (11 dead, 5 dying): continue
    (dist) = AngleDist(T.x − hero.x, T.z − hero.z)            # 0x1b9c6
    if dist <= 0x1400 (5120): continue
    if T.ai.action and T.ai.action.flags & 2: continue        # in a scene script
    save pos/angles/rep/hp to the arrays; RemoveFromWorld(T); 0xc7e64[T.id] &= ~2 (forgotten);
    release its repertoire (rep record +0x6a &= ~2, T.+0x118 = 0)
```
So off-screen wanderers (which SwapOut keeps in the world) are dropped — and forgotten, i.e. they come back only when
a scene loads them again — once they are more than 5120 units from the hero.

### Engine rule (summary)
NewGame: world = {hero} ∪ actors of the scripts of the start scene (Start_scene: 3 scripts, things 0, 3, 2), all
placed by the scripts' first keys. Every later appearance is the effect of PlayScene/RepeatScene from section, end,
during or INTERACT codes. A view load swaps known things only. Never spawn things from START_POSITION.

## rev 5 — Section code is not run while the hero plays a scene script (guard at 0x16a6e…0x16ab5)
```
0x16a34 (per frame, after the thing updates and the scene pass):
  if editor modes ([0x4517e] / [0x454a8] / [0x4519a] / [0x454ba]) : skip both
  if hero and hero.ai.action(+0xa0) and (action.flags(+0xc) & 2):
        if hero.scene(+0x128): SetSceneCamera(scene+2)          # 0x2eb8f
        # NO UpdateCameraFromHero, NO section code
  else: UpdateCameraFromHero 0x2ee1d; RunSectionCode 0x2edb9      # (0x2edb9 also skips if hero.mode == 11)
```
**Verified by reading code**; this is the real guard. Timing that makes the intro chain work: when the hero's
script reaches its end, AdvanceScript sets ai.flags |= 0x400 but ai.action stays set → that frame the section code
is still skipped. On the next frame the thing loop clears hero.ai.action and, if it was the last running script of
the scene, runs the scene's end code **inside the thing loop** — `endhh6` = `RepeatScene "start"` starts scene
`start` whose hero track (77 ticks) re-occupies hero.ai.action before 0x16a34 runs. So the section code `intro_h`
(= `RepeatScene "intro_h"`) never sees a free hero between hh6 and start. An engine must (1) run end codes in the
thing pass before the section-code pass of the same frame and (2) skip the section code (and the section camera)
whenever hero.ai.action has flag 2, not only while "in a scene". (hh6 = scene 503: tracks 237 (963), 3 (130),
hero 0 (2210); end code endhh6 [525].)

## rev 5 — RepeatScene / PlayScene re-checked (handlers 0x3086a / 0x307f3)
Confirms rev 4 exactly: the scene id is the token's low 12 bits; RepeatScene returns only if the scene record is
loaded **and** in the playing list (+0x96 & 1) **and** started **and** not finished; otherwise it reloads (if needed),
checks ScriptActorsAlive, LoadSceneActors, StartScene from t = 0. No per-scene field limits it to once (PlayScene's
"started" bit is the only one-shot mechanism; rev-1 "once bit" is wrong). A RepeatScene issued from a section code
every frame therefore restarts a length-0 scene as soon as it has completed (a few frames: finish flag, then
clear + completion on the following frames), re-applying its key 0 each time. LoadScene 0x3227f extras: dt := 0 for the next frame ([0x454ee] = 1) only when the scene had to be loaded;
for scenes 765…768 (0x2fd…0x300) a file `%sTMP` is deleted if present and bit 3 of the states of scenes 765/766 is
cleared (CD-version housekeeping; ignorable).

## rev 6 — The display list: what is drawn each frame (read from code: 0x16a34, 0x16e1a, 0x17067, 0x171fc, 0x176eb, 0x19c0b, 0x19c97, 0x2f3f7, 0x2f460, 0x2f55d)
There is no separate display list: every frame walks the **world list** (0xb86ec, linked by +0x4c, newest first —
AddToWorld pushes at the head) and draws a thing iff
`flags & 0x0008 (drawn/active) and !(flags & 0x0800 baked) [and thing != hero while [0x454da]]` — no frustum or
distance test. Visibility is entirely the section bit: flag 8 follows "the section under the thing is visible in the
current view" (code word bit 14, written by every LoadView from the view trailer), maintained by SwapOut/SwapIn at
view loads and by UpdateThingSector after each MOVE_THING (09 rev 6). Held things get flag 8 from their holder.
Things with flag 8 clear (off-view wanderers, things hidden by scripts) are simply skipped; MakeHidden (0x80) only
affects targeting, not drawing.

Pages: Mode-X pages 0/1 (P = [0x450c8] displayed, drawing goes to 1−P, flipped at 0x178a2), page 2 = background
(view + baked statics + PutGraphic overlays), page 3 = pristine view picture (linear). Z-buffers (16-bit): z2 =
view depth, z1 = background depth (z2 + baked statics), z0 = working depth of the frame. Dirty-rectangle lists
("ClearTab", 100 rects per list, 0xb8750 + 0x320·k, counts 0x450d9[k]): list k holds rects drawn on page 1−k.

Frame order (GameFrame → 0x16a34 → 0x171fc → 0x176eb → flip):
1. Camera / view load / section code (05). Clear "prepared" (0x0200) on all world things; prepare each one
   (0x168f5: holder first; matrix from angles; **only if flag 8**: joint origin, SolveSkeleton). A held thing loses
   0x0400 when its holder is not static.
2. Subtitle clear (ClearSubtitles or 140 BIOS ticks after the last line): for each line rect, every baked static
   thing overlapping it is un-baked (0x0800 cleared), the rect is restored page 3 → page 2 (0x17067), state 2 → 0.
3. Un-bake: every thing that is baked (0x0800) but no longer static (0x0400 clear — it started an action): baked
   statics overlapping its baked rect (+0x10c) are un-baked, drawn subtitles overlapping it are set back to state 1,
   its rect is restored page 3 → page 2 and z2 → z1 (0x16e1a), queued on both pages' ClearTabs, 0x0800 cleared.
4. Pending ClearGraphic restores (0x3418b). Then either a full background copy page 2 → page 1−P (while [0x450d5] > 0:
   set to 2 by LoadView and by closing a requester, so both pages get it) or the dirty-rect restore: rects of
   ClearTab[P] copied page 2 → page 1−P (0x19c97) and rects of ClearTab[1−P] z1 → z0 (0x19c0b); ClearTab[P] := 0.
5. Background pass 0x171fc (not in editor, not while [0x45254]): every world thing with **0x0400 static and not
   0x0800** (flag 8 is not tested here) is drawn into the background (page 2 / z1), its screen rect (+0x10c, clipped to
   the window 0xbf820..0xbf82c) copied page 2 → page 1−P and z1 → z0, queued in ClearTab[1−P], and 0x0800 is set.
   "Static" (0x0400) = no running action: set by Advance when ai == 0 (0x1d5fb), by the end of a scene script
   (0x1d0e0), MakeDead; cleared after every Advance with an action (0x1d5f5). So idle-less props and corpses are
   drawn once into the background and then cost nothing until something overlapping un-bakes them.
6. Subtitle lines in state 1 are drawn (opaque, depth 0) and become 2; then PutGraphic overlays in state 1
   (0x34053, if [0x4572c]).
7. DrawThings 0x176eb: for each drawn, non-baked thing: a fresh ClearTab[P] entry becomes its rect (+0xde), grown by
   the part rasterisers (0x19b5f project, 0x19d6f ellipsoids/boxes, 0x19dfb triangles), then clipped to the window.
Implementation note: redrawing background + every flag-8 thing each frame gives the same picture as long as the
background layer (view + statics + overlays) is modelled; the baking only matters for pixel-exact behaviour of
overlays (below) and for draw order of statics (always behind everything, since they are in the background with
their z in z1).

### When PutGraphic overlays disappear (with 10 rev 4/6)
Overlay slots go 1 (to draw) → 2 (drawn) and are **never set back to 1** except by a new PutGraphic of the same name;
the pixels live only in page 2 (+ the page they were blitted to). They are therefore lost — slot still allocated in
state 2 — whenever page 2 is rebuilt from the view picture: **every LoadView** (page 3 → page 2, 0x2eec2), **closing
any requester / the menu** (0x23cb0 copies page 3 → page 2; subtitles are re-armed there, graphics are not), and
partially wherever a subtitle clear (step 2) or an un-bake (step 3) restores a rectangle from page 3. ClearGraphic
restores its rectangle from page 3 on both pages and frees the slot; RemoveAllGraphics frees all slots without any
restore. The engine's "clear on view load" is therefore right for the intro credits; add "on requester close" and
keep the slot allocated (a later ClearGraphic of it is harmless).
