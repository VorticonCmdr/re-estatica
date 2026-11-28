# 06 · Script VM ("slang" codes in CODE\ECSTATIC.FAN)

Confidence (rev 3): every keyword's effect read from code (table below); names exact. Earlier: keyword names are an exact alignment of the 1405 codes' tokens with their source text (100 % match);
handler addresses read from the dispatch table; semantics partly read from code.

## Token encoding (u16, big-endian in the file)
`0x0NNN` keyword · `0x1NNN`…`0x9NNN` name references (index = `tok & 0x0fff`, table = top nibble, see "Name references"
below — rev 3) · `0xENNN` inline string of NNN bytes (padded to even) ·
`0xFNNN` number. Codes are stored at [0x47acc]; code record +6 = start offset (in words).
Executor: ExecCode(code, thing) 0x3059d → 0x306df; statement dispatch `jmp [0x305c3 + 4·(tok−3)]` (0x30e1c);
conditions are evaluated by 0x2ff08 (a compare tree on the token; the table at 0x31753 is not the condition dispatch); 0x2feab skips to the matching ELSE/ELSEIF/ENDIF.

## Keywords — complete table (rev 3, read from code: ExecCode 0x306df, conditions 0x2ff08)
Keyword names come from the 23-byte keyword records at 0x4573e (name, token stored in the following 2 bytes);
**rev-3 corrections:** 0x0b = NotFinished, 0x18 = ActivatedBelow, 0x26 = StopTune, 0x2a = LoadGraphic,
0x38 = QuitToDos, 0x3f = PartIs, 0x41 = BlockWanderers (the earlier table had these as unused/unknown).

Argument notation: `s` scene ref (prefix 4), `t` actor/thing ref (2), `a` action ref (3), `c` code ref (7),
`r` repertoire ref (8), `m` map-area ref (9), `p` part ref (1), `n` number (F, 12-bit signed:
`v = tok & 0xfff; if v & 0x800: v −= 0x1000`), `"…"` string (E). "ctx" = the thing the code runs for
(ExecCode's 2nd argument), "hero" = [0x452a4]. Out-of-range indices (thing ≥ 500, scene ≥ 1000, code ≥ 1500,
rep ≥ 150, maparea ≥ 100, camera ≥ 250) or a missing table entry make the statement a silent no-op
(condition false).

| tok | keyword | kind | effect (exact) |
|---|---|---|---|
| 03 | IF cond | stmt | evaluate cond; false → skip to the next ELSEIF/ELSE/ENDIF of the same depth (0x2feab); an ELSEIF there is evaluated, an ELSE is entered |
| 04/05 | ELSE / ELSEIF | stmt | reached after an executed branch → skip to the matching ENDIF (0x2fe57) |
| 06 | ENDIF | stmt | no-op |
| 07 | PlayScene s | stmt | if scene state bit 2 (started) is clear: start scene s (0x3227f, 0x3237f, 0x320a6, 0x323c6); "Missing scene" if not loaded |
| 08 | Started s | cond | state[s] & 2 |
| 09 | NotStarted s | cond | !(state[s] & 2) |
| 0a | Finished s | cond | state[s] & 4 |
| 0b | NotFinished s | cond | !(state[s] & 4) |
| 0c | RepeatScene s | stmt | start s unless it is currently playing (scene +0x96 bit 0 = in the playing list **and** started **and** not finished). **rev 4:** +0x96 bit 0 is the playing-list bit, not a "once" bit (07) |
| 0d | AnyKeyPressed | cond | any of the 9 keypad flags 0xb8690..98 or space 0xb8699, or ([0x451c4]==0 and [0xc8dfe] & 2) |
| 0e | FacingNorth | cond | ((hero.yaw + 0x4000) & 0x8000) ≠ 0 → yaw ∈ [0x4000, 0xc000): walking towards −z |
| 0f | FacingSouth | cond | complement of FacingNorth (towards +z) |
| 10 | FacingEast | cond | hero.yaw & 0x8000 → yaw ∈ [0x8000, 0x10000): towards −x |
| 11 | FacingWest | cond | complement (towards +x) |
| 12 | NotPlaying s | cond | !(state[s] & 2) or (state[s] & 4)  — not currently running |
| 13 | NoKeyPressed | cond | !AnyKeyPressed |
| 14 | DrawScene s | — | error "Unexpected DrawScene in code" if executed: only in the editor's background/roof render codes ("Backgrounds…", "roof…") |
| 15 | DrawRoof n n n | — | same (editor only) |
| 16 | InRightHand t | cond | hero.parts(+0x54)[0] (part id 0 = right hand) holds a thing (+0x138) whose id == t — always the hero, whatever ctx is |
| 17 | InLeftHand t | cond | same with hands[1] |
| 18 | ActivatedBelow n | cond | (number of parts of all drawn things in the display list) < n — a load check |
| 19 | NOT cond | prefix | inverts the following condition |
| 1a | CheckActor t | cond | true unless: t is currently in the world (thing flag 1), or t left the world less than 360 BIOS ticks (≈20 s) ago (+0x114 = tick of removal), or **any** thing in the display list has thing-flag 2 ("wanderer") |
| 1b | ForceAction t a | stmt | load action a if needed (0x31cfa) and start it on thing t (0x31e7f) |
| 1c | Subtitle n "text" | stmt | if subtitles on ([0x452c4]) and the ctx thing is audible (hero → 127, else `clamp((0x2000 − dist(ctx,hero) [−0x400 if ctx.+0x128]) >> 6, 0, 127)`) **> 64**: subtitle line n := text, x = (320 − 6·len − 2)/2, colour = ctx.+0x136 (6 if no ctx), [0x110e6c] = now |
| 1d | SceneFlagged s | cond | state[s] & 8 |
| 1e | SetSceneFlag s | stmt | state[s] \|= 8 |
| 1f | ClearSceneFlag s | stmt | state[s] &= ~8 |
| 20 | ClearSubtitles | stmt | [0x45728] = 1 (subtitles cleared at the next redraw) |
| 21 | CameraWasOff k n | cond | camera k has not been the active view for more than n/10 s: `[0x47b60] − camera[k].lastActive(+0x16) > n·18/10` (BIOS ticks). Used to trigger scenes only when the player is not looking |
| 22 | RepIs t r | cond | thing t's repertoire (+0x11c) == r |
| 23 | MakeRep t r | stmt | thing t.+0x11c = r (repertoire switch; r < 150) |
| 24 | MapAreaHeight m n | stmt | for each section index of map area m (≤ 10, 0xffff = none): section.+7 (working floor height) = section.+0 (file height) + n (byte arithmetic) |
| 25 | StartTune n | stmt | if music enabled ([0x44d1b] && [0x452c8]) and n ≠ current [0x45734]: INT 66h fn 7 (stop), load tune n (0x11890), INT 66h fn 4 sub 1 (play); current = n |
| 26 | StopTune | stmt | INT 66h fn 7 |
| 27 | PutGraphic x y "name" | stmt | name ≤ 8 chars; find it among the 25 graphic slots (load "name.RAW" via 0x2e839 if absent); show it centred at (x − w/2, y − h/2); [0x4572c] = 1 |
| 28 | Female | cond | [0x45304] (female hero chosen) |
| 29 | ClearGraphic "name" | stmt | free the slot's image; if it was on screen (state 2) mark it for erase ([0x45730] = 1), else free the slot |
| 2a | LoadGraphic "name" | stmt | preload "name.RAW" into a free slot (not shown) |
| 2b/2c/2d | Key1Pressed / Key3Pressed / Key1or3Pressed | cond | keypad 1 [0xb8696] / keypad 3 [0xb8698] / either |
| 2e | SwapHands | stmt | swap the held things (+0x138) of hero.hands[0] and hands[1]; each held thing's +0xec = its new hand part |
| 2f / 30 | LeftHandFree / RightHandFree | cond | hero.hands[1] / hands[0] exists and holds nothing |
| 31 | RenderViews n n n | — | error if executed (editor only, code "Backgrounds3") |
| 32 | FadeOutTune | stmt | INT 66h fn 0x0f with time 50 |
| 33 / 34 | CantBeHit / CanBeHit | stmt | ctx.flags \|= 0x2000 / &= ~0x2000 (thing flag 0x2000 = invulnerable) |
| 35 | HitPointsAbove n | cond | ctx.hp(+0xe6) > n |
| 36 / 37 | MakeHidden / MakeVisible | stmt | **no argument**: hero.flags \|= 0x0080 / &= ~0x0080. Enemy behaviour (0x1bdb9) does not target a hero with flag 0x80 — nothing changes visually |
| 38 | QuitToDos | stmt | 0x11c98(""): shut the sound driver down and exit to DOS |
| 39 | RemoveAllGraphics | stmt | free all 25 graphic slots; [0x45730] = [0x4572c] = 0 |
| 3a | MakeDead t | stmt | 0x1ba58(thing t): behaviour state 11 (dead), death timer (08) |
| 3b | AdjustHitPoints n | stmt | ctx.hp += n; then if ctx.hitCode(+0x12c) ≥ 0 run that code with ctx |
| 3c | CauseGetHit | stmt | ctx.behaviour(+0x7c) = 8 (stun/get-hit mode) and ctx.flags \|= 0x2000 |
| 3d | SetFullHitPoints n | stmt | ctx.maxHp(+0xe8) = n |
| 3e | ExecuteCode c | stmt | run code c with the same ctx thing (and part = ctx part) |
| 3f | PartIs p | cond | the part the code runs for (ExecCode 3rd arg) has id == p |
| 40 | BlockActor t | stmt | no-op when executed; FloorYForThing scans the *leading* block tokens of section codes (05 rev 6) |
| 41 | BlockWanderers | stmt | no-op; blocks things with thing-flag 2 (05) |
| 42 | BlockAll | stmt | no-op; **rev 6: blocks every thing except the hero** (05 rev 6; was inverted) |
| 43 | SetHitPoints n | stmt | if ctx.hp ≠ n: ctx.hp = n and run ctx.hitCode as in 3b |
| 44 | ForceEscapeKey | stmt | sets the Esc key flag ([0xb869b], or [0xb86a3] when [0x451c4]) as if Esc was pressed (skips the scene / opens the menu path). rev 4: used by the death end scenes to open the main menu (10) |
| 45 | SetHitPtX100 n | stmt | SetHitPoints 100·n |
| 46 | SetFullHitPtX100 n | stmt | SetFullHitPoints 100·n |
| 47 | HitPtsAboveX10 n | cond | ctx.hp > 10·n |
| 48 | PlayEndScene s | stmt | 0x2374e(s): ending sequence |
| 49 | ExecuteActorCode t c | stmt | run code c with thing t as ctx (part 0) |

Statement token sizes (for skipping): keyword 2 bytes, each ref/number +2, string `2 + 2·((len+1)/2)`.

## Name references (rev 3)
The top nibble of a reference token names the table, the low 12 bits are the index into the in-memory
(merged) name table of that kind. From the 1444 codes: **1 = part, 2 = actor/thing, 3 = action, 4 = scene,
7 = code, 8 = repertoire, 9 = map area** (0xE string, 0xF number). (Order = the FANT name lists part, actor,
action, scene, point(5), triangle(6), code, rep, then map area; sound names are never referenced.)
Runtime lookup tables (pointer arrays indexed by that number): things [0x4800a + 4i] (< 500), actions
[0x487da + 4i] (< 1000), scenes [0x4977a + 4i] (< 1000), codes [0x4a71a + 4i] (< 1500), map areas
[0x4c8b2 + 4i] (< 100); scene state words 0xc8a1c[i] (bit 2 started, bit 4 finished, bit 8 scene flag).
**SetSceneFlag/SceneFlagged act on the scene's own state word**: "flags" such as "ff" or "x_arm2" are scenes
used as booleans.

## ExecCode signature (rev 3)
`ExecCode(code, thing, part)` = 0x306df(eax = code record, edx = ctx thing, ebx = ctx part); wrappers
0x30585 (thing = part = 0), 0x3059d (part = 0), 0x305b1 (all three).

## Semantics read so far
* `PlayScene s`: ignored if scene s has state bit 2 (already started, array 0xc8a1c[s]); otherwise loads and starts
  it (0x3227f / 0x320a6 / 0x323c6). "Missing scene" error if not found.
* `RepeatScene s`: like PlayScene but may restart a scene that has finished (bit 4) or whose header flag bit 0
  (scene +0x96) allows repetition.
* `ExecuteCode c`: runs code c (index < 1500) with the same thing. `ExecuteActorCode t c`: runs c with thing t.
* Scene state 0xc8a1c[s]: bit 2 = started/played, bit 4 = finished (set when a scene's last script ends, 0x1d137).

## When codes run
* Every frame: the code of the hero's current floor section (05).
* rev 4: THING_CODE a → +0x12c **"gethit"** (run with the thing when its HP change: Adjust/SetHitPoints, regeneration, after
  being struck), b → +0x12e **"hit"** (run when this thing's strike lands, ctx = the victim; replaces the default 40 damage),
  c → +0x130 start. Event code refs are 1-based (0 = none) for THING_CODE and INTERACT 0/1/4; PSEUDO_SCENE c and
  PSEUDO_SCENE_2 a are 0-based. (09)
* Thing codes (THING_CODE a,b,c → thing +0x12c/+0x12e/+0x130, stored −1-based): +0x130 runs when the thing is
  (re)initialised (0x16765), the other two from the hit / get-hit paths ("Can't find code in Hit/Pickup",
  0x1fc92/0x1fff3; INTERACT 0/1 call them).
* F1–F4 / F5–F8 / F9–F12: codes named `Key_F1_4`, `Key_F5_8`, `Key_F9_12` with the hero (0x1247f).
* INTERACT 4 in an action/scene key: runs code b with the part's thing.
* At the end of a scene script: its `+0x98/+0x9a` code (0x1d13f / 0x1d213).

## Startup and scene flow (rev 2, read from code + observed live)
* `NewGame(scene)` 0x23581 (called with 0 from main, the menu and the demo timer): reloads the world, marks the hero,
  calls StartScene(scene 0 = "Start_scene" — scene names 0–4 are fixed: Start_scene, EndScen1, EndScen2,
  EndScn1F, EndScn2F), then sets hero.+0x7c = 4 (player control).
* Endings: `PlayEndScene n` / hero death → 0x2374e(n) plays EndScen n.
* Codes 0–7 have fixed names: Backgrounds, Backgrounds2…5, Key_F1_4, Key_F5_8, Key_F9_12 (registered first in main).
* During the start scene a code (`duringtry`: `IF AnyKeyPressed RepeatScene "Start_scene" ENDIF`) restarts it on a key.
  rev 4 correction: Start_scene's during code is code 14 `duringStartscen` = `IF AnyKeyPressed RepeatScene "start" ENDIF`
  (skips the intro to scene `start`, verified live); `duringtry` belongs to another scene.
* IF evaluation: `IF cond … {ELSEIF cond …} [ELSE …] ENDIF`; 0x2ff08 evaluates a condition (optionally prefixed by NOT);
  false → 0x2feab skips to the next ELSEIF/ELSE/ENDIF at the same depth.

## rev 4 — notes
* Subtitle storage/layout/font/colours: 10-frontend-save.md. PutGraphic/ClearGraphic: same file.
* `CauseGetHit`, `MakeDead`, `AdjustHitPoints`, damage values, regeneration: 09-ai-combat.md.
* The formats crate's `Code.lines` (source text) can be truncated (e.g. code 8 `fdinhe hit` shows 3 of 12 statements);
  always execute the token stream.
