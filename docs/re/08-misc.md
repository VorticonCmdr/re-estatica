# 08 · Main loop, startup, misc

## Startup (main 0x10022)
args `-i` install, `-s` setup, `-d` demo/attract ([0x47b40/44/48]); reads `e_config` (32 bytes, "Ecstatica001",
language/sound/CD-path settings), sound init (ULTRAMID / DIGPAK drivers via INT 66h), opens
`%sCODE\ECSTATIC.FAN` (CD check), loads french/german.txt, `files\ECSTATIC` (+`files\ECST2`), shademap
(0x15620), title (0x2cd7a…), then `GameLoop` 0x1b700.

## Main loop
```
GameLoop: forever: wait while mode[0x4517e]; init; while !mode: 0x14d8e (screen flip / palette),
          0x121d0 (keyboard → direction code [0x44d77], F-keys, Esc menu, pause, demo idle timer),
          GameFrame 0x1cf59
GameFrame: dt (04) → for each thing: running action ? advance (0x1d3ea / 0x1d4e7) : behaviour (0x1bb1a)
           → 0x16a34 (camera/view update, solve skeletons 0x168f5, dirty rects) → 0x171fc (restore) →
           0x176eb (draw things) → 0x178a2 (flip) → hero-dead checks: endings by camera (0x2374e).
```
Screen is VGA **Mode X** (unchained 320×200, 4 planes, page flipping via [0x450c8]); the rasterisers draw columns
plane by plane.

## Hit points / combat (outline) — rev 4: superseded by 09-ai-combat.md
**rev 3 correction:** thing +0xe6 = hit points, +0xe8 = maximum hit points (script VM, 06), +0xe4 init 0x7fff, +0x12c = hit code run when HP change; state 0xb (dead) set by 0x1ba58 (+0xe2 = 200 ticks
death timer). Behaviour modes (thing +0x7c) 0–13 drive enemies: 7 = fight (random attack slots 9–11, or 0/2/4 when
closer than 700), 1/2/10 turn/approach using Atan2 to the target, 5/9 hit reactions (slots 31–35).

## Saved games
`saved\XXXX.ecs` (0x24a18…, only from an installed copy) — rev 4: full layout in 10-frontend-save.md.

## Live-verification notes (DOSBox, managed instance)
* Mount `re/work/iso` as C:, `set DOS4G=quiet`, run `ECST8MEG` — runs without sound config; Esc in the intro opens
  the menu (mouse driven: click "Start game (Male)" at ~(160,49)).
* Linear address of a DATA VA = VA + 0x19EFA0, of a CODE VA = VA + 0x1A0FA0 (this session; DOS4GW flat, base 0).
* Verified: view matrix at 0xb8708 = Rz·Rx·Ry of camera 226's angles (bit-exact), F = f<<12, part +0x92 =
  (X16, Y16, z) exactly as the projection formula, part joint/matrix = thing.M·OFFSET / thing.M·Rx (top-level part),
  [0x47b60] = BIOS tick count.

## rev 4 — GameFrame additions
* HP regeneration: when `now/100` changes (every 100 BIOS ticks ≈ 5.5 s) every world thing with hp < maxHp gets +5
  and runs its gethit code (0x1cee2) — before the thing updates of that frame.
* Game over: after drawing, if hero.mode == 11 and hero.+0xe2 <= 0 → ending scene by camera (09). [0x45291] = 1
  aborts the rest of a frame after PlayEndScene/loads.
* Per-thing update and scene pass: 07 "Per-frame scene update".

## rev 5 — Music and sound driver (read from code: game 0x117b8…, 0x30c8c…, 0x10f04, INT 8 hook 0x347b5;
## driver MUSIC\SBL0.BIN "Sound Images Generation 2 v1.11", INT 66h dispatcher at BIN offset 0x232, table 0x265)
The INT 66h driver is the Sound Images BIN for the configured card (SBL0 = Sound Blaster OPL + 4-channel 22050 Hz
sample mixer; GUS0/AWE0/LAP0/SCC0 the others). Calls go through Watcom `int386(0x66, &regs)` (0x35819); AH = function.
Init (0x117b8…): fn 0 (port/IRQ/DMA), fn 2 CX = 0xffff ("timer rate" = PIT divisor ⇒ the driver assumes 18.2 Hz;
the game never reprograms the PIT), fn 0x10 CX = 22050 (mix rate), fn 0x14 AL = 2. The game's protected-mode INT 8
hook (0x347b5, chains to the old vector) calls **fn 3 (driver service) once per BIOS tick** unless a tune call is in
progress ([0x45658]), then refills the streamed sample buffer (fn 0x13).
* **FadeOutTune** (handler 0x30d71): fn 0x0f with **CX = 50** (AL unset). Driver 0x59e: `step = master / CX` as
  16.16 (master [0x20a] = 0x100 after every play/stop), each service tick (0x5bd) `acc += step; master −= int(acc);
  acc.int = 0`; when master would reach ≤ 0 the song stops (flag [0x211]). ⇒ **unit = driver ticks = BIOS ticks
  (1/18.2065 s); "time 50" = a linear fade of the music master volume 256 → 0 over 50 ticks ≈ 2.75 s, then stop.**
  The master scales every FM voice: OPL level from ((chanVol+1)(vel+1)/2 · 8 · 2(expr+1) …) · (master+1) through the
  attenuation table at BIN 0x1b16 (0xe88).
* **StartTune n** (0x30c8c): needs sound hardware ([0x44d1b]) and Music ON ([0x452c8]); **if n == current tune
  [0x45734] nothing happens** (the tune keeps playing, no restart). Else fn 7 (stop), load tune n (0x11890 →
  MUSIC file), fn 4 AL = 1 (play), current = n (set even if loading failed). **StopTune** (0x30d4b) = fn 7 only — it
  does **not** reset [0x45734], so a later StartTune of the same number is ignored (faithful quirk). FadeOutTune
  also leaves [0x45734] unchanged.
* **Music volume vs effects volume**: there is no user volume setting, only Music ON/OFF and Sound effects ON/OFF.
  Music = FM synthesis at master 256 (only FadeOutTune changes it). Effects = PlaySound 0x10f04(sound, …, vol):
  vol 0…127 (07 INTERACT 5 formula; hero cues 127) is passed in CL to fn 0x11 (channel 1 one-shot, or channel 0
  streamed for samples > 0xffff bytes / flagged long ones > 0x2100, double-buffered 0x2000 bytes per INT 8);
  driver 0x128d: `v = (vol >> 1) & 0x3f; if v: v += 1` (1…64, 0 = silent); mixer 0x10c5…: `Σ_channels
  int8(sample) · v` (signed 8-bit samples, 4 channels) → output. So effect amplitude ∝ v/64, independent of music.
  fn 0x12 AL = channel stops a sample (0x10ea6 stops both at NewGame).

## rev 5 — Collision radius thing+0x94
AllocThing 0x1af4a sets **+0x94 = 200 for every thing**; nothing at run time writes it again (all other +0x94
writes in CODE are to *part* records: part +0x92/+0x94/+0x96 = projected X16/Y16/z, and editor code); no actor
event sets it. So every actor (hero, monsters, props) has R = 200 in MoveThing (lim = (200+200)·3/4 = 300) and in
the AI distance tests (0x1c972, 0x1cc5e). (read from code; live check in rev-5 world dump: all +0x94 = 200.)
