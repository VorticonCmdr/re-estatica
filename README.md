# re-estatica

A reimplementation of *Ecstatica* (Andrew Spencer Studios / Psygnosis, 1994), the ellipsoid-rendered horror
adventure that never got a modern port. It has three parts:

* **Play** (`play.html`): the whole game running in the browser. The engine is written in Rust, compiled to
  WebAssembly, and rebuilt from reverse engineering of the DOS executable. With every option off it renders
  frames bit-identical to DOS, and it loads real DOS save games.
* **Enhancements**: sixteen optional improvements (higher resolution, real perspective, lighting, shadows,
  smooth animation, positional audio, modern controls, bug fixes …), each a switch in the in-game Options.
* **Asset Explorer** (`viewer.html`): a browser tool for looking at every asset on the CD: stills,
  backdrops, actors, animations, cut-scenes, sounds, music, scripts, subtitles and the world map.

**Try it: <https://vorticoncmdr.github.io/re-estatica/>** — runs entirely in your browser. The first
time, it asks for your disc image; after that the image is kept in the browser's private storage.

**No game data is included.** You need your own copy of the original CD as an ISO image. Nothing is
extracted or converted ahead of time: both pages read the disc image directly and decode it on the fly.

## Quick start

```bash
npm install
mkdir -p game && cp /path/to/your/ecstatica.iso game/ecstatica.iso

npm run build:wasm   # compile the Rust engine → public/ecstatica.wasm (needs Rust, see below)
npm run play         # http://localhost:5173/play.html
npm run dev          # http://localhost:5173/viewer.html   (Asset Explorer)
```

Add `-- --host` (e.g. `npx vite --host`) to reach the pages from other devices on your network.
If `game/ecstatica.iso` is missing, the pages show a drop zone and you can drag a disc image onto it.
The image never leaves your machine; it is kept in the browser's private storage (OPFS) so you only choose
it once.

`npm run build` writes a static site to `dist/` that works under any path. Every push to `main` is built
and published to GitHub Pages by `.github/workflows/pages.yml`.

Building the engine needs a Rust toolchain with the WebAssembly target:

```bash
rustup target add wasm32-unknown-unknown
```

The engine crates have no dependencies and use no wasm-bindgen; the web build is a plain
`extern "C"` module of about 0.9 MB.

## Playing

The game starts with the original intro and title screen. Esc opens the original game menu (new game,
load, save, options, quit). The gear button opens the Options sheet with the sound, subtitle and language
settings and all enhancements. Saves are kept in the browser (IndexedDB), in the original `.ecs` format, so
they can be exported and imported, and original DOS saves load too.

| Action | Numeric keypad (original) | Laptop, right hand | Laptop, left hand |
| --- | --- | --- | --- |
| Walk forward / back | 8 / 2 | I / , | W / S |
| Turn left / right | 4 / 6 | J / L | A / D |
| Attacks / dodge | 7 / 9 / 5 | U / O / K | Q / E / X |
| Left / right hand | 1 / 3 | M / . | Z / C |
| Fight stance | 0 | Space | Space |
| Sneak / walk / run | F1–F4 / F5–F8 / F9–F12 | 1 / 2 / 3 | 1 / 2 / 3 |
| Menu / confirm | Esc / Enter | | |

Gamepads work too: left stick or d-pad to move, X / B attacks, A dodge, LT / RT the hands, LB / RB fight
stance, Start the menu.

## Enhancements

Every enhancement is off by default; with all of them off the game looks, sounds and plays exactly like
the DOS original. The Options sheet has two presets: **Original (1994)** and **Enhanced** (everything on
except modern movement). Settings are remembered in the browser.

The original draws its people from ellipsoids, each one a flat disc shaded from a 128×128 lookup table and
stamped into a pre-rendered 320×200 backdrop with a depth buffer. Most graphics enhancements replace that
step with a proper per-pixel renderer while keeping the same scene, camera and backdrops.

| Group | Option | Values | What it does |
| --- | --- | --- | --- |
| Characters | Render scale | 1×, 2×, 3×, 4× | Draws characters (and the output frame) at a higher internal resolution. |
| | True perspective | off / on | Real perspective-projected ellipsoids instead of the original weak-perspective discs. |
| | Smooth shading | off / dither / smooth | Removes the banding of the original 32-step palette ramps. |
| | Real lighting | off / on | A light direction per location with specular and rim light, instead of the shading baked into the table. |
| | Soft joints | off / subtle / strong | Blends ellipsoids of one figure smoothly where they meet, instead of hard creases. |
| | Shadows | off / blob / cast | A soft blob under each figure, or ellipsoid shadows cast onto the backdrop's depth. |
| | Ambient occlusion | off / on | Darkens the contact areas between body parts. |
| | Maximum detail | off / on | Draws every part regardless of the original detail-level flags. |
| Backdrop | Backdrop upscaler | nearest / Scale2x·3x / xBR-style / bilinear | How the 320×200 backgrounds are enlarged at higher render scales. |
| Animation | Smooth animation | off / on | Renders at the display's refresh rate with poses interpolated between the original 18.2 Hz frames. |
| | Curved motion | off / on | Spline interpolation between animation keys and no 1/256-turn angle steps. |
| Audio | Positional audio | off / on | Effects get stereo position and distance falloff relative to the camera. |
| | Reverb | off / light / full | Reverb that depends on the location. |
| | Sample smoothing | off / linear / band-limited | Interpolated playback of the 8-bit samples instead of nearest-sample. |
| Gameplay | Modern movement | off / on | Camera-relative movement; tank controls remain in fight stance. |
| | Bug fixes | off / on | Fixes for three documented defects of the original (see `crates/engine/BUGFIXES.md`). |

None of the graphics, animation or audio options affect the game logic: a scripted run gives identical game
state with them on or off. Things to know:

* Light directions per location are estimated, so real lighting and cast shadows look wrong in some views.
* Smooth animation shows the blend between the previous and current logic frame, which adds about 55 ms of
  display latency.
* At 4× with everything on, close-ups cost about 5 ms per frame; 3× is comfortable at 120 Hz.
* The backdrops exist only at 320×200, so the upscalers can reshape them but cannot add detail.

## Asset Explorer

![Asset Explorer showing the heroine's ellipsoid model with its skeleton](docs/img/asset-explorer-actor.png)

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

## How it is built

```
viewer.html, src/main.ts, src/lib/*, src/ui/*   Asset Explorer (TypeScript + three.js)
play.html, src/play*.ts                         web shell: canvas, input, audio, saves, options
crates/formats   ecstatica-formats   disc formats: ISO-9660, FANT, views, stills, actors, music
crates/synth     ecstatica-synth     wavetable music synthesiser for the game's sequences
crates/engine    ecstatica-engine    the game: world, script VM, AI, combat, renderer, menus, saves, enhancements
crates/web       ecstatica-web       WebAssembly exports for play.html
docs/re/         reverse-engineering notes (projection, ellipsoid raster, IK, world, scripts, AI, saves …)
re/tools/        helper scripts used for the reverse engineering (ISO, FANT, LE unpacker, CDP screenshots)
```

The engine has no I/O or platform code; a shell supplies the disc image, input, a timer and an audio
callback, and gets back a framebuffer and samples. That keeps it portable: the browser shell exists, and
native shells for macOS, Linux and Windows are planned.

How it was checked against the original:

* The renderer is an integer port of the DOS rasteriser and matches frames dumped from the running game
  pixel for pixel (64 000 of 64 000).
* Two real DOS save games load, and their first frames match the original.
* Timing follows the original: 3 game ticks per BIOS timer tick, one frame per timer tick.
* `cargo test -p ecstatica-engine --release` runs the suite (exact raster, real saves, a long soak, the
  enhancements, audio goldens). Tests that need the disc look for `game/ecstatica.iso`.
* `cargo run -p ecstatica-engine --release --example shot -- …` renders scripted screenshots to PNG.

Still provisional: a handful of details the reverse engineering has not settled yet (marked PROVISIONAL in
the engine source), and the music, which is a reinterpretation for a built-in synth rather than an
emulation of the original sound-card drivers.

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

The viewer's skeleton/IK solver predates the reverse-engineering work and is an approximation; the engine
(`crates/engine`) uses the exact fixed-point port documented in `docs/re/03-skeleton-ik.md`. The music synth
is a reinterpretation: the original drivers are 16-bit x86 code for specific sound cards.


## Licence

The code in this repository is released under the [MIT licence](LICENSE). That covers this project's
source only. *Ecstatica* itself, its data, artwork, music and name belong to their respective owners; no
game data is distributed here, and you need your own copy of the original disc.
