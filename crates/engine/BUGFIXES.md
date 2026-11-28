# Bug fixes (enhancement `BugFixes`, setting id 16)

With `BugFixes = 0` (the default) the engine reproduces the original executable, defects included.
`BugFixes = 1` applies the fixes below. Each one is guarded by the setting at the place where it is
applied, and has a test in `tests/enhance_gameplay.rs` that shows the original behaviour with the
setting off and the fixed behaviour with it on.

The list was built from evidence: quirks the reverse-engineering notes (`docs/re/`) describe, and
defects reproduced in this engine with the real disc (a dump of all 1 500 script sources, the
actor and repertoire tables, and long soak runs). Few fixes, each with evidence, were preferred over
many speculative ones. Rejected candidates are listed after the table, with the reason.

## Applied fixes

| # | Original behaviour | Evidence / reference | What the fix does | Risk | Where / test |
|---|---|---|---|---|---|
| 1 | `StopTune` stops the music (driver function 7) but keeps the current-tune number [0x45734]. A later `StartTune` of the same number is then ignored, so the music stays silent. | docs/re/08 rev 5 "StartTune / StopTune" (read from code 0x30c8c / 0x30d4b). No script on the disc calls `StopTune` (all 1 500 code sources searched; the soak never runs it), so the defect is latent in the shipped game. Script authors could still trip over it, and so could the engine's own music toggle. | `StopTune` also forgets the current tune (`Music::stop` instead of `Music::halt`), so the next `StartTune n` plays tune n again. `FadeOutTune` is left as it is, see the rejected candidates. | None for the shipped scripts, because they never run it. | `host.rs` `tok::STOP_TUNE`; `bugfix_stop_tune_forgets_the_tune` |
| 2 | MoveThing declares a mover stuck (no movement at all, thing flag 4) when blocked directions lie on both sides within ±90° of the move. This also happens when the only blockers are the ±67.5° side probes, or solid things beside the mover, while the way straight ahead is free. A creature, or the hero, cannot move in a passage narrower than about 2·200·sin 67.5° ≈ 370 units, or when wedged between a ledge and another creature. | docs/re/05 rev 6 "MoveThing exact probes" step 3/4. Demonstrated with the real data in the 400 000-tick soak (default settings, stalled chase frames with the stuck flag set): `skelton4` 128 of 130 stalled frames (wedged between `skelton3` and a ledge), `devil11` 111/119 (the −22.5° and +67.5° probes blocked, straight ahead free), `spiderman` 63/68 (between the solid `tabledinn` and a 512-unit step), `skelton3` 38/43. The hero is hit too: with modern movement in view 207 it stands with flag 4 in a narrow passage. | When the stuck rule fires but no blocker lies strictly within ±22.5° of the move (the straight probe is free and no solid thing is ahead), the mover goes straight on with its unmodified step and is not flagged stuck. All other cases are unchanged: slides, the bumped timer, the code blockers seen by the probes, and the final floor/step test (which still stops it). | Movers can now pass gaps the designers may have relied on being closed. Code-blocked sections are still seen by the straight probe and solid things straight ahead still block. A mover may come closer to a side wall than before (its centre never enters a wall section). Confined creatures stay confined: the cage devils `devil2`/`devil3` stand off the floor of their section, so the straight probe and the final step test still stop them. | `world.rs` `move_thing_ex` (`behave.rs` passes the setting); `bugfix_narrow_passage_is_not_stuck` (plus the soak comparison below) |
| 3 | `PutGraphic` overlays vanish when a requester or the menu is closed. The original rebuilds the background page from the view picture (0x23cb0), and the overlay slot stays allocated but is never redrawn. Pressing Esc on the final pictures (`theend` "end2", `testers` "endend") or during the intro title cards, then Cancel, leaves the bare background. | docs/re/07 rev 6 "When PutGraphic overlays disappear". The engine reproduces it in `menu.rs` `close_menu`. | Closing the menu keeps the overlays, as on any frame without the menu. New game, Load, the title screen and view loads still clear them, as before. | Cosmetic only. No script relies on the menu removing a picture. `ClearGraphic` / `RemoveAllGraphics` still work. | `menu.rs` `close_menu`; `bugfix_menu_close_keeps_graphics` |

### Recorded, handled elsewhere

| Original behaviour | Reference | Status |
|---|---|---|
| The triangle fill starts each column's depth from the integer pixel row (`d = zT + ((15 − (yt & 15))·dzy >> 4)` with `yt` already the whole row), not from the sub-pixel position. | docs/re/02 "DrawTriangle" (`# quirk: uses the integer row`). | **Renderer, not handled here.** `raster.rs` belongs to the rendering work and must stay bit-exact. |

## Rejected candidates

| Candidate | Why it is not fixed |
|---|---|
| RNG never reseeded (Watcom `rand` from state 1, `srand` has no caller; docs/re/09 rev 6). | This is a design property, not a defect. Within a session every new game already differs, because the state carries over from the intro and the previous game. A time-independent reseed at New Game would make every new game *identical*, which takes variety away. A time-based seed is not available: the engine has no clock, and determinism is a requirement (soak, real-save tests). |
| A brand-new actor's start code runs twice (InitThing, then again on "first known" after hp = maxHp = 100; docs/re/07 rev 5). | No observable effect with the shipped data. All 19 start codes attached to actors only use `SetHitPoints` / `SetFullHitPoints` / `SetHitPtX100` / `MakeRep` / `ExecuteCode "start fdinhe"`, and these are idempotent across the hp reset in between. The hit/gethit codes they trigger are idempotent too (MakeRep / SetHitPoints guarded by scene state). The only non-idempotent one, `werewolf_start` (`AdjustHitPoints 1000`), is attached to no actor: the werewolf uses `werewolf start`. Removing a run could only change behaviour. |
| `FadeOutTune` leaves the current tune number too (docs/re/08 rev 5), so after a fade the same tune cannot restart. | This is intended in practice. Section codes re-issue `StartTune n` every frame while the hero stands in them (`intro2`, `tria31`, `mean2`, `king3`, …), and fades sit in such codes and in scenes (`tria45`, `in_knit`, `fool3`, `pub1`, `knght_op`). Resetting the number would restart the tune on the next frame and cancel every fade. |
| "Cancel in the load requester did not close it" (docs/re/10 rev 6, live note). | The note itself says it was not investigated and not reproduced. The engine's Cancel closes every requester (`Act::SlotCancel`), so there is nothing to fix. |
| Subtitle text overflow. | No line exceeds the screen. A line needs 6·n + 2 ≤ 320 px, so n ≤ 53, and the longest subtitle lines are 51 characters (English scripts, GERMAN.TXT and FRENCH.TXT all checked). |
| The rampant knight stalls in bursts (784 stalled chase frames in the soak, never stuck). | This is the animation's design. `rampant_walk` (256 ticks) has no root motion for its first ≈ 61 % (MOVE_THING c = 0 up to key 0x9c00), so the knight lurches, then pauses. |
| Dolmens (`dolmen1`–`5`) "chase" without moving (≈ 1 300 stalled frames). | Data design: their walk slot is `@@@stand2`, so the standing stones never walk. |
| `devil2` / `devil3` / `devil8` stall without the stuck flag. | `devil2`/`devil3` stand off the floor of their section (y 256 / 640 over a floor at 1 152) inside the `blockdevil` area (BlockActor devil1–4). Every step fails the final step test, and the confinement looks intended. `devil8`'s case (final test fails on open floor, probably a MapAreaHeight change under it) is not explained well enough to fix. |
| Scripts that name scenes without data: `endendgrill` → "endgrill", `endendpic` → "endpic", `endking3` → "king3", `endpic11` → "pic11", `endpic21` → "pic21", `entree` → "entree", `wereattck1` → "wereattck1"; `priest` → ForceAction "p_after6" (the action has no data). | These are no-ops in the original and here. The intent cannot be recovered: `endking3` might have meant `ExecuteCode "king3"`, but that code restarts scene "king", and guessing could break the story flow. The other names are leftovers of cut content. (Every other scene / code / action reference in all 1 500 codes resolves, except static background scenes referenced by the editor-only `DrawScene`.) |
| A ForceAction stays pending forever (the thing then cannot be hit) while hp ≤ 0 in a non-dying mode. | Not reachable with the shipped scripts. The ForceActions issued from gethit codes fire at hp 300 / 150 / 9 900 (meanotor / minotor / werewolf), well above 0. A thing at exactly hp 0 regenerates +5 within 100 BIOS ticks, and the only creature with max hp 0 (the rampant knight) has no gethit code. |
| Soft locks by dying during a scene, or by dropping a required object out of reach. | No path found. A thing in a scene cannot be hit (HitPart skips it), and hero death always reaches the ending scene through the camera table. Dropped things stay where the hand put them, on the floor of the hero's own reachable section. Without a concrete case nothing is changed. |

## Soak comparison (400 000 game ticks, `SOAK_ENHANCE=16=1`)

The runs diverge as soon as anything differs (shared RNG, other fights), so totals are not directly
comparable. The per-creature "stalled with stuck flag" counts are the useful signal:
`skelton4` 128 → 2 frames, `devil11` 111 → 2, `spiderman` 63 → 1, `skelton3` 38 → 2 (default →
BugFixes). Details are in the agent report. No VM errors, no unhandled events, no budget or depth
overruns in either run.
