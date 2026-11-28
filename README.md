# Ecstatica · Asset Explorer

A browser-based viewer for every asset on the original *Ecstatica* (Andrew Spencer Studios / Psygnosis, 1994) CD.
Nothing is extracted or converted ahead of time — the app reads `game/ecstatica.iso` directly and decodes each
format on the fly.

```bash
npm install
npm run dev        # opens http://localhost:5173/viewer.html
```

The ISO is served from `./game/ecstatica.iso` (dev and `npm run preview`). If it is not there, the page shows a
drop zone and you can drag any copy of the disc image onto it. The image is never uploaded anywhere.

## What you can look at

| Section | Source on disc | Notes |
| --- | --- | --- |
| Images | `GRAPHICS/*.RAW`, `TITLE_S.RAW` | “mhwanh” 8-bit stills with their own palette |
| Views | `VIEWS/*.RAW` | 320×200 backdrops + 16-bit depth buffer (colour / depth / split) |
| Actors | `FILES/ECSTATIC` | ellipsoid skeletons, rendered in 3D with the original palette-ramp shading |
| Animations | `FILES/ECSTATIC` | key-framed actions, played on a matching skeleton with limb IK |
| Scenes | `FILES/ECSTATIC` | multi-actor cut-scenes with their sound and script cues |
| Sounds | `FILES/ECSTATIC` | signed 8-bit PCM, WAV export |
| Music | `FILES/ECSTATIC` | “Sound Images” sequences, 75 tunes × 5 sound cards, piano roll + built-in synth |
| Scripts | `CODE/ECSTATIC.FAN` | the game's own scripting language (source text is on the disc) |
| Subtitles | scripts + `GERMAN.TXT` / `FRENCH.TXT` | all three languages side by side |
| World map | `CODE/ECSTATIC.FAN` | 128×128 sector grid: terrain height and camera coverage |
| Palette & shading | `TITLE_S.RAW`, `SHADEMAP.DAT` | global palette, the 16 ellipsoid colours |
| Disc files | ISO-9660 directory | hex viewer for everything |

Keyboard: `⌘K` search everything · `/` filter · `↑ ↓` browse · `[ ]` switch section · `Space` play · `?` cheat sheet.

## Code map

```
viewer.html            entry page
src/main.ts            boot (ISO fetch / drop zone), app shell, routing, command palette
src/lib/iso.ts         ISO-9660 reader
src/lib/fant.ts        FANT container: 10-byte event streams, scripts, sounds, world tables
src/lib/game.ts        catalogue over the disc (OFFSETS table → archive chunks)
src/lib/images.ts      mhwanh stills, RLE/delta view decoder
src/lib/actor.ts       skeleton building, pose solving (FK + two-bone IK), animation & scene sampling
src/lib/music.ts       Sound Images sequence parser, Web Audio synth, offline WAV bounce
src/ui/*               one module per section, plus the three.js rig and shared widgets
```

## Format notes (short version)

* **Archive** – `OFFSETS` is 3525 big-endian u32 offsets into `FILES/ECSTATIC`, in fixed slot ranges:
  scenes 0–999, actors 1000–1499, actions 1500–2499, repertoires 2500–2649, sounds 2650–3149, music 3150–3524
  (music slot = sound card × 75 + tune). Each target is a small `FANT` file.
* **FANT events** – `(type, index, v1, v2, v3)` as five big-endian int16. An actor is a list of
  `ADD_PART` / `OFFSET` / `ROTATE` / `VECTOR1` (half-axes) / `VECTOR2` (centre) / `COLOUR` … events.
* **Skeleton maths** – a child joint sits at `parent centre + OFFSET`; orientation is `Ry·Rx·Rz` from three
  16-bit angles; y points down, z forward. Parts flagged `0x20` start a two-bone limb whose end part carries
  an absolute `POSITION` target in actor space, solved by IK.
* **Animation timing** – action keys are fractions (0…65535) of the action length, which is given in
  game ticks; scene keys are absolute tick numbers. Game time advances 3 ticks per BIOS timer tick
  (1193182 / 65536 ≈ 18.2065 Hz), i.e. ≈ 54.62 ticks per second, and the original renders one frame per
  timer tick (≈ 18.2 fps). The viewer interpolates smoothly by default; “18 fps” steps at the original rate.
* **Views** – two run-length/delta packed planes (colour bytes, depth words stored `>> 2`). View *n* belongs
  to camera *n* of the world table, and the sector records name the camera that covers each patch of ground.

Things that are inferred rather than verified against the executable: the IK bend plane,
music tempo scale and the synth voices (the real music drivers are 16-bit x86 code for specific sound cards).

Format groundwork that helped: Fabian Hachenberg's `pyecstaticalib` notes on the FANT container and view packing.
