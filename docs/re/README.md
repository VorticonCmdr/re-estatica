# Ecstatica engine reverse engineering notes (ECST8MEG.EXE)

| file | topic | status |
|---|---|---|
| [00-setup.md](00-setup.md) | LE unpack, Ghidra import, tools, symbols | done |
| [01-projection.md](01-projection.md) | camera, view matrix, projection, depth, view trailer | done; view matrix + projection **verified live** |
| [02-ellipsoid-raster.md](02-ellipsoid-raster.md) | ellipsoid raster, SHADEMAP, map palettes, boxes, triangles | **rev 5: box/triangle verified bit-exact live**; rev 3: ellipsoid path transcribed exactly and verified bit-exact live** (43 parts, full z-buffer + VRAM page); box/triangle/lighten transcribed from code; exact trig tables |
| [03-skeleton-ik.md](03-skeleton-ik.md) | skeleton solve, limbs IK, part flags | read from code; FK spot-checked live |
| [04-actions.md](04-actions.md) | timing, interpolation/blending, root motion, input, repertoire slots | read from code; rev 3 note on action flags 0x08/0x10/0x800 |
| [05-world.md](05-world.md) | sections, floor heights, blocking, camera choice | read from code (height scale live); **rev 6: code word verified live, MoveThing probes exact** |
| [06-script-vm.md](06-script-vm.md) | token encoding, full keyword table, triggers | **rev 3: every keyword's arguments/effect read from code; name-reference prefixes resolved** |
| [07-scenes.md](07-scenes.md) | scene records, Play/RepeatScene, StartScene, per-frame scene update, swap in/out, every event handler, INTERACT, carried things | **rev 4: complete, read from code; PlaceHeld verified live bit-exact** |
| [08-misc.md](08-misc.md) | startup, main loop, regen/game-over hooks, DOSBox recipe | outline (combat → 09, saves → 10) |
| [09-ai-combat.md](09-ai-combat.md) | behaviour modes, AI decisions, wander/avoid, slots, player keys & mode keys, pickup, hit detection, damage, regen, death, game over | **rev 4: read from code; hit/damage/death/mode values verified live** |
| [10-frontend-save.md](10-frontend-save.md) | title, PutGraphic overlays, subtitles (layout, font, colours), main menu, NewGame/ResetWorld, save-game layout | **rev 4: read from code; subtitle layout, menu, intro skip verified live** |

rev 2 (2026-11-27): gameplay screenshots with metadata in re/work/shots/shots.md; MoveThing + view cut (05); startup flow (06); live timing/keys/walk (04); recipe (00). Still open: exact 0x21cca transcription, triangle fill 0x20f59.

rev 3 (2026-11-27): exact EllipseSetup/RasterEllipsoid/DrawTriangle/DrawBox transcriptions, Python reference `re/tools/raster_ref.py`
(bit-exact vs a live frame, see 02 "Verification"); detail-level part flags corrected (02);
script VM keyword semantics + name-ref prefixes (06); hit points at thing+0xe6/+0xe8 (08); screenshot = previous frame (00).
Still open: DrawTriangle/DrawBox/lighten not yet checked live (no visible triangles in the dumped frame); action flags
0x08/0x10/0x800 appear unused at runtime; space key / 41- vs 60-tick walk / scene header fields not done.

rev 4 (2026-11-27): scenes complete (07: records, NEXT_SCENE/adjuncts are editor-only, script flag 0x20 = disabled
track, event priority order inside a key, StartScene/per-frame/completion, swap in/out + pose replay, all event
handlers, INTERACT 0 strike / 1 pick up / 2 drop / 3 attach / 4 code / 5 sound, PlaceHeld verified bit-exact);
09 AI/combat (modes 0–13, thresholds, wander probes, fight slots, hit cylinder, damage 40 default / hero weapons
15–50, regen +5 per 100 BIOS ticks, death → ending by camera → End scene + ForceEscapeKey menu); 10 front end and
save format; corrections: KP4 decreases yaw, 41/60-tick walks are the run/walk repertoires (F-key mode codes),
RepeatScene's +0x96 bit is "in playing list", THING_CODE a/b = gethit/hit. Event types never used by the data are
listed in 07. New tools: re/tools/livemem.py, re/tools/vramshot.py, re/work/q (query crate), font dump (kept out of the repository; the engine reads the font from the disc).
Still open: exact requester (dialog) rendering/geometry, sound mixing/volume details beyond INTERACT 5, the
editor-only DrawScene path, a live pick-up of a weapon (objects only appear through scenes; attachment itself verified).

rev 5 (2026-11-27): world membership (07: things enter the world only through scenes; START_POSITION is editor-only;
SwapIn only touches "known" things; ForgetDistant 0x2fbdf drops wanderers > 5120 away; world at control start
verified live); section code skipped while hero.ai.action has flag 2 (07, guard 0x16a6e); RepeatScene re-checked;
music driver: FadeOutTune 50 = 50 BIOS ticks linear fade, StartTune same tune = no-op, effects volume 1..64 (08);
thing+0x94 = 200 for every thing (08); **DrawBox/DrawTriangle verified bit-exact live** (02, dump sets in
re/work/raster-check/tri/); requester/menu rendering with 0-pixel re-render (10); weapon pick-up + strike captures
(re/work/shots/combat/). Corrections: thing flag 0x0800 = "baked into background", not hidden (07); menu box at
(55,25) not (55,29) (10).

rev 6 (2026-11-27): answers for the engine (milestone 3). 05: section code word = file name index directly (memory
stores +1; 0x3fff = none; verified live), MoveThing angles are AngleDist angles (0 = +x) — probes mv, ±0x1000, ±0x3000,
exact bumped/Avoid coupling, **BlockAll blocks everything except the hero** (was inverted), only leading block tokens
count. 04: follow-on actions are always taken but run with the follow-on's own flags (0x40 lost → pick-up's put-down
is interruptible); ForceAction = store +0x120, started at the next Behaviour if hp > 0 and nothing must-finish runs.
09: slot rule only on decision frames (correction), e2 timers per decision, evade chain, flag-8 re-set by
UpdateThingSector/SwapIn, rampant knight killed by its own `rampant_stand` cue (MakeDead), exact HitPart and weapon
path, Watcom rand (state 1, never seeded) + all 18 call sites. 07: display list / baking / dirty rects, overlay
lifetime. 10: settings/load/save requester layouts, language byte patches, ADD_THING c = 7 / ADD_PART c = 4,
**two real saved games with world dumps and exact frames in re/work/saves/**.
