# 00 · Setup: unpacking, Ghidra import, conventions

## Files
* Disc extracted with `python3 -I re/tools/isox.py game/ecstatica.iso re/work/iso` (git-ignored).
* Executable analysed: `ECST8MEG.EXE` (DOS4GW, LE header at file offset 0x25b4).

## LE unpack (`re/tools/leunpack.py`)
`python3 -I re/tools/leunpack.py re/work/iso/ECST8MEG.EXE re/work/ecst8` writes `ecst8.bin` (flat image) + `ecst8.txt`.

| object | linker base | vsize | flags | pages | notes |
|---|---|---|---|---|---|
| 1 CODE | 0x10000 | 0x2d013 | 0x2005 (RX) | 46 | |
| 2 DATA | 0x40000 | 0x279b20 | 0x2003 (RW) | 8 (0x8000 initialised) | rest is BSS; stack top 0x2b9b20 |

* Entry `_cstart_` = 0x35b80 (obj1:0x25b80). All 6382 fixups are internal type-7 (32-bit offset); no selector fixups.
* The flat image starts at **0x10000** = image VA. **file offset in ecst8.bin = VA − 0x10000.**
  File offset inside ECST8MEG.EXE: data pages start at 0xee00, so for CODE `exe_off = VA − 0x10000 + 0xee00`,
  for DATA `exe_off = VA − 0x40000 + 0xee00 + 46*0x1000` (only meaningful below 0x48000; before fixups).
* Verified: "Can't find shading data file" @0x4049d ← 0x107a5, "shademap.dat" @0x411a9 ← 0x1563c,
  "%sCODE\\ECSTATIC.FAN" @0x4030f ← 0x105f4, "files\\ECSTATIC" @0x4043d ← 0x106c3.
* **pyecstaticalib addresses use this same convention** (e.g. its "sector-section clamp 2CBD9" is the
  `cmp ebx,0xa` in the MapArea loader at 0x2cbd9, "pixel decode 35008/35065" is the view RLE decoder 0x35028).

## Ghidra
* Project folder `/ecstatica`, program **`ECST8MEG_flat.bin`** = `re/work/ECST8MEG_flat.bin` (copy of ecst8.bin),
  raw import `x86:LE:32:default` (cspec gcc), image base set to 0x10000, one RWX block. Auto-analysis from
  the entry finds ~650 functions. Watcom passes args in **EAX, EDX, EBX, ECX** then stack (callee pops);
  the Ghidra decompiler does not know this, so decompiled C loses parameters — read the disassembly.
* Every C function starts `push N; call __CHK (0x35137)` (stack check, preserves EAX). Shared epilogues are
  reached by `jmp` (e.g. 0x1884b, 0x176e2), so "function ends at first ret" is wrong for many functions.

## Local tools
* `re/work/d ADDR [END|+LEN]` → capstone disassembly (`re/tools/ledis.py`) with string annotation.
* `re/tools/funcs.py` lists function starts from the `__CHK` prologue pattern (`re/work/funcs.txt`).
* `re/tools/strxref.py` → `re/work/strings.txt` (every string in DATA + referencing code addresses).
* `re/work/all.txt` — linear disassembly of all of CODE (skipdata on).

## Symbol list (VA)
See per-topic notes; the master list is kept here.

| VA | name | notes |
|---|---|---|
| 0x10022 | main | parses -i/-s/-d, config, loads FAN/ECSTATIC, calls GameLoop |
| 0x1b700 | GameLoop | `while(!mode4517e){ 0x14d8e(); if(!mode) { 0x121d0 (input/menus); GameFrame } }` |
| 0x1cf59 | GameFrame | timing, per-thing update, render, game-over check |
| 0x156c1 | GetTicks | `_bios_timeofday` (INT 1Ah AH=0) → 18.2 Hz BIOS tick count |
| 0x35137 | __CHK | Watcom stack check |
| 0x11dac | InitTrigTables | sin/cos/atan tables |
| 0x4ca42 | SinTab[256] | int16, round(sin(2πi/256)·16384) |
| 0x4cc42 | CosTab[256] | int16 |
| 0x219f0 / 0x21a09 | Sin(a)/Cos(a) | `tab[(u16)a >> 8]` |
| 0x21a22 | Atan2(dx,dy) | returns 16-bit angle |
| 0x178e0 | MatIdentity | 0x4000 diagonal |
| 0x17919 / 0x179e2 / 0x17ab6 | MatPostRotX/Y/Z | M ← M·R(a) |
| 0x17eee | MatFromAngles(M,ax,ay,az) | M = Ry·Rx·Rz |
| 0x34d96 | MatMul(edi=out, esi=A, ebx=B) | out = A·B, >>14 |
| 0x34f1d | MatVec(edi=out, esi=M, ebx=v) | out = M·v, >>14 |
| 0x16591 | BuildViewMatrix | V = Rz(az)·Rx(ax)·Ry(ay) → 0xb8708 |
| 0x2f085 | SetCamera(cam*) | copies cam to 0xb86f0/0xb8d90, F=f<<12 → 0x450e1 |
| 0x2ee1d | UpdateCameraFromHero | sector camera byte → SetCamera + LoadView |
| 0x2e41f | LoadView | views\NNNN.raw, colour → [0x4e16c], depth → 0x8c978, trailer → section vis bits |
| 0x35028 / 0x35085 | UnpackColour / UnpackDepth | RLE/delta decoders |
| 0x185b6 | WorldToScreen(out,p) | |
| 0x18668 | Project(v) | perspective divide |
| 0x2c???–0x2cbe8 | LoadWorld | sector map, sections, cameras, MapAreas |
| 0x18d0c | SolveSkeleton(node, skipFirst) | 03 |
| 0x18bba / 0x1942a | PlaceEnd / PlaceMid (limb) | 03 |
| 0x1dc62 | ApplyEvent(ev, thing, frac, action) | 03/04/07 |
| 0x1e5ea | InterpEvent(ev, f1.14, thing, action) | 04 |
| 0x1d777 / 0x1d4e7 / 0x1d3ea / 0x1d603 / 0x1d67c | InterpolateAction / Advance / AdvanceTicks / FinishAndRewind / ResetActionFrame | 04 |
| 0x1c276 | behaviour switch (thing +0x7c), player = mode 4 (0x1c4d0) | 04 |
| 0x34364 | keyboard ISR, key flags 0xb8690.. | 04 |
| 0x168f5 | prepare thing (matrix, solve) | 03 |
| 0x176eb / 0x19b5f / 0x19d6f / 0x19dfb | draw things / project parts / draw parts / draw triangles | 02 |
| 0x1a2e0 / 0x21cca / 0x2074b / 0x34ac4 | DrawEllipsoid / EllipseSetup / RasterEllipsoid / column inner loop | 02 |
| 0x1a052 / 0x20f59 | DrawBox / DrawTriangle | 02 |
| 0x15620 | LoadShadeMap → 0xac678 shade, 0xb0690 profile | 02 |
| 0x12078 | map palettes 0x4d842, lighten table 0x4d742 | 02 |
| 0x2d8ce / 0x2d9f9 / 0x2da43 | FindSection / FloorY / FloorYForThing | 05 |
| 0x2db4e | MoveThing (collision) | 05 |
| 0x3059d / 0x306df / 0x2ff08 | ExecCode / statement loop / condition eval | 06 |

## Live debugging recipe (rev 2)
* DOSBox MCP: `bridge_start`, mount `re/work/iso` as C:, type `C:`, `set DOS4G=quiet`, `ECST8MEG`. Esc during the
  intro → menu; click (160,49) "Start game (Male)". Player control after the start scene (~2.5 min).
* Linear address = DATA VA + 0x19EFA0, CODE VA + 0x1A0FA0 (identical on two runs). Pointers inside game structures
  are already linear (flat model). Hero thing pointer at [0x452a4] (linear 1983044) → 0x2afeb0 in both runs.
* Execute breakpoints cannot take 32-bit offsets with this tool; the working method is `debug_pause` +
  `batch_execute` memory reads + `screen_capture` in the same pause (exact correspondence), then `debug_continue`.
  `re/tools/thing.py <base64>` decodes a thing record.
* Keys: use `input_sequence` with explicit press/release and delays (`input_key` press auto-releases).

## Live-dump recipe (rev 3)
* Large `mem_read`/`batch_execute` results (> ~60 KB of base64) are saved by the MCP client to a tool-results file;
  `python3 re/tools/b64file.py RESULT.txt OUT.bin` extracts the bytes (also works on single mem_read JSON).
* Mode X VRAM: read each plane with `port_write 0x3ce (width 2) value (plane<<8)|4` then `mem_read 0xa0000+pageoff,
  16000`; restore the read map (it was 1). Pages at plane offsets 0x0000, 0x4b00, 0x9600 ([0x4e160]).
* **The page drawn last is `[0x450c8]` after the flip (page 0 in the rev-3 dump); the DOSBox screenshot showed the
  other page = the previous frame.** Compare against the drawn page for exact checks.
* Game palette (6-bit DAC values) at [0xabd78] = TITLE_S.RAW palette >> 2.
* `re/tools/raster_ref.py`: bit-exact Python reference of the ellipsoid pipeline + DrawTriangle port;
  `re/work/raster-check/render_live.py` reproduces the rev-3 live frame.

## rev 4 tools
* `re/work/q` — scratch Rust crate (own `[workspace]`, depends on `crates/formats` by path; build with
  `cargo build --release --manifest-path re/work/q/Cargo.toml --target-dir <scratch>`). Modes: `scenestats`,
  `typestats`, `scene N`, `rep N`, `actor N`, `actors` (→ re/work/actors.txt: flags, rep, codes, start pos of every
  actor), `names KIND`, `code PATTERN`, `grep TEXT` (code source lines), `tokens CODEIDX` (authoritative token stream),
  `find TYPE` (all events of a type).
* `re/tools/livemem.py pack OUT.pkl RESULT…` merges saved batch_execute mem_read results into a sparse image;
  `livemem.py world OUT.pkl` prints the world thing list and the playing scenes.
* `re/tools/vramshot.py RESULT PAGE PALETTE OUT.png` renders a Mode-X page from a batch that read the 4 planes
  (port 0x3ce ← (plane<<8)|4, 48000 bytes from 0xa0000 each). Batch reads are capped at 1 MB per call.
* DOSBox: pointers inside game structures are linear; the hero thing is at linear 0x2afeb0 (= 2817712 decimal).
  Writing hero pos (+0x7e) teleports the hero; the next frame loads the section's view and swaps actors in.

## rev 6 notes
* MCP mouse: `mouse_move x_abs/y_abs` are mouse-driver units — **screen x = x_abs / 2**, y 1:1 (the game halves the
  driver x). While a requester is open `screen_capture` in raw mode may return a stale frame; use `mode: rendered`.
* Saving live: write 1 to [0x47b3c] (install level) and create `SAVED` in the mounted directory before starting DOSBox.
* `re/work/saves/mkframe.py VRAM_RESULT P OUT.png [l t r b]` composes the on-screen frame behind an open requester.
