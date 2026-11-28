//! Milestone 4: the sixth reverse-engineering pass and the two real saved games of the DOS game
//! (`re/work/saves/`, docs/re/10 rev 6). Skipped when the ISO or the saves are absent.
//!
//! Real-save results (asserted below):
//! * every world thing's flags, mode, position, angles, slot, hit points, timers, hand state,
//!   repertoire, scene, holder and running action equal the world dump;
//! * the first frame rendered after loading equals the frame on screen at save time:
//!   `s0` 0 of 64000 pixels differ; `s1` 663 differ = the 62×10 subtitle box "Take that!"
//!   (620 px — Load clears subtitles) + 43 px in the hero's right upper arm (the limb root of part
//!   8 is solved with yaw 0x500 where the original used 0x600 from identical inputs — open RE
//!   question; every other part of every thing matches the memory image exactly);
//! * re-saving the loaded game reproduces the original file byte for byte except the third word
//!   of each DEF_COLOUR event (pointer junk the original copies from the part record) and, for
//!   `s1`, the thumbnail samples inside the cleared subtitle box.
use ecstatica_engine::thing::mode;
use ecstatica_engine::{key, Game, Input, MenuPage, MoveMode};

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn iso() -> Option<Vec<u8>> {
    std::fs::read(root().join("game/ecstatica.iso")).ok()
}

fn save(name: &str) -> Option<Vec<u8>> {
    std::fs::read(root().join("re/work/saves").join(name)).ok()
}

/// One thing line of a `*_world.txt` dump (livemem.py format).
#[derive(Debug, Default)]
struct DumpThing {
    hero: bool,
    id: usize,
    flags: u16,
    mode: i32,
    pos: [i32; 3],
    ang: [i32; 3],
    slot: i32,
    ai: u32,
    dur: u32,
    t: u32,
    hp: i32,
    max_hp: i32,
    e2: i32,
    e4: i32,
    ea: i32,
    holder: u32,
    rep: i32,
    scene: i32,
}

fn parse_dump(text: &str) -> (usize, Vec<DumpThing>) {
    let mut view = 0;
    let mut out = Vec::new();
    for line in text.lines() {
        let clean: String = line.chars().map(|c| if "(),'[]".contains(c) { ' ' } else { c }).collect();
        let w: Vec<&str> = clean.split_whitespace().collect();
        let after = |k: &str| w.iter().position(|&x| x == k).and_then(|p| w.get(p + 1)).copied().unwrap_or("0");
        let num = |s: &str| -> i64 {
            if let Some(h) = s.strip_prefix("0x") {
                i64::from_str_radix(h, 16).unwrap_or(0)
            } else {
                s.parse().unwrap_or(0)
            }
        };
        if w.first() == Some(&"hero") {
            view = num(after("view")) as usize;
            continue;
        }
        let Some(p) = w.iter().position(|&x| x == "id") else { continue };
        let at = |k: &str, n: usize| -> i64 {
            w.iter().position(|&x| x == k).and_then(|p| w.get(p + 1 + n)).map_or(0, |s| num(s))
        };
        let hp: Vec<&str> = after("hp").split('/').collect();
        out.push(DumpThing {
            hero: p > 0 && w[0] == "H",
            id: num(after("id")) as usize,
            flags: u16::from_str_radix(after("flags"), 16).unwrap_or(0),
            mode: num(after("mode")) as i32,
            pos: [at("pos", 0) as i32, at("pos", 1) as i32, at("pos", 2) as i32],
            ang: [at("ang", 0) as i32, at("ang", 1) as i32, at("ang", 2) as i32],
            slot: num(after("slot")) as i32,
            ai: u32::from_str_radix(after("ai"), 16).unwrap_or(0),
            dur: num(after("dur")) as u32,
            t: num(after("t")) as u32,
            hp: hp[0].parse().unwrap_or(0),
            max_hp: hp.get(1).and_then(|s| s.parse().ok()).unwrap_or(0),
            e2: num(after("e2")) as i32,
            e4: num(after("e4")) as i32,
            ea: num(after("ea")) as i32,
            holder: u32::from_str_radix(after("holder"), 16).unwrap_or(0),
            rep: num(after("rep")) as i32,
            scene: num(after("scene")) as i32,
        });
    }
    (view, out)
}

/// Compare the loaded game with the world dump.
fn check_state(g: &Game, dump: &[DumpThing], view: usize) {
    assert_eq!(g.cam, view, "view");
    let ids: Vec<usize> = dump.iter().map(|d| d.id).collect();
    assert_eq!(g.world_order(), ids, "world list (order as dumped)");
    for d in dump {
        let t = g.things[d.id].as_ref().unwrap_or_else(|| panic!("thing {} missing", d.id));
        let n = &t.name;
        assert_eq!(d.hero, d.id == g.hero_idx, "{n}: hero");
        assert_eq!(t.flags, d.flags, "{n}: flags");
        assert_eq!(t.mode, d.mode, "{n}: mode");
        assert_eq!(t.actor.pos.map(|v| v as i32), d.pos, "{n}: position");
        let ang = t.actor.ang.map(|v| (v.round() as i64 & 0xffff) as i32);
        assert_eq!(ang, d.ang, "{n}: angles");
        assert_eq!(t.actor.slot, d.slot, "{n}: slot");
        assert_eq!((t.hp, t.full_hp), (d.hp, d.max_hp), "{n}: hit points");
        assert_eq!(t.timer, d.e2, "{n}: timer +0xe2");
        assert_eq!(t.aggression, d.e4, "{n}: aggression +0xe4");
        assert_eq!(t.hand_state, d.ea, "{n}: hand state +0xea");
        assert_eq!(t.rep_idx, d.rep, "{n}: repertoire");
        assert_eq!(t.scene.map_or(-1, |s| s as i32), d.scene, "{n}: scene");
        assert_eq!(t.held_by.is_some(), d.holder != 0, "{n}: held");
        match (&t.actor.run.action, d.ai) {
            (None, 0) => {}
            (Some(a), ai) if ai != 0 => {
                assert_eq!(a.duration, d.dur, "{n}: action duration");
                assert_eq!(t.actor.run.t, d.t, "{n}: action t");
            }
            (a, ai) => panic!("{n}: running action {:?} vs ai {ai:x}", a.as_ref().map(|a| a.name.clone())),
        }
    }
}

fn frame_diff(a: &[u8], b: &[u8], skip: Option<(usize, usize, usize, usize)>) -> (usize, usize) {
    let mut inside = 0;
    let mut outside = 0;
    for k in 0..64000 {
        if a[k] != b[k] {
            let (x, y) = (k % 320, k / 320);
            match skip {
                Some((l, t, r, bt)) if (l..r).contains(&x) && (t..bt).contains(&y) => inside += 1,
                _ => outside += 1,
            }
        }
    }
    (outside, inside)
}

/// The 62×10 subtitle box on screen in s1 ("Take that!", rows 180–189, x 129–190).
const S1_SUBTITLE: (usize, usize, usize, usize) = (129, 180, 191, 190);

/// Re-save the loaded game and compare with the original file: (differing DEF_COLOUR c words,
/// differing thumbnail bytes, any other differing bytes).
fn resave_diff(g: &Game, orig: &[u8]) -> (usize, Vec<(usize, usize)>, usize) {
    let desc = ecstatica_engine::save::header(orig).unwrap().0;
    let mine = g.save_state_named(&desc);
    let mine = &mine[..ecstatica_engine::save::original_len(&mine)];
    assert_eq!(mine.len(), orig.len(), "re-saved length");
    let thumb_px: Vec<(usize, usize)> = (0..4000).filter(|&k| mine[28 + k] != orig[28 + k]).map(|k| (4 * (k / 50), 4 * (k % 50))).collect();
    // walk the actor dump: 10-byte big-endian events from byte 4028
    let mut o = 28 + 4000;
    let mut def_colour = 0;
    let mut other = 0;
    loop {
        let ev = &orig[o..o + 10];
        if ev.iter().all(|&b| b == 0) {
            break;
        }
        let t = i16::from_be_bytes([ev[0], ev[1]]);
        for k in 0..10 {
            if mine[o + k] != orig[o + k] {
                if t == 60 && k >= 8 {
                    def_colour += 1;
                } else {
                    other += 1;
                }
            }
        }
        o += 10;
    }
    other += (o..orig.len()).filter(|&k| mine[k] != orig[k]).count();
    (def_colour, thumb_px, other)
}

#[test]
fn real_dos_saves_load_exactly() {
    let (Some(iso), Some(s0), Some(s1)) = (iso(), save("s0_control_start_0000.ECS"), save("s1_sword_0001.ECS")) else {
        return;
    };
    let mut g = Game::new_instant(iso).unwrap();
    for (data, world, frame, desc, subtitle) in [
        (&s0, "s0_world.txt", "s0_frame_at_save.raw", "CONTROL START", None),
        (&s1, "s1_world.txt", "s1_frame_at_save.raw", "SWORD FORGESWORD FORGE", Some(S1_SUBTITLE)),
    ] {
        let rng = g.rng_state();
        g.load_state(data).expect("real saved game loads");
        assert_eq!(g.rng_state(), rng, "Load does not reseed rand");
        let (view, dump) = parse_dump(&String::from_utf8_lossy(&save(world).unwrap()));
        check_state(&g, &dump, view);
        // header: description and thumbnail = pixel (4x, 4y) of the frame at save time
        let saved = save(frame).unwrap();
        let (d, thumb) = ecstatica_engine::save::header(data).unwrap();
        assert_eq!(d, desc);
        let thumb_diff = (0..4000).filter(|&k| thumb[k] != saved[4 * (k % 50) * 320 + 4 * (k / 50)]).count();
        assert_eq!(thumb_diff, if subtitle.is_some() { 1 } else { 0 }, "{desc}: thumbnail vs frame");
        // the first rendered frame after loading
        let (outside, inside) = frame_diff(&g.fb.colour, &saved, subtitle);
        match subtitle {
            None => assert_eq!(outside, 0, "{desc}: frame after loading"),
            Some(b) => {
                assert_eq!(inside, (b.2 - b.0) * (b.3 - b.1), "{desc}: the cleared subtitle box");
                assert_eq!(outside, 43, "{desc}: residual outside the subtitle box (hero part 8 limb yaw)");
            }
        }
        // re-saving reproduces the file
        let (def_colour, thumb_px, other) = resave_diff(&g, data);
        assert!(def_colour > 0 && other == 0, "{desc}: re-save differs beyond DEF_COLOUR c ({other} bytes)");
        match subtitle {
            None => assert!(thumb_px.is_empty()),
            // the cleared subtitle box, and (176,192) where the original's own thumbnail already
            // differs from its frame (docs/re/10 rev 6, unexplained)
            // plus the samples in the hero-arm residual (x 176–194, y 109–141)
            Some((l, t, r, b)) => assert!(
                thumb_px.iter().all(|&(x, y)| ((l..r).contains(&x) && (t..b).contains(&y))
                    || (x, y) == (176, 192)
                    || ((176..195).contains(&x) && (109..142).contains(&y))),
                "{thumb_px:?}"
            ),
        }
        // the first frames: the view load swaps out what is not visible, nothing breaks
        for _ in 0..30 {
            g.tick(Input { keys: 0 }, 17);
        }
    }
    // s1: the sword stays in the hero's right hand
    assert_eq!(g.things[22].as_ref().unwrap().held_by, Some((0, 0)));
}

#[test]
fn pick_up_follow_on_is_interruptible() {
    let (Some(iso), Some(s1)) = (iso(), save("s1_sword_0001.ECS")) else { return };
    let mut g = Game::new_instant(iso).unwrap();
    g.load_state(&s1).unwrap();
    let held = |g: &Game| g.things[22].as_ref().unwrap().held_by.is_some();
    let hold = |g: &mut Game, keys: u32, want: bool| {
        for _ in 0..400 {
            if held(g) == want {
                return;
            }
            g.tick(Input { keys }, 17);
        }
        panic!("sword held = {want} not reached");
    };
    // hand full: KP3 = put down (slot 45)
    hold(&mut g, key::KP3, false);
    for _ in 0..60 {
        g.tick(Input { keys: 0 }, 17);
    }
    // pickuplow r, KP3 released at the grab: the follow-on putdownlow r runs without the
    // must-finish bit and the idle replaces it before its drop cue
    hold(&mut g, key::KP3, true);
    assert_eq!(g.action_name(), "pickuplow r");
    for _ in 0..250 {
        g.tick(Input { keys: 0 }, 17);
    }
    assert!(held(&g), "released KP3: the hero keeps the sword");
    assert_eq!(g.hero_thing().unwrap().actor.slot, 1000);
    // drop it, pick it up again holding KP3: the put-down plays and drops it
    hold(&mut g, key::KP3, false);
    for _ in 0..60 {
        g.tick(Input { keys: 0 }, 17);
    }
    hold(&mut g, key::KP3, true);
    let mut saw_putdown = false;
    for _ in 0..200 {
        g.tick(Input { keys: key::KP3 }, 17);
        if g.action_name() == "putdownlow r" {
            saw_putdown = true;
            assert!(!g.hero_thing().unwrap().forced, "the follow-on runs with its own flags (no 0x40)");
        }
        if !held(&g) {
            break;
        }
    }
    assert!(saw_putdown && !held(&g), "KP3 held: the put-down drops the sword");
}

#[test]
fn rampant_knight_dies_by_its_own_cue() {
    let Some(iso) = iso() else { return };
    let mut g = Game::new_instant(iso).unwrap();
    let s = g.scene_by_name("x_ramp").unwrap();
    g.start_scene(s, ecstatica_engine::scene::Start::Repeat);
    for _ in 0..10 {
        g.tick(Input { keys: 0 }, 17);
    }
    let k = 400;
    let kp = g.things[k].as_ref().unwrap().actor.pos;
    assert_eq!(g.things[k].as_ref().unwrap().full_hp, 0, "rampantstart: SetFullHitPoints 0");
    g.place_hero(106, [kp[0] + 600.0, kp[1], kp[2]], 49152.0, None, 0);
    let mut fought = false;
    for _ in 0..3000 {
        g.tick(Input { keys: 0 }, 17);
        let t = g.things[k].as_ref().unwrap();
        fought |= t.mode == mode::FIGHT;
        if t.mode == mode::DEAD {
            break;
        }
        assert!(t.mode != mode::DYING, "max hp 0 does not kill");
    }
    let t = g.things[k].as_ref().unwrap();
    assert!(fought, "the knight fights (dist < 900)");
    assert_eq!(t.mode, mode::DEAD, "rampant_stand's INTERACT 4 endrampant = MakeDead");
    assert_eq!(t.hp, 100, "hit points untouched");
    assert!(t.dead_bit);
}

#[test]
fn force_action_waits_while_blocked() {
    let Some(iso) = iso() else { return };
    let mut g = Game::new_instant(iso).unwrap();
    for _ in 0..10 {
        g.tick(Input { keys: 0 }, 17);
    }
    let a = g.hero_thing().unwrap().rep_action(18);
    {
        let h = g.hero_thing_mut().unwrap();
        h.hp = 0;
        h.pending_action = Some(a);
    }
    for _ in 0..30 {
        g.tick(Input { keys: 0 }, 17);
    }
    assert_eq!(g.hero_thing().unwrap().pending_action, Some(a), "hp 0: kept pending, retried every frame");
    g.hero_thing_mut().unwrap().hp = 10;
    for _ in 0..4 {
        g.tick(Input { keys: 0 }, 17);
    }
    let h = g.hero_thing().unwrap();
    assert_eq!(h.pending_action, None, "started once hp > 0");
    assert!(h.forced && h.actor.slot == -1);
    assert!(h.actor.run.t > 0, "advanced by dt in the frame it started");
}

#[test]
fn rand_is_never_reseeded_and_runs_are_deterministic() {
    let Some(iso) = iso() else { return };
    let mut a = Game::new(iso.clone()).unwrap();
    let mut b = Game::new(iso).unwrap();
    assert_eq!(a.rng_state(), b.rng_state());
    for i in 0..600u32 {
        let k = if i == 130 { key::SPACE } else if i > 300 { key::UP | if i % 90 < 30 { key::LEFT } else { 0 } } else { 0 };
        a.tick(Input { keys: k }, 16 + i % 3);
        b.tick(Input { keys: k }, 16 + i % 3);
    }
    assert_eq!(a.state_hash(), b.state_hash());
    assert_eq!(a.rng_state(), b.rng_state());
    assert_ne!(a.rng_state(), 1, "the intro and play draw from rand");
    let r = a.rng_state();
    a.start_new_game(false);
    assert_eq!(a.rng_state(), r, "New Game does not reseed rand");
}

#[test]
fn liddlegirl_after_a_space_skip() {
    let Some(iso) = iso() else { return };
    let mut g = Game::new(iso).unwrap();
    for _ in 0..100 {
        g.tick(Input { keys: 0 }, 17);
    }
    g.tick(Input { keys: key::SPACE }, 17);
    for _ in 0..400 {
        g.tick(Input { keys: 0 }, 17);
        if g.hero_has_control() {
            break;
        }
    }
    assert!(g.hero_has_control());
    assert_eq!(g.cam, 45);
    assert!(g.things[24].as_ref().unwrap().in_world(), "section code `intro` loads liddlegirl");
    // her scene `intro` walks her to where the real save s0 has her (world dump, mode 3)
    for _ in 0..800 {
        g.tick(Input { keys: 0 }, 17);
        if g.things[24].as_ref().unwrap().scene.is_none() {
            break;
        }
    }
    g.tick(Input { keys: 0 }, 17);
    let girl = g.things[24].as_ref().unwrap();
    assert_eq!(girl.actor.pos.map(|v| v as i32), [5648, 0, -6680]);
    assert_eq!(girl.flags & !0x0400, 0x1349);
    // idle (timer 0) → wander at the first decision, as in the dump (mode 3)
    for _ in 0..60 {
        g.tick(Input { keys: 0 }, 17);
    }
    let girl = g.things[24].as_ref().unwrap();
    assert_eq!((girl.flags, girl.mode), (0x1749, mode::WANDER));
    assert_eq!(girl.actor.pos.map(|v| v as i32), [5648, 0, -6680], "no wanderer flag: she stays");
    // the idle / wander timer +0xe2 drops by dt = 3 only on decision frames (docs/re/09 rev 6)
    let mut prev = (girl.timer, girl.decide, girl.mode);
    let mut changes = 0;
    for _ in 0..600 {
        g.tick(Input { keys: 0 }, 17);
        let t = g.things[24].as_ref().unwrap();
        let now = (t.timer, t.decide, t.mode);
        if now.0 != prev.0 && now.2 == prev.2 {
            assert_eq!(prev.0 - now.0, 3, "timer step");
            assert!(prev.1 < 3, "timer changed on a frame without a decision ({prev:?} → {now:?})");
            changes += 1;
        }
        prev = now;
    }
    assert!(changes > 10);
}

#[test]
fn display_list_and_overlays() {
    let (Some(iso), Some(s0)) = (iso(), save("s0_control_start_0000.ECS")) else { return };
    let mut g = Game::new_instant(iso).unwrap();
    g.load_state(&s0).unwrap();
    // statics (no running action) first, then the drawn things, world-list order
    assert_eq!(g.draw_order(), vec![24, 2, 3, 0]);
    // a thing with flag 8 cleared and an action running is not drawn; no frustum test otherwise
    {
        let h = g.hero_thing_mut().unwrap();
        h.flags &= !ecstatica_engine::thing::tflag::DRAWN;
    }
    assert!(!g.draw_order().contains(&0));
    g.hero_thing_mut().unwrap().flags |= ecstatica_engine::thing::tflag::DRAWN;
    // PutGraphic overlays vanish when the menu closes
    let gr = ecstatica_engine::text::Graphic { name: "x".into(), x: 160, y: 100, w: 2, h: 2, pixels: vec![1; 4] };
    g.overlay.put_graphic(gr);
    g.tick(Input { keys: key::ESCAPE }, 17);
    g.tick(Input { keys: 0 }, 17);
    assert_eq!(g.menu_page(), Some(MenuPage::Main));
    g.tick(Input { keys: key::ESCAPE }, 17);
    g.tick(Input { keys: 0 }, 17);
    assert!(!g.menu_open());
    assert!(g.overlay.graphics.is_empty(), "closing a requester rebuilds the background page");
}

#[test]
fn shell_api() {
    let Some(iso) = iso() else { return };
    let mut g = Game::new_instant(iso).unwrap();
    assert!(!g.key_chords(), "chords are opt-in");
    assert_eq!(g.menu_page(), None);
    assert!(!g.text_field_active());
    // movement mode follows the F-key groups (codes Key_F1_4 / Key_F5_8 / Key_F9_12)
    assert_eq!(g.movement_mode(), MoveMode::Run);
    for (f, want) in [(key::F1, MoveMode::Sneak), (key::F1 << 4, MoveMode::Walk), (key::F1 << 8, MoveMode::Run)] {
        g.tick(Input { keys: f }, 17);
        g.tick(Input { keys: 0 }, 17);
        assert_eq!(g.movement_mode(), want);
    }
    assert!(g.subtitles().iter().all(|s| !s.is_empty()));
    // save requester: typing goes to the selected slot; refresh_slots re-reads the store
    g.tick(Input { keys: key::ESCAPE }, 17);
    g.tick(Input { keys: 0 }, 17);
    g.pointer(160, 79, 1);
    g.pointer(160, 79, 0);
    assert_eq!(g.menu_page(), Some(MenuPage::Save));
    assert!(g.text_field_active());
    g.set_save_store(Box::new(ecstatica_engine::MemoryStore::default()));
    let data = g.save_state_named("IMPORTED");
    let mut store = ecstatica_engine::MemoryStore::default();
    ecstatica_engine::SaveStore::store(&mut store, 4, data).unwrap();
    g.set_save_store(Box::new(store));
    g.refresh_slots();
    g.render();
    // slot 4's line now reads IMPORTED (text at x 131, row 88): some 0xd8 text pixels there
    let row = (88..96).flat_map(|y| (131..200).map(move |x| (x, y)));
    assert!(row.into_iter().any(|(x, y)| g.fb.colour[y * 320 + x] == 0xd8));
}

#[test]
fn move_thing_probes_in_the_angledist_convention() {
    use ecstatica_engine::world::{self, Ground, Mover};
    let Some(iso) = iso() else { return };
    let g = Game::new_instant(iso).unwrap();
    let gr = Ground { w: g.assets.world(), heights: &[], blocks: &[] };
    let m = Mover { thing: 7, is_hero: false, flag2: false };
    let mut tested = 0;
    // places near the start of play: a floor point with a wall or step 200 units away in
    // direction a (0 = +x, 0x4000 = +z) but free floor 60 units that way
    'search: for gx in 0..40 {
        for gz in 0..40 {
            let p = [13000.0 + 100.0 * gx as f32, 0.0, -8000.0 + 100.0 * gz as f32];
            let (fy, _) = gr.floor_y_for(p[0], 0.0, p[2], Some(&m));
            if fy.abs() > 1.0 {
                continue;
            }
            for k in 0..256 {
                let a = (k * 256) as f32;
                let (s, c) = ecstatica_engine::math::sin_cos16f(a);
                let at = |d: f32| gr.floor_y_for(p[0] + c * d, 0.0, p[2] + s * d, Some(&m)).0;
                if (at(200.0) - fy).abs() <= 256.0 || (at(60.0) - fy).abs() > 1.0 || (at(30.0) - fy).abs() > 1.0 {
                    continue;
                }
                let mut bump = 0;
                let mut rolls = 0;
                let r = world::move_thing(&gr, &m, [p[0], fy, p[2]], [c * 60.0, 0.0, s * 60.0], 200.0, &[], &mut bump, &mut || {
                    rolls += 1;
                    42
                });
                let along = (r.pos[0] - p[0]) * c + (r.pos[2] - p[2]) * s;
                assert!(along < 1.0, "walked into the wall ahead at {p:?} angle {a}: moved {along} along it");
                assert!(rolls >= 1 && bump == 42, "a blocker straight ahead sets bumped = rand(100)");
                tested += 1;
                if tested >= 20 {
                    break 'search;
                }
                break;
            }
        }
    }
    assert!(tested >= 5, "found {tested} wall situations");
}
