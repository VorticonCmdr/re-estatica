# 10 · Front end, title, overlays, subtitles, menu, saved games (rev 4)

Confidence: read from code unless marked **verified live** (DOSBox 2026-11-27). VA = Ghidra address.

## Boot / title
* main 0x10022 → … → 0x11bb6 loads `TITLE_S.RAW` (path `title_s.raw` in the game dir): skip the 32-byte header, read
  the 768-byte palette and store it **>> 2** at 0xabd78 (6-bit DAC values = the game palette for the whole session),
  read 320×200 = 64000 bytes into the background buffer, set the palette (0x145d2), copy the picture to both pages
  (0x13566(3,…) twice). Then GameLoop; NewGame(0) is called from main (06) — the intro is simply scene 0
  `Start_scene` and its chain, played by the normal engine.
* The **TITLE1–7, TITLE9, END1, END2, ENDEND .RAW** files in `graphics\` are overlays shown by the script keyword
  `PutGraphic x y "name"` from INTERACT-4 codes in the intro/ending scenes (e.g. code `title9` = `PutGraphic 155 80
  "title9"` at Start_scene tick 36 via INTERACT kind 4, cleared by `cleartitle9`; `title1` 80 50, `title2` 100 50,
  `title3` 90 40, `title4` 80 50, `title5` 80 150, `title6` → "end1" 230 150, `title7` 160 90, `title8` 50 50,
  `theend` → "end2" 160 80, `testers` → "endend" 160 80). Verified live: credit graphics over intro views 97/227
  (shot07, shot08).
* Graphic file format (0x2e839, `graphics\NAME.RAW`): `"mhwanh"`, at +8 **big-endian u16 width, +10 BE u16 height**,
  32-byte header total, 768-byte palette (ignored for overlays), then width·height bytes row-major. Example TITLE9:
  111×38, 5018 bytes.

## PutGraphic / ClearGraphic / LoadGraphic / RemoveAllGraphics
25 slots (arrays): name 0x2b599b (9 bytes each), state 0x2b5982 (0 free, 1 to draw, 2 on screen, −1 to erase), x
0x2b57f8, y 0x2b582a, w 0x2b585c, h 0x2b588e, image 0x2b58f6.
* `PutGraphic x y name`: find/load the slot; left/top = (x − w/2, y − h/2) (integer, C division), state 1, [0x4572c] = 1.
* Drawing (0x34053, end of the frame's text/overlay pass when [0x4572c]): each state-1 slot is blitted (0x138c0) into
  the back page **and into the static background buffer** (page index 2), so it persists without being redrawn,
  and it writes **depth 0 (frontmost)** into the matching z-buffer for every opaque pixel, so 3-D things never draw
  over it. Pixel value **0xff is transparent**. State → 2;
  the rectangle is added to the dirty-rectangle "ClearTab" of the other page.
* `ClearGraphic`: state −1 if on screen ([0x45730] = 1) → 0x34190 restores the rectangle from the view picture
  (0x13566(3, …)) on both pages, frees the slot; else frees it immediately. `RemoveAllGraphics` frees all 25 at once
  (no restore: used with a view change). `LoadGraphic` only preloads.

## Subtitles (keyword `Subtitle n "text"`, handler 0x30a0a; renderer 0x174fb; font 0x45db8)
* Storage: 20 lines. line n: text pointer 0x45660[n] (points into the code's token stream), length 0x456b0[n] (the
  string token's byte count), x 0x456d8[n] = `(320 − 6·len − 2) / 2` (C division), colour 0x2b595a[n] = ctx thing
  +0x136 (THING_FLAGS c of its actor file; 6 when no ctx), state 0x45700[n] = 1 (to draw) → 2 (drawn).
  A line is only set if subtitles are on ([0x452c4], the options toggle) and the speaker is audible > 64 (06).
  [0x110e6c] = BIOS tick of the last Subtitle.
* **Layout: line n occupies y = 10·n … 10·n+9, x … x + 6·len + 1** (`Subtitle 17/18` → the two bottom rows y = 170
  and 180). Cell: column x and the last column are background, each character is 6 columns; row 10n is background,
  glyph rows at y = 10n+1 … 10n+8, row 10n+9 background. Every pixel of the box is painted (opaque box), with depth 0.
  **Verified live** (shot10): `Subtitle 18`, 33 chars → x = 60, box rows 180–189, first glyph column 61, bg index 32,
  fg 47 for colour 2.
* Colours for subtitle colour c: c odd → fg = 16c + 8, bg = 16(c−1) + 2; c even → fg = 16c + 15, bg = 16c.
* Font: 115 glyphs of 6×8 stored as ASCII art (`#` = foreground) at VA 0x45db8, 48 bytes each, row-major —
  read from the disc executable at run time (`text.rs` `Font::from_exe`). Character → glyph: 0x20–0x7e → c − 0x20; ß(0xdf) 0x5f, Ä(0xc4) 0x60,
  Ö(0xd6) 0x61, Ü(0xdc) 0x62, ä(0xe4) 0x63, ö(0xf6) 0x64, ü(0xfc) 0x65, à(0x85) 0x67, â(0x83) 0x68, é(0x82) 0x69,
  è(0x8a) 0x6a, ê(0x88) 0x6b, î(0x8c) 0x6c, ô(0x93) 0x6d, ù(0x97) 0x6e, û(0x96) 0x6f, ç(0x87) 0x70, ï(0x8b) 0x71,
  Ç(0x80) 0x72, anything else 0x66.
* Clearing: all lines are erased (the view background restored) when `ClearSubtitles` ran ([0x45728] = 1), when a
  view is loaded, at NewGame, or automatically **140 BIOS ticks (≈ 7.7 s) after the last Subtitle** (0x16b48).
  Replacing a line with a new Subtitle redraws it at the next frame.
* Translated text: `french.txt` / `german.txt` (loaded at start, 08) replace the strings at load time; the
  formats crate already parses `subtitle.txt`-style tables.

## Main menu (Esc, handler in 0x121d0 → requester 0x251b7(0x28))
Esc (one-shot [0xb86a3]) sets dt = 0 and opens requester 40; result in [0xbf870] (default 5):
| result | button (English / German / French strings at 0x42821…) | action |
|---|---|---|
| 0 | Start game (Male) | female = 0; NewGame(0) |
| 1 | Start game (Female) | female = 1; NewGame(0) (hero actor `dinette` instead of `fdinhe`) |
| 2 | Settings... | requester 0x31: toggles "Subtitles ON/OFF" [0x452c4], "Music ON/OFF" [0x452c8], "Sound effects ON/OFF"; turning music off stops the tune (INT 66h) |
| 3 | Save game... | only from an installed copy ([0x47b3c] or a `saved` path); requester 0x2a "Select slot and type in name to save" → slot [0xbf86c] ≥ 0, then Save(slot, name) |
| 4 | Load game... | installed copy only; requester 0x29 "Select game to load" → Load(slot) |
| 5 | (Esc again / cancel) | continue |
| 6 | Return to DOS | 0x11c98: sound driver shut down, exit |
Button rectangles (0x279c0…, `0x2744d(button, x = 20, y, w = 170)` relative to the requester box): y = 0x14 Male,
0x23 Female, 0x32 Save, 0x41 Load, 0x50 Settings, 0x69 Return to DOS (+ Cancel bottom right). **Verified live**
(shot11, menu opened by ForceEscapeKey after the hero's death; **rev 5 correction: exact box (55,25)–(264,174),
buttons at y = 45/60/75/90/105/130, see the rev-5 requester section**): box origin ≈ (55, 29) on screen, buttons at screen
y ≈ 49/64/79/94/109/134, x 75…245, Cancel ≈ (225, 160); mouse driven.
* Demo mode (`-d`, [0x47b48]): keys switch [0x451c4] (player in control); after 1080 BIOS ticks (≈ 59 s) without a key
  and with the hero not in a scene, control returns to the AI and NewGame(0) restarts with the other sex (attract
  loop); Esc in demo mode also toggles the sex and restarts.
* Skipping the intro: Start_scene's during code `duringStartscen` = `IF AnyKeyPressed RepeatScene "start" ENDIF` —
  any keypad key or SPACE jumps to scene `start` (the first gameplay position, view 45). **Verified live**: SPACE
  ~4 s after "Start game (Male)" gave control at once.
* `ForceEscapeKey` (used by the death scenes' end codes) opens this menu programmatically.

## NewGame(scene) 0x23581 and ResetWorld 0x234a1
```
NewGame(s): editor flags off; dt = 0; 0x10ea6 (stop sounds); unload the old hero actor "fdinhe" (if loaded);
            load actors\fdinhe.fan (male) / actors\dinette.fan (female) — or the archive chunk 0/1;
            hero = the loaded thing; 0xc7e64[hero] |= 2
            ResetWorld; LoadScene(s); LoadSceneActors; StartScene; hero.mode = 4
ResetWorld: world list = playing list = 0; hero ptr = 0 (restored by the caller);
            scene states &= 0xf1 (started/finished/flag cleared) for all 1000;
            per-thing state 0xc7e64 &= 0xf9 (known/dead cleared), poseSource 0xcba28 = 0, for all 500;
            InitThing for every loaded thing; subtitles cleared; every camera's lastActive = now − 1000000;
            every section's working height (+7) = file height (MapAreaHeight undone)
```
PlayEndScene(s) 0x2374e: dt = 0, abort the current frame, ResetWorld, LoadScene/LoadSceneActors, hero := first
script's thing, StartScene (09 "Hero death"). 0x236ea (same but keeps the hero) is used for "PlaySceneReset".

## Saved games `saved\NNNN.ecs` — Save 0x33425(slot 0…9, name), Load 0x33902(slot)
File name: `saved\` + 4 decimal digits of the slot (`saved\0003.ecs`), only slots < 10. All plain words are
**little-endian i16**; embedded FANT events are **big-endian** 10-byte events `(type, i, a, b, c)` as in FAN files.
```
 26 bytes   description: up to 25 chars, NUL padded (strncpy 25) + one 0 byte
 i16        female flag
 4000 bytes thumbnail: 80 columns × 50 rows, column-major (x outer, y inner): palette index of pixel (4x, 4y)
            of the displayed page (plane 0 of Mode X ⇒ x multiple of 4)
 actor dump: for every thing in the world list, its complete current actor as FANT events (0x2a5c0):
            ADD_THING(i 0, a id, b flags, c type) · START_POSITION(+0x96) · THING_FLAGS(flags, 0, colour +0x136) ·
            HELD_OFFSET · HELD_ROTATE · HELD_OFF_LEFT · HELD_ROT_LEFT · ACTOR_REP(rep,0,0) ·
            THING_CODE(+0x12c+1, +0x12e+1, +0x130+1) · per part, depth first (0x2a7d3):
              ADD_PART(i parent id, a id, b flags, c type) — ADD_PART_TO_THING for top-level parts —
              OFFSET · POSITION · ROTATE · VECTOR1 · VECTOR2 · COLOUR · FLAGS(flags, 0xffff) · DEF_OFFSET ·
              DEF_POSITION · DEF_ROTATE · DEF_VECTOR1 · DEF_VECTOR2 · DEF_COLOUR · DEF_FLAGS · ADD_POINT/OFFSET_POINT
              for its points · (children)
            then POINT_TO_POINT for parts that aim at a point, then per triangle ADD_TRIANGLE(p1,p2,p3) ·
            COLOUR_TRIANGLE(front, back) · TRIANGLE_FLAGS(flags, 0xffff)
            terminated by one NO_EVENT (all zero)
 i16 list   repertoires in use (rep list 0xb86e0 with +0x6a & 2) … −1
 i16 list   scenes in the playing list … −1
 per world thing (same order): i16 id, mode(+0x7c), pos(3), refPos(+0x84, 3), angles(3), slot(+0x90), +0x92,
            timer(+0xe2), +0x92 again (sic), aggression(+0xe4), hp(+0xe6), maxHp(+0xe8), hand state(+0xea),
            refM (+0xc0, 9 i16, column-major: for col 0..2, for row 0..2), then the running action:
              u8 1, i16 scene id, i16 t, i16 ai.flags   — a script of a playing scene
              u8 2, i16 action id, i16 t, i16 ai.flags  — an ordinary action
              u8 0                                        — none
            then holder: i16 holder thing id, i16 holder part id — or a single i16 −1 when not held
            … list terminated by i16 −1
 1000 × i16 scene state words
 500 × (i16 state 0xc7e64, then pos/angle interleaved: pos.x, ang.x, pos.y, ang.y, pos.z, ang.z, i16 rep,
        i16 hp, i16 poseSource 0xcba28)      — refreshed from every loaded thing first
 map areas (list 0xb86e8): i16 id, then 10 × (i16 section index; if != −1: i16 its working height byte) … −1
 i16 current tune [0x45734]
 i16 0x1234 (end marker; "End of SavedGame file problem" if missing)
```
Load mirrors it: clears the world (0x165d6, 0x32ae7), camera = none, subtitles cleared, skips the header and
thumbnail, applies the actor events through ApplyEvent (THING_FLAGS additionally clears flags 0x0008/0x0080/0x0400
and sets +0x136), reloads the repertoires, LoadScene + LoadSceneActors for each playing scene, restores each thing's
fields, re-links the running action (script found in the scene, "actor not in scene" otherwise; StartRunningAction
then t/flags overwritten), re-attaches held things ("Can't find HeldByPart"), AddToWorld, then the persistent arrays,
map-area heights, tune (0x11890), check 0x1234. An implementation that only needs its *own* compatible files can
write exactly this layout; actor/part records are fully described by the event stream.
The save/load requesters list the 10 slots by reading each file's 26-byte description (and the thumbnail, 0x24a18).

## rev 5 — Requester (dialog) rendering
Read from code (0x23ed5 open/draw/loop, 0x24424 item draw, 0x241a4 click, 0x23cb0 close, primitives below) and
**confirmed pixel-exact against the live capture** `re/work/shots/menu/menu_page1.raw`: the box region
55…264 × 25…174 (31 500 pixels, incl. the mouse cursor) re-rendered by `re/work/menu-re/render_menu.py` gives 0
differences. **Correction to rev 4:** the box origin is (55, 25), not (55, 29); the button rectangles start at
y = 45/60/75/90/105/130 (text rows 46/61/…), Cancel is (199, 155)–(255, 167).

### Records
Dialog record (requester 0x28 → 0x45384, initialised DATA; 0x27 uses the same record):
| off | type | meaning | 0x45384 |
|---|---|---|---|
| +0 | i16 | x, < 0 → centred `(320 − w) / 2` (C division) | −1 → 55 |
| +2 | i16 | y, < 0 → centred `(200 − h) / 2` | −1 → 25 |
| +4 | i16 | w | 210 |
| +6 | i16 | h | 150 |
| +8 | char* | title (0 = none) | 0 |
| +0xc | item* | first item | 0xc0ea0 |
| +0x10/+0x12/+0x14/+0x16 | i16 | computed left / right (= left + w) / top / bottom (= top + h), right/bottom exclusive | 55/265/25/175 |

Item record (0x1e bytes, filled at language setup by `0x2744d(item, x, y, w, h, text, callback, flags, next)`):
| off | type | meaning |
|---|---|---|
| +0 | i16 | x rel. to dialog left; < 0 → from the right edge: `left + dlg.w + x` |
| +2 | i16 | y rel. to dialog top; < 0 → `top + dlg.h + y` |
| +4/+6 | i16 | w (0 → 6·strlen(text)), h |
| +8 | char* | text |
| +0xc | fn | callback, called after a click (after the close when flag 0x2000) |
| +0x10 | u16 | flags: bits 0–6 result code (→ [0xbf8c4]); 0x80 text colour 0xc3 (disabled look); 0x100 sunken bevel (colours swapped); 0x200 no bottom edge; 0x400 no top edge; 0x800 text colour 0xdd; 0x1000 text-entry field; 0x2000 click closes the requester; 0x4000 text left-aligned at left+4; 0x8000 no fill/frame (label) |
| +0x12 | item* | next |
| +0x16/+0x18/+0x1a/+0x1c | i16 | computed left / right / top / bottom (right, bottom exclusive) |

Requester 0x28 list (English; all x = 20, w = 170, h = 10, flags 0x2000; the callbacks only store [0xbf870]):
| item | y | text | callback → [0xbf870] | screen rect (l,t)–(r,b) |
|---|---|---|---|---|
| 0xc0ea0 | 0x14 | Start game (Male) | 0x256a5 → 0 | (75,45)–(245,55) |
| 0xc0ebe | 0x23 | Start game (Female) | 0x256ba → 1 | (75,60)–(245,70) |
| 0xc0f36 | 0x32 | Save game... | 0x256e4 → 3 | (75,75)–(245,85) |
| 0xc0f54 | 0x41 | Load game... | 0x256f9 → 4 | (75,90)–(245,100) |
| 0xc0efa | 0x50 | Settings... | 0x256cf → 2 | (75,105)–(245,115) |
| 0xc0edc | 0x69 | Return to DOS | 0x2570e → 6 | (75,130)–(245,140) |
| 0xc1698 | x −66, y −20, w 56, h 12 | Cancel | 0x24b4c → 5 (for requester ids 0x27/0x28) | (199,155)–(255,167) |
The "Return to DOS" item's next pointer is the global 0xc0eee: 0x251b7 sets it to 0xc1698 (Cancel) for requester
0x28 and to 0 for requester 0x27 (same box without Cancel). German/French texts come from parallel tables
(0x27aeb…, 0x27c19…), with umlaut bytes patched in afterwards (e.g. `Zuruck` byte 3 → 0xfc).

### Primitives (page p: 0–2 Mode-X VRAM pages [0x4e160+4p], ≥ 3 linear buffers)
* Colour registers per page: fg = word 0xb0678[p], bg = word 0xb0684[p]; draw mode 0x47ffe[p]: 0 = XOR plot,
  1 = opaque plot/transparent text, 2 = opaque text (fg on bg). Pen 0x4e0d4[p] (x), 0x4e0c8[p] (y).
* `0x14450(p, x0, y0, x1, y1)` fill rectangle **inclusive** with fg. `0x1460b(p, x, y)` move pen.
* `0x148b5(p, x, y)` line from pen to (x, y): n = max(|dx|,|dy|), 16.16 DDA starting at pen + 0x8000, plots n
  points — **the end point is not plotted**; pen := (x, y). Clip 0…319 × 0…199.
* `0x13ba3(p, str, maxlen 0=∞)` text at pen with the 6×8 subtitle font 0x45db8 (same char map 0x14038), glyph
  rows pen.y … pen.y+7, pen.x += 6 per char; mode ≠ 2 → only `#` pixels painted (fg), mode 2 → background too.
* `0x13566(src, sx, sy, dst, dx, dy, w, h, flag)` rectangle copy between pages.
* Every primitive aimed at the displayed page first removes the software cursor (0x150fc) and redraws it after
  (0x14e2a), so the cursor always stays on top.

### Drawing recipe (0x23ed5; P = [0x450c8] = the page displayed now; colours are palette indices)
1. [0x454ee] = 1; enable the cursor (0x14dfb: [0x44d73] = 1, saved positions 0x44d8d[0/1] = −1); if the game's INT 9
   handler is installed ([0x45308]) restore the original one (0x348f3) — the keyboard goes back to the BIOS.
2. Compute the box (L, T, R, B) = (55, 25, 265, 175). Save the background: `0x13566(P, L, T, 1−P, L, T, w, h)` —
   the box area of the visible page is copied to the same place in the back page 1−P.
3. Fill (L, T)…(R−1, B−1) with **0xc9**. Mode 1.
4. Light edges **0xcf**: move (L, B−1); line → (L, T) (column L, rows B−1…T+1); line → (R, T) (row T, columns
   L…R−1).
5. Dark edges **0xc3**: move (R−1, T+1); line → (R−1, B−1) (column R−1, rows T+1…B−2); line → (L, B−1) (row B−1,
   columns R−1…L+1). Pixel (L, B−1) stays 0xcf. (Confirmed: column 55 rows 25–174 = 0xcf, row 25 = 0xcf,
   column 264 rows 26–174 = 0xc3, row 174 x 56–264 = 0xc3.)
6. Title (none for 0x45384): pen (L + (w − 6·len)/2, T + 10), fg 0xdd, bg 0xc9, transparent.
7. Each item (0x24424), rect (l, t, r, b) as in the table:
   * unless flag 0x8000: fill (l, t)…(r−1, b−1) with 0xc9;
   * top/left colour = 0xcf (0xc3 if flag 0x100): move (l−1, b); line → (l−1, t−1) (column l−1, rows b…t);
     unless 0x400: line → (r+1, t−1) (row t−1, columns l−1…r);
   * bottom/right colour = 0xc3 (0xcf if flag 0x100): move (r, t); line → (r, b) (column r, rows t…b−1);
     unless 0x200: line → (l−1, b) (row b, columns r…l).
     So the frame lies **outside** the filled rect: Male = light column 74 rows 44–55 + row 44 x 74–245, dark
     column 245 rows 45–54 + row 55 x 75–245 (confirmed).
   * text colour 0xd8 (0xdd if flag 0x800, 0xc3 if flag 0x80), bg 0xc9, transparent; pen x = l + (w − 6·len)/2
     (C division; l + 4 if flag 0x4000), y = t + (h − 8)/2 → Male text at (109, 46), Cancel at (209, 157)
     (confirmed: all six buttons and Cancel contain only 0xc9 and 0xd8).
   * text-entry field being edited ([0xbf8b8] and item = [0xbf8bc]): the character under the caret [0xbf884] is
     redrawn in mode 2 with fg 0xc9 on bg 0xdd (a space, string 0x41886, at the end of the text).
8. Mouse cursor (0x14e2a): 8×8 ASCII mask at 0x44d91, top-left = hotspot = (mouse x [0x44d8b], y [0x47b72]),
   `#` → 0xdd, `.` → 0xd1, `-` → 0x00, space transparent, clipped at x 320/y 200; the 64 bytes under it are
   saved at 0x4e0e0 + 64·page. Mask (confirmed at (80, 49) in the capture):
   ```
   ######
   #....-
   #...#
   #....#
   #.-...#
   #- -...-
       -.-
        -
   ```
   Mouse x is −1 until the first INT 33 event (no cursor before that); x = driver x / 2.
Palette (fixed game palette, 6-bit): 0xc3 (12,0,0), 0xc9 (23,0,0), 0xcf (34,0,0), 0xd1 (37,0,0), 0xd8 (50,8,8),
0xdd (59,18,18), 0x00 black.

### Interaction (0x23ed5 loop 0x24105, 0x241a4)
* Loop until [0xbf8cc] ≠ 0: `0x14d8e` polls the mouse — only when the INT 33 callback flagged an event
  ([0x44d7b]) it moves the cursor (erase at old position, draw at new) and returns the event mask & 0x1e.
  On a **left-button press** event (bit 2) every item is hit-tested with `l ≤ x < r, t ≤ y < b`; otherwise, if a
  text field is being edited, keys go to 0x24744; otherwise a pending BIOS key is read and **discarded** (Esc does
  not close the menu, there is no keyboard selection).
* **No hover highlight, no pressed-state redraw**: the capture with the cursor over "Start game (Male)" is identical
  to the idle rendering. The click acts on the press: flag 0x2000 → close (0x23cb0) and [0xbf8cc] = 1, then
  result [0xbf8c4] = flags & 0x7f and the callback runs (sets [0xbf870]). A text-entry item (0x1000) instead
  starts editing and redraws itself.
* Close 0x23cb0: copy the saved box from page 1−P back to P (`0x13566(1−P, L, T, P, L, T, w, h)`), then copy the
  view background page 3 → page 2 (full 320×200, flag 0xc0) and z-buffer 2 → z-buffers 1 and 0 (0x13aa2: 16-bit
  z-buffers at 0x4e178 + 0x1f400·i, 320×200), [0x450d5] = 2, clear bit
  0x08 of byte +3 of every thing in list [0xb86ec] (forces the actors to be redrawn) and set every drawn subtitle
  line (state 2) back to 1 (redraw). Back in 0x23ed5: reinstall the game keyboard handler (0x34622) if it was
  removed, cursor off (0x14f13 = erase on both pages, [0x44d73] = 0) — except for requester 0x4545c, which is
  drawn only (no loop, cursor stays).
* So during the menu the visible page P holds game frame + dialog + cursor; the back page 1−P holds the previous
  frame with the clean box area pasted in (capture: page 0 inside the box = game pixels).

Still open: which requesters set flags 0x100/0x800/0x80 (Settings toggles, save/load slot lists 0x29/0x2a with
the 80×50 thumbnail at (35, 44)); the text-edit key handler 0x24744.

## rev 6 — Settings / Load / Save requesters, language patches, save-file `type` fields, real saved games
Read from code (dispatcher 0x251b7, item setup 0x27d64…0x281a8 / 0x274a6…0x27528, callbacks 0x2578f/0x257c3/0x25764
(settings), 0x272e5 (load slot), 0x27337 (save slot), 0x24b4c (Cancel), 0x24bc2 (OK), thumbnail 0x249ac, text edit
0x24744); colours/geometry of the load requester **confirmed on a live VRAM dump** (`re/work/saves/req_load_page0.*`).
Item fields/flags and the drawing recipe are those of rev 5. All boxes are centred (dialog x/y = −1).

### Settings — requester 0x31, dialog 0x45444 (w 200, h 104 → box (60,48)–(259,151)), title at dialog+8
Title "Settings" / "Einstellungen" / "Options" (set at open, 0x25649), drawn 0xdd at (L + (200 − 6·len)/2, T + 10).
Before drawing, 0x257f7/0x25870/0x25906 set the three texts from the flags. Items (chain Music → Sound → Subtitles → OK):
| item | rel x,y,w,h | screen rect | text (EN, 24 chars, padded with spaces) | flags | callback |
|---|---|---|---|---|---|
| 0xc1620 | 25,30,150,10 | (85,78)–(235,88) | `Music                 ON` / `…OFF` | 0, **+0x80 (text 0xc3) when no sound hardware** ([0x44d1b] == 0) | 0x2578f: if hardware, [0x452c8] ^= 1; re-text; redraw item (0x23d83) |
| 0xc163e | 25,45,150,10 | (85,93)–(235,103) | `Sound effects         ON` / `…OFF` | same | 0x257c3: [0x452cc] (effects) |
| 0xc1602 | 25,60,150,10 | (85,108)–(235,118) | `Subtitles             ON` / `…OFF` | 0 | 0x25764: [0x452c4] ^= 1 |
| 0xc037e | 10,−20,56,12 | (70,132)–(126,144) | `OK` | 0x2000 | 0x24bc2 (id 0x31: [0xbf874] = 0) |
No Cancel. The toggles do not close the box (no 0x2000); each click flips the flag and redraws only that item.
German: `Musik … AN/AUS`, `Soundeffekte`, `Untertitel`; French: `Musique … OUI/NON`, `Effets sonores`, `Sous-titres`.
(rev 4 listed the order Subtitles/Music/Effects: the real top-to-bottom order is Music, Sound effects, Subtitles.)

### Load (0x29) / Save (0x2a) — dialog 0x4539c (w 270, h 165 → box (25,17)–(294,181)), no dialog title
First item pointer (dialog+0xc = 0x453a8) = 0xc0f90 (load list) or 0xc10da (save list). Chain: slot 0 … slot 9 →
0xbf94c (title line 2) → 0xbf988 (title line 1) → Cancel 0xc039c → OK 0xc037e.
| item | rel x,y,w,h | screen rect | flags | notes |
|---|---|---|---|---|
| slot i (0–9) | 102, 27+11i, 158, 8 | (127, 44+11i)–(285, 52+11i) | load: `i \| 0x4000 \| 0x100`; save: `i \| 0x4000 \| 0x100 \| 0x1000 \| 0x2000`; selected: `\| 0x800` | text = 26-byte description buffer (load 0xbfcf4+26i, save edit copy 0xbfdf8+26i), left-aligned at l+4, y = t (h 8) |
| 0xbf988 | 18, y1, 230, 10 | (43, 17+y1)–(273, 27+y1) | 0x8800 (label, 0xdd) | title line 1; y1 = 10 for one line, 5 for two |
| 0xbf94c | 18, 15, 230, 10 | (43,32)–(273,42) | 0x8800 | title line 2 ("" unless the language needs two lines) |
| Cancel 0xc039c | −66, −20, 56, 12 | (229,162)–(285,174) | 0x2000 | 0x24b4c: ids 0x29/0x2a → [0xbf86c] = 0 |
| OK 0xc037e | 10, −20, 56, 12 | (35,162)–(91,174) | 0x2000 | 0x24bc2: load → Load(slot) if slot ≥ 0; save → Save(slot, editbuf[slot]) if slot ≥ 0 |
Titles: EN load "Select game to load", save "Select slot and type in name to save" (one line, y1 = 10); DE load
"Wählen Sie den Spielstand zum Laden" (one line), save "Wählen Sie einen Platz" / "und geben Sie den Namen ein"
(y1 = 5); FR load "Selectionnez le jeu à charger", save "Selectionnez une ligne" / "et tapez un nom du jeu à saver".
Live colours (load requester, confirmed): box frame as rev 5; slot rects filled 0xc9 with **sunken** frame (dark
0xc3 top/left, light 0xcf bottom/right — flag 0x100); selected slot text 0xdd, other slots 0xd8; text starts at x 131.
* Open (0x2535e): for each slot, description := "" then the first 26 bytes of `saved\000N.ecs` if it exists, copied
  into the save edit buffer; clear 0x800 everywhere; **slot 0 preselected** ([0xbf86c] = 0, 0x800 on slot 0).
* Thumbnail (0x249ac(slot), not an item): drawn **directly into the displayed VRAM page** at **(35,44), 80×50, 1:1**
  (pixel (x,y) of the stored column-major thumbnail at (35+x, 44+y)); slot < 0 or missing file → fill (35,44)–(114,93)
  inclusive with colour 0 (returns 0). At open the area is black; clicking a slot draws its thumbnail.
* Load slot click (0x272e5): move the 0x800 highlight to the clicked slot, slot := i, draw its thumbnail; if the file
  is missing slot := −1. The box stays open; OK loads. The menu (0x12802) repeats the requester while slot < 0 and
  says "No game selected!" (requester 0x32 message) otherwise.
* Save slot click (0x27337, a text field 0x1000): first call ([0xbf88c] == 0): thumbnail of that slot, restore every
  edit buffer from the descriptions, **empty the clicked slot's buffer**, move the highlight, redraw — editing starts
  (caret = character cell drawn 0xc9 on 0xdd). Keys (0x24744): ← → move the caret, Del/Backspace delete, printable
  characters insert (handler not fully transcribed), **Enter** ends editing: redraw, close (flag 0x2000), result, then the callback again with
  [0xbf88c] = 1 → **Save(slot, buffer)** immediately. OK also saves (to the preselected/clicked slot).
* Save is only offered when [0x47b3c] (E_CONFIG byte 0x4c, install level) ≠ 0 (or a `saved` path check); else a
  yes/no box offers to run the installer (0x259c0). The `saved` directory must exist (fopen `saved\000N.ecs`, "wb").
  Live recipe: write 1 to [0x47b3c] and create `SAVED` in the mounted game directory.
* Live note: the mouse coordinates of the DOSBox MCP (`mouse_move x_abs`) are **driver units = 2 × screen x** (y 1:1);
  during requesters `screen_capture mode raw` returned stale images — use `mode: rendered` or a VRAM dump.

### Language character patches (code-patched bytes; the font map 0x14038 itself is fixed)
The 6×8 font is never modified at run time; accented letters come from byte patches of the string literals at setup
time (Latin-1 codes for German, CP437 codes for French — both map to glyphs through 0x14038, rev 4 table):
| where | string | patch | result |
|---|---|---|---|
| 0x279c9 | "Francais" (language item) | [4] = 0x87 | Français |
| 0x27b1f | "Zuruck zu DOS" | [3] = 0xfc | Zurück zu DOS |
| 0x27c10 | "Spiel starten (mannlich)" | [0x10] = 0xe4 | (männlich) |
| 0x2529a | "Wahlen Sie den Spielstand zum Laden" | [1] = 0xe4 | Wählen |
| 0x252b8 | "Selectionnez le jeu a charger" | [0x14] = 0x85 | jeu à charger |
| 0x2531e | "Wahlen Sie einen Platz" | [1] = 0xe4 | Wählen |
| 0x25350 | "et tapez un nom du jeu a saver" | [0x17] = 0x85 | jeu à saver |
| 0x25490 | "Wahlen Sie Ihre Soundkarte oder" (setup) | [1] = 0xe4 | Wählen |
Message boxes built with sprintf use `%c` with the code pushed (e.g. "M%cchten Sie …" with 0xf6 = ö, "un jeu sauv%c"
with 0x82 = é). French "Selectionnez" keeps a plain e (no patch).

### `type` (c) field of ADD_THING / ADD_PART in save files (0x2a5c0, 0x2a7d3, writer 0x284b6)
The writer copies the object's first three words: a = +0 id, b = +2 flags, c = **+4 object kind**. AllocThing
(0x1af6d) sets thing+4 = **7**, AllocPart (0x1b021) sets part+4 = **4**, and nothing changes them, so every
ADD_THING has c = 7 and every ADD_PART / ADD_PART_TO_THING has c = 4 (top-level parts: the parent object's kind is 7
→ ADD_PART_TO_THING with i = 0). **Verified on the real save**: 4 × ADD_THING c 7, 148 × ADD_PART c 4,
4 × ADD_PART_TO_THING c 4. (The c values found in actor files are not the in-memory kind; the loader ignores c.)

### Real saved games (rev 6, DOSBox) — `re/work/saves/`
| file | state | frame / world |
|---|---|---|
| `s0_control_start_0000.ECS` (42 854 bytes, description "CONTROL START") | new male game, SPACE-skip of the intro, saved a few seconds after control started: view 45, world list liddlegirl 24 (mode 3), bridge 2, horse 3, hero 0 (15310,0,−6748) yaw 0xc800 mode 4 rep 0 hp 400/400; no scene playing | `s0_frame_at_save.png/.raw` (exact frame: displayed page 1 outside the requester box + the clean copy in page 0 inside it — `mkframe.py`), `s0_world.txt`, memory image `s0.pkl`, planes `s0_vram_result.txt` |
| `s1_sword_0001.ECS` (33 202 bytes, description "SWORD FORGESWORD FORGE" — typed twice) | same game after teleporting into the forge cell (scene 23 `forge3` dropped the sword) and **KP3 pick-up**: view 82, hero (7250,0,−3620) yaw 0xb400 rep 35, +0xea 3, **sword 22 held by hero part 0** (mode 7, flags 0x032d), scene 715 playing, sparks 409–411, thing 252 | `s1_frame_at_save.png/.raw`, `s1_world.txt`, `s1.pkl`, `s1_vram_result.txt` |
Checks: the stored 80×50 thumbnail equals pixel (4x, 4y) of the composed frame — 0 differences for s0, 1 pixel for s1
((176,192), outside the box; not explained). Both end with 0x1234. The world memory was read while the save requester
was open (the game is frozen from the Esc press until the requester closes, so it is the saved state); the save was
then completed with Enter. Also: requester screenshots `requester_save_empty.png`, `requester_save_editing.png`,
`requester_load_slot0.png` and the load-requester VRAM page `req_load_page0.*`.
Side observation: with the intro skipped by SPACE, liddlegirl is still in the world at control start — the start
cell's section code `intro` loads her (07 rev 5 expected her missing; corrected).
Unexplained live: a Cancel click in the load requester did not visibly close it; not investigated further.
