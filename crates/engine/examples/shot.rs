//! Run scripted input against the real disc and write PNG screenshots.
//!
//! `cargo run -p ecstatica-engine --release --example shot -- <name> <script>`
//! script: comma-separated steps `KEYS:FRAMES[:shot]`, KEYS = letters
//! u d l r (arrows) 1 2 3 (ACTION1-3) s (space) k7 k9 k5 k1 k3 (keypad) E X (Enter, Esc) or
//! F1..F5, F9 joined with '+', '-' for none; frames at 60 fps.
//! Extra steps: `pos=X/Y/Z/YAW` (hero placement), `near=ID[/DX/DZ]` (hero next to thing ID),
//! `world` (print the world list), `click=X/Y` / `hover=X/Y` (pointer, for the menus).
//! A step ending in `:s` saves `re/work/engine-shots/<name>_<n>.png` after it. Also accepts
//! `cam=N` to teleport first, `skip` (jump to the end of the intro), `lang=de|fr`, `enh=ID/V`
//! (set an enhancement, e.g. `enh=15/1` camera-relative movement).
//! Example: `walk cam=162,-:30:s,u:60:s,u:60:s`. A third argument `intro` boots like the original
//! (Start_scene); the default is the debug instant start (player control at once).
//!
//! Enhanced renderer: an extra argument `enh=<id>:<value>,…` (ids of `enhance::Setting`) sets
//! enhancements before the script; steps `enh=<id>:<value>+…` change them mid-script,
//! `cmp=NAME[/X/Y]` writes `re/work/engine-shots/enh/NAME_cmp.png` (original vs each setting
//! individually at 4× vs all on, cropped around the hero or screen point X/Y) plus full frames
//! `NAME_orig.png` / `NAME_all.png`, and `load=PATH` loads an original saved game, `bench=N` times N renders of the current state with the
//! current settings (full `render` and the display-rate `present_enhanced`).
//!
//! Animation: `seq=NAME[/N/F/KEYS]` advances F logic frames in N equal display steps holding
//! KEYS (default 6 sub-frames across 2 frames, `u`) and writes the contact sheet
//! `re/work/engine-shots/anim/NAME.png`: one row per presentation — logic rate (the newest logic
//! pose, i.e. the original's stepping), SmoothAnimation linear, SmoothAnimation + spline — of
//! crops around the hero (needs `enh=10:1,11:1`). `animbench=N` times the display-rate
//! re-pose (float solve of every drawn thing) and the full presented frame.
use ecstatica_engine::{key, Game, Input, HEIGHT, WIDTH};
use std::time::Instant;

fn keys_of(s: &str) -> u32 {
    let mut k = 0;
    for p in s.split('+') {
        k |= match p {
            "u" => key::UP,
            "d" => key::DOWN,
            "l" => key::LEFT,
            "r" => key::RIGHT,
            "1" => key::ACTION1,
            "2" => key::ACTION2,
            "3" => key::ACTION3,
            "E" => key::ENTER,
            "X" => key::ESCAPE,
            "s" => key::ACTION1,
            "k7" => key::KP7,
            "k9" => key::KP9,
            "k5" => key::KP5,
            "k1" => key::KP1,
            "k3" => key::KP3,
            "F9" => key::F1 << 8,
            "F5" => key::F1 << 4,
            "F1" => key::F1,
            "F2" => key::F1 << 1,
            "F3" => key::F1 << 2,
            "F4" => key::F1 << 3,
            _ => 0,
        };
    }
    k
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let name = args.get(1).cloned().unwrap_or_else(|| "shot".into());
    let script = args.get(2).cloned().unwrap_or_else(|| "-:30:s".into());
    let iso = std::fs::read("game/ecstatica.iso").expect("game/ecstatica.iso");
    let t0 = Instant::now();
    let intro = args.get(3).is_some_and(|a| a == "intro");
    let mut g = if intro {
        Game::new(iso).expect("engine init")
    } else {
        Game::new_instant(iso).expect("engine init")
    };
    eprintln!("init {:?}", t0.elapsed());
    for a in args.iter().skip(3) {
        if let Some(e) = a.strip_prefix("enh=") {
            set_enh(&mut g, e, ',');
        }
    }
    std::fs::create_dir_all("re/work/engine-shots").unwrap();
    let mut n = 0;
    let mut frames = 0u32;
    let mut busy = std::time::Duration::ZERO;
    let mut audio = vec![0.0f32; 1470];
    let trace = std::env::var("TRACE").is_ok();
    let mut last_code = None;
    for step in script.split(',') {
        // place=VIEW/X/Y/Z/YAW[/DUR/T]: hero placement for comparison with re/work/shots
        // (DUR picks the repertoire action with that duration; `aN` names action N directly).
        if let Some(c) = step.strip_prefix("place=") {
            let explicit = c
                .split('/')
                .nth(5)
                .and_then(|x| x.strip_prefix('a'))
                .and_then(|x| x.parse::<i32>().ok());
            let c = &c
                .split('/')
                .map(|x| x.trim_start_matches('a'))
                .collect::<Vec<_>>()
                .join("/");
            let v: Vec<i64> = c
                .split('/')
                .map(|x| {
                    if let Some(h) = x.strip_prefix("0x") {
                        i64::from_str_radix(h, 16).unwrap()
                    } else {
                        x.parse().unwrap()
                    }
                })
                .collect();
            let yaw = v[4] as u16 as i16 as f32;
            let act = explicit.or_else(|| {
                v.get(5).and_then(|&d| {
                    g.repertoire()
                        .into_iter()
                        .find(|r| r.2 == d as u32)
                        .map(|r| r.1)
                })
            });
            eprintln!("place: action {act:?}");
            g.place_hero(
                v[0] as usize,
                [v[1] as f32, v[2] as f32, v[3] as f32],
                yaw,
                act,
                v.get(6).copied().unwrap_or(0) as u32,
            );
            continue;
        }
        // pos=X/Y/Z/YAW: put the hero there (camera of the section under it)
        if let Some(c) = step.strip_prefix("pos=") {
            let v: Vec<f32> = c.split('/').map(|x| {
                if let Some(h) = x.strip_prefix("0x") { i64::from_str_radix(h, 16).unwrap() as u16 as i16 as f32 } else { x.parse().unwrap() }
            }).collect();
            let w = g.assets.world();
            let cam = ecstatica_engine::world::find_section(w, v[0], v[1], v[2]).map_or(g.cam, |r| r.camera() as usize);
            g.place_hero(cam, [v[0], v[1], v[2]], v.get(3).copied().unwrap_or(0.0), None, 0);
            continue;
        }
        // near=ID[/DX/DZ]: put the hero next to thing ID (default 450 units east, facing west)
        if let Some(c) = step.strip_prefix("near=") {
            let v: Vec<f32> = c.split('/').map(|x| x.parse().unwrap()).collect();
            let id = v[0] as usize;
            if let Some(p) = g.things.get(id).and_then(|t| t.as_ref()).map(|t| t.actor.pos) {
                let (dx, dz) = (v.get(1).copied().unwrap_or(450.0), v.get(2).copied().unwrap_or(0.0));
                let yaw = ecstatica_engine::math::atan2_16(-dx, -dz);
                let cam = g.cam;
                g.place_hero(cam, [p[0] + dx, p[1], p[2] + dz], yaw, None, 0);
            } else {
                eprintln!("near: thing {id} missing");
            }
            continue;
        }
        if step == "sec" {
            let h = g.hero().pos;
            let w = g.assets.world();
            if let Some((c, r)) = ecstatica_engine::world::sector_at(h[0], h[2]) {
                for (i, rec) in ecstatica_engine::world::cell_records(w, ecstatica_engine::world::sector_index(c, r)) {
                    eprintln!("  cell {c},{r} rec {i} {:?} code {:?}", rec.0, ecstatica_engine::world::section_code(&rec).map(|c| g.assets.disc.name(ecstatica_formats::fant::NameKind::Code, c as i32)));
                }
            }
            continue;
        }
        if step == "world" {
            for i in g.world_order() {
                let t = g.things[i].as_ref().unwrap();
                eprintln!("  {i:3} {:10} m {:2} slot {:4} hp {}/{} pos {:.0},{:.0},{:.0} held {:?} screen {:?} drawn {}", t.name, t.mode, t.actor.slot, t.hp, t.full_hp, t.actor.pos[0], t.actor.pos[1], t.actor.pos[2], t.held_by, g.view.project(t.actor.pos).map(|p| (p[0] as i32, p[1] as i32)), g.thing_visible(i));
            }
            eprintln!("  stats {:?} menu {}", g.stats, g.menu_open());
            continue;
        }
        if let Some(c) = step.strip_prefix("click=") {
            let v: Vec<i32> = c.split('/').map(|x| x.parse().unwrap()).collect();
            g.pointer(v[0], v[1], 1);
            g.pointer(v[0], v[1], 0);
            continue;
        }
        if let Some(c) = step.strip_prefix("hover=") {
            let v: Vec<i32> = c.split('/').map(|x| x.parse().unwrap()).collect();
            g.pointer(v[0], v[1], 0);
            continue;
        }
        if let Some(e) = step.strip_prefix("enh=") {
            set_enh(&mut g, e, '+');
            g.render();
            continue;
        }
        if let Some(f) = step.strip_prefix("load=") {
            let data = std::fs::read(f).expect("save file");
            g.load_state(&data).expect("load_state");
            g.render();
            continue;
        }
        // rawsave=PATH / rawdiff=PATH: raw RGBA frame dump and comparison (diff statistics)
        if let Some(f) = step.strip_prefix("rawsave=") {
            let (w, h) = g.frame_size();
            let mut b = Vec::with_capacity(8 + w * h * 4);
            b.extend_from_slice(&(w as u32).to_le_bytes());
            b.extend_from_slice(&(h as u32).to_le_bytes());
            for &p in g.framebuffer() {
                b.extend_from_slice(&p.to_le_bytes());
            }
            std::fs::write(f, b).unwrap();
            continue;
        }
        if let Some(f) = step.strip_prefix("rawdiff=") {
            let r = std::fs::read(f).expect("reference");
            let (w, h) = g.frame_size();
            let rw = u32::from_le_bytes(r[0..4].try_into().unwrap()) as usize;
            let rh = u32::from_le_bytes(r[4..8].try_into().unwrap()) as usize;
            if (rw, rh) != (w, h) {
                eprintln!("rawdiff {f}: size {rw}x{rh} vs {w}x{h}");
                continue;
            }
            let (mut n, mut big, mut sum, mut mx) = (0usize, 0usize, 0u64, 0u32);
            for (k, &p) in g.framebuffer().iter().enumerate() {
                let q = u32::from_le_bytes(r[8 + 4 * k..12 + 4 * k].try_into().unwrap());
                if p != q {
                    let d = (0..3).map(|c| ((p >> (8 * c)) & 255).abs_diff((q >> (8 * c)) & 255)).max().unwrap();
                    n += 1;
                    sum += d as u64;
                    mx = mx.max(d);
                    if d > 16 {
                        big += 1;
                    }
                }
            }
            eprintln!("rawdiff {f}: {n} of {} px differ ({:.3}%), >16 levels: {big} ({:.4}%), mean |d| over differing {:.2}, max {mx}", w * h, 100.0 * n as f64 / (w * h) as f64, 100.0 * big as f64 / (w * h) as f64, sum as f64 / n.max(1) as f64);
            continue;
        }
        if let Some(c) = step.strip_prefix("cmp=") {
            compare(&mut g, c);
            continue;
        }
        if let Some(c) = step.strip_prefix("seq=") {
            sequence(&mut g, c);
            continue;
        }
        if let Some(c) = step.strip_prefix("animbench=") {
            anim_bench(&mut g, c.parse().unwrap_or(200));
            continue;
        }
        if let Some(c) = step.strip_prefix("bench=") {
            bench(&mut g, c.parse().unwrap_or(100));
            continue;
        }
        if step == "stress" {
            g.stress_all_things();
            continue;
        }
        if step == "skip" {
            g.skip_intro();
            continue;
        }
        // enh=ID/VALUE: set an enhancement (e.g. enh=15/1 camera-relative movement)
        if let Some(c) = step.strip_prefix("enh=") {
            let v: Vec<i32> = c.split('/').map(|x| x.parse().unwrap()).collect();
            g.set_enhancement(v[0] as u32, v.get(1).copied().unwrap_or(1));
            continue;
        }
        if let Some(l) = step.strip_prefix("lang=") {
            g.set_language(l);
            continue;
        }
        if let Some(c) = step.strip_prefix("cam=") {
            g.teleport_to_camera(c.parse().unwrap());
            g.tick(Input { keys: 0 }, 0);
            continue;
        }
        let parts: Vec<&str> = step.split(':').collect();
        let k = keys_of(parts[0]);
        let count: u32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
        for i in 0..count {
            // function keys only on the first frame (edge-triggered)
            let kk = if i == 0 { k } else { k & !(0xfff << 12) };
            let t = Instant::now();
            g.tick(
                Input { keys: kk },
                if frames.is_multiple_of(3) { 17 } else { 16 },
            );
            g.mix_audio(&mut audio, 44100);
            if std::env::var("TRACEACT").is_ok() {
                let h = g.hero_thing().unwrap();
                eprintln!("  t{} slot {} act {} rep {} mode {} forced {}", g.ticks(), h.actor.slot, g.action_name(), h.rep_idx, h.mode, h.forced);
            }
            if trace {
                let h = g.hero().pos;
                let w = g.assets.world();
                let c = ecstatica_engine::world::find_section(w, h[0], h[1], h[2])
                    .as_ref()
                    .and_then(ecstatica_engine::world::section_code);
                if c != last_code {
                    last_code = c;
                    eprintln!(
                        "  tick {} pos {:.0},{:.0},{:.0} cam {} code {:?}",
                        g.ticks(),
                        h[0],
                        h[1],
                        h[2],
                        g.cam,
                        c.map(|c| g.assets.disc.name(ecstatica_formats::fant::NameKind::Code, c as i32))
                    );
                }
            }
            busy += t.elapsed();
            frames += 1;
        }
        if parts.get(2) == Some(&"s") {
            let p = format!("re/work/engine-shots/{name}_{n}.png");
            let (fw, fh) = g.frame_size();
            std::fs::write(
                &p,
                ecstatica_engine::png::encode_rgba(fw, fh, g.framebuffer()),
            )
            .unwrap();
            if let Some(c) = g.view.project(g.hero().pos).filter(|_| fw == WIDTH) {
                // 4× crop around the hero's feet
                let (w, hh) = (80usize, 50usize);
                let x0 = (c[0] as i32 - 40).clamp(0, (WIDTH - w) as i32) as usize;
                let y0 = (c[1] as i32 - 38).clamp(0, (HEIGHT - hh) as i32) as usize;
                let mut z = vec![0u32; w * 4 * hh * 4];
                for y in 0..hh * 4 {
                    for x in 0..w * 4 {
                        z[y * w * 4 + x] = g.framebuffer()[(y0 + y / 4) * WIDTH + x0 + x / 4];
                    }
                }
                std::fs::write(
                    format!("re/work/engine-shots/{name}_{n}_zoom.png"),
                    ecstatica_engine::png::encode_rgba(w * 4, hh * 4, &z),
                )
                .unwrap();
            }
            let h = g.hero().pos;
            let vis = g.hero_visibility();
            eprintln!(
                "{p}: tick {} visible {}/{} cam {} screen {:?} pos {:.0},{:.0},{:.0} ang {:.0} act '{}' sounds {:?} things {} scenes {:?} subs {:?} tune {:?}",
                g.ticks(),
                vis.0,
                vis.1,
                g.cam,
                g.view.project(h).map(|p| (p[0] as i32, p[1] as i32)),
                h[0],
                h[1],
                h[2],
                g.hero().ang[1],
                g.action_name(),
                g.last_sounds,
                g.drawn_things().join(" "),
                g.playing_scenes(),
                g.overlay.lines.iter().map(|l| (l.row, l.text.clone())).collect::<Vec<_>>(),
                g.music.current
            );
            n += 1;
        }
    }
    eprintln!("scene starts: {:?}", g.scene_log_text());
    eprintln!("perf {:?}", g.perf);
    eprintln!(
        "{frames} frames, {:.3} ms/frame (tick+render+audio), ticks {}",
        busy.as_secs_f64() * 1000.0 / frames.max(1) as f64,
        g.ticks()
    );
}

fn set_enh(g: &mut Game, spec: &str, sep: char) {
    for kv in spec.split(sep).filter(|s| !s.is_empty()) {
        let mut it = kv.split(':');
        let (Some(id), Some(v)) = (it.next().and_then(|x| x.parse().ok()), it.next().and_then(|x| x.parse().ok())) else {
            eprintln!("enh: bad pair {kv}");
            continue;
        };
        g.set_enhancement(id, v);
    }
}

/// Enhancement presets of the comparison grid: (label, [(id, value)]).
fn presets() -> Vec<(&'static str, Vec<(u32, i32)>)> {
    let s4 = (1, 3);
    vec![
        ("ORIGINAL", vec![]),
        ("RENDERSCALE 4X", vec![s4]),
        ("4X + XBR BACKDROP", vec![s4, (9, 2)]),
        ("4X + SCALE2X BACKDROP", vec![s4, (9, 1)]),
        ("4X + BILINEAR BACKDROP", vec![s4, (9, 3)]),
        ("TRUE PERSPECTIVE", vec![s4, (2, 1)]),
        ("SMOOTH SHADING 1 DITHER", vec![s4, (3, 1)]),
        ("SMOOTH SHADING 2", vec![s4, (3, 2)]),
        ("REAL LIGHTING", vec![s4, (4, 1)]),
        ("SOFT BLEND 2", vec![s4, (5, 2)]),
        ("SHADOWS 1 BLOB", vec![s4, (6, 1)]),
        ("SHADOWS 2 CAST", vec![s4, (6, 2)]),
        ("AMBIENT OCCLUSION", vec![s4, (7, 1)]),
        ("MAX DETAIL", vec![s4, (8, 1)]),
        ("ALL ON", vec![s4, (2, 1), (3, 2), (4, 1), (5, 2), (6, 2), (7, 1), (8, 1), (9, 2)]),
    ]
}

fn apply_preset(g: &mut Game, p: &[(u32, i32)]) {
    for id in 1..=9 {
        g.set_enhancement(id, 0);
    }
    for &(id, v) in p {
        g.set_enhancement(id, v);
    }
    g.render();
}

/// Frame of the current settings at 4× (nearest-upscaled if smaller).
fn frame4(g: &Game) -> Vec<u32> {
    let (w, h) = g.frame_size();
    let s = 1280 / w;
    let mut out = vec![0u32; 1280 * 800];
    let f = g.framebuffer();
    for y in 0..800 {
        for x in 0..1280 {
            out[y * 1280 + x] = f[(y / s).min(h - 1) * w + (x / s).min(w - 1)];
        }
    }
    out
}

fn compare(g: &mut Game, spec: &str) {
    let mut it = spec.split('/');
    let name = it.next().unwrap_or("cmp").to_string();
    let xy: Vec<i32> = it.filter_map(|v| v.parse().ok()).collect();
    let saved: Vec<i32> = (1..=9).map(|id| g.enhancement(id)).collect();
    let (cx, cy) = if xy.len() == 2 {
        (xy[0], xy[1])
    } else {
        let pts: Vec<[f32; 3]> = g.hero().parts.iter().filter_map(|p| g.view.project(p.centre)).collect();
        if pts.is_empty() {
            (160, 100)
        } else {
            let n = pts.len() as f32;
            ((pts.iter().map(|p| p[0]).sum::<f32>() / n) as i32, (pts.iter().map(|p| p[1]).sum::<f32>() / n) as i32)
        }
    };
    // 160×100 original pixels → 640×400 crops
    let (cw, ch) = (640usize, 400usize);
    let x0 = ((cx - 80).clamp(0, 160) * 4) as usize;
    let y0 = ((cy - 50).clamp(0, 100) * 4) as usize;
    let pr = presets();
    let cols = 3;
    let rows = pr.len().div_ceil(cols);
    let lab = 28;
    let (gw, gh) = (cols * cw, rows * (ch + lab));
    let mut grid = vec![0xff20_2020u32; gw * gh];
    std::fs::create_dir_all("re/work/engine-shots/enh").unwrap();
    for (k, (label, p)) in pr.iter().enumerate() {
        apply_preset(g, p);
        let f = frame4(g);
        if k == 0 {
            std::fs::write(format!("re/work/engine-shots/enh/{name}_orig.png"), ecstatica_engine::png::encode_rgba(1280, 800, &f)).unwrap();
        }
        if *label == "ALL ON" {
            std::fs::write(format!("re/work/engine-shots/enh/{name}_all.png"), ecstatica_engine::png::encode_rgba(1280, 800, &f)).unwrap();
        }
        let (gx, gy) = ((k % cols) * cw, (k / cols) * (ch + lab));
        for y in 0..ch {
            for x in 0..cw {
                grid[(gy + lab + y) * gw + gx + x] = f[(y0 + y) * 1280 + x0 + x];
            }
        }
        // label: 3×5 debug font drawn at 1× into a 320-wide strip, scaled ×4
        let mut strip = vec![0u32; WIDTH * HEIGHT];
        ecstatica_engine::debug::text(&mut strip, 1, 1, label, 0xffff_ffff);
        for y in 0..lab {
            for x in 0..cw {
                let v = strip[(y / 4).min(HEIGHT - 1) * WIDTH + (x / 4).min(WIDTH - 1)];
                if v != 0 {
                    grid[(gy + y) * gw + gx + x] = v;
                }
            }
        }
    }
    for (id, v) in (1..=9).zip(saved) {
        g.set_enhancement(id, v);
    }
    g.render();
    let p = format!("re/work/engine-shots/enh/{name}_cmp.png");
    std::fs::write(&p, ecstatica_engine::png::encode_rgba(gw, gh, &grid)).unwrap();
    eprintln!("{p}: cam {} crop centre ({cx},{cy}) things {}", g.cam, g.drawn_things().join(" "));
}

fn bench(g: &mut Game, n: u32) {
    let t = Instant::now();
    for _ in 0..n {
        g.render();
    }
    let full = t.elapsed().as_secs_f64() * 1000.0 / n as f64;
    let t = Instant::now();
    for _ in 0..n {
        g.present_enhanced();
    }
    let pres = t.elapsed().as_secs_f64() * 1000.0 / n as f64;
    let (w, h) = g.frame_size();
    eprintln!(
        "bench {w}x{h} cam {} things {} parts {}: render {full:.3} ms, present_enhanced {pres:.3} ms (settings {:?})",
        g.cam,
        g.drawn_things().len(),
        g.enh.list.parts.len(),
        (1..=9).map(|id| g.enhancement(id)).collect::<Vec<_>>()
    );
}

/// Crop (400×400 output pixels) around original-resolution point `c` of the current frame.
fn crop(g: &Game, c: (i32, i32)) -> Vec<u32> {
    let (w, h) = g.frame_size();
    let s = w / WIDTH;
    let src = 400 / (4 / s.min(4)).max(1); // output pixels covered by the crop at this scale
    let half = (src / 2) as i32;
    let (cx, cy) = (c.0 * s as i32, c.1 * s as i32);
    let x0 = (cx - half).clamp(0, (w - src) as i32) as usize;
    let y0 = (cy - half).clamp(0, (h - src) as i32) as usize;
    let f = g.framebuffer();
    let k = 400 / src;
    let mut out = vec![0u32; 400 * 400];
    for y in 0..400 {
        for x in 0..400 {
            out[y * 400 + x] = f[(y0 + y / k) * w + x0 + x / k];
        }
    }
    out
}

fn hero_centre(g: &Game) -> (i32, i32) {
    let pts: Vec<[f32; 3]> = g.hero().parts.iter().filter_map(|p| g.view.project(p.centre)).collect();
    if pts.is_empty() {
        return (160, 100);
    }
    let n = pts.len() as f32;
    ((pts.iter().map(|p| p[0]).sum::<f32>() / n) as i32, (pts.iter().map(|p| p[1]).sum::<f32>() / n) as i32)
}

fn label(grid: &mut [u32], gw: usize, x0: usize, y0: usize, text: &str) {
    let mut strip = vec![0u32; WIDTH * HEIGHT];
    ecstatica_engine::debug::text(&mut strip, 1, 1, text, 0xffff_ffff);
    for y in 0..24 {
        for x in 0..400.min(gw - x0) {
            let v = strip[(y / 3).min(HEIGHT - 1) * WIDTH + (x / 3).min(WIDTH - 1)];
            if v != 0 {
                grid[(y0 + y) * gw + x0 + x] = v;
            }
        }
    }
}

/// `seq=NAME[/N/F/KEYS]`: contact sheet of presented sub-frames (see the file docs).
fn sequence(g: &mut Game, spec: &str) {
    let v: Vec<&str> = spec.split('/').collect();
    let name = v.first().copied().unwrap_or("seq");
    let n: usize = v.get(1).and_then(|x| x.parse().ok()).unwrap_or(6);
    let frames: f64 = v.get(2).and_then(|x| x.parse().ok()).unwrap_or(2.0);
    let keys = keys_of(v.get(3).copied().unwrap_or("u"));
    if g.enhancement(10) == 0 || g.enhancement(11) == 0 {
        eprintln!("seq: needs enh=10:1,11:1");
        return;
    }
    let rows = [("LOGIC RATE (ORIGINAL STEPPING)", 0), ("SMOOTH, LINEAR", 1), ("SMOOTH + SPLINE", 2)];
    let lab = 26;
    let (gw, gh) = (n * 400, rows.len() * (400 + lab));
    let mut grid = vec![0xff20_2020u32; gw * gh];
    let c = hero_centre(g);
    let step_ms = frames * 3.0 * 1000.0 / (3.0 * 18.2065) / n as f64;
    let mut carry = 0.0;
    for k in 0..n {
        carry += step_ms;
        let ms = carry.floor();
        carry -= ms;
        g.tick(Input { keys }, ms as u32);
        let a = g.anim_alpha();
        for (r, &(title, mode)) in rows.iter().enumerate() {
            match mode {
                0 => g.present_variant(1.0, false),
                1 => g.present_variant(a, false),
                _ => g.present_variant(a, true),
            }
            let img = crop(g, c);
            let (x0, y0) = (k * 400, r * (400 + lab));
            for y in 0..400 {
                grid[(y0 + lab + y) * gw + x0..(y0 + lab + y) * gw + x0 + 400].copy_from_slice(&img[y * 400..y * 400 + 400]);
            }
            let t = if k == 0 { format!("{title}  A={a:.2}") } else { format!("A={a:.2}") };
            label(&mut grid, gw, x0 + 4, y0, &t);
        }
    }
    std::fs::create_dir_all("re/work/engine-shots/anim").unwrap();
    let p = format!("re/work/engine-shots/anim/{name}.png");
    std::fs::write(&p, ecstatica_engine::png::encode_rgba(gw, gh, &grid)).unwrap();
    eprintln!("{p}: {n} sub-frames over {frames} logic frames, crop centre {c:?}, cam {}", g.cam);
}

/// `animbench=N`: cost of the display-rate presentation.
fn anim_bench(g: &mut Game, n: u32) {
    let t = Instant::now();
    for k in 0..n {
        g.anim_pose_at((k % 8) as f32 / 8.0);
    }
    let pose = t.elapsed().as_secs_f64() * 1000.0 / n as f64;
    let t = Instant::now();
    for k in 0..n {
        g.present_variant((k % 8) as f32 / 8.0, g.enhancement(11) > 0);
    }
    let frame = t.elapsed().as_secs_f64() * 1000.0 / n as f64;
    let t = Instant::now();
    for _ in 0..n {
        g.present_enhanced();
    }
    let draw = t.elapsed().as_secs_f64() * 1000.0 / n as f64;
    let parts: usize = g.enh.anim.poses.iter().map(|p| p.parts.len()).sum();
    let (w, h) = g.frame_size();
    eprintln!(
        "animbench {w}x{h}: {} things / {parts} parts: re-pose (interpolate + float solve) {pose:.4} ms, presented frame {frame:.3} ms, of which drawing {draw:.3} ms",
        g.enh.anim.poses.len()
    );
}
