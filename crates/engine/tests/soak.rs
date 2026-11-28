//! Play-through robustness: boot the real way, skip the intro, then play scripted and randomised
//! input for a long time — walking, turning, attacking, picking up, mode keys, teleporting across
//! the views, fighting whatever comes close, starting a new game after a death, saving and
//! loading — and assert no panic, no VM budget / depth overrun and bounded world / scene counts.
//!
//! Milestone 4: attacks use the keypad bits (the chord fallbacks are off by default); the run is
//! deterministic (Watcom rand from state 1, GameFrames with dt = 3) and chasers must not stall.
//!
//! `SOAK_TICKS=60000 cargo test -p ecstatica-engine --release --test soak -- --nocapture`
//! (default 40000 game ticks ≈ 12 min of game time; skipped without the ISO).
//! `SOAK_ENHANCE=15=1,16=1` runs it with enhancement settings (id=value) on; the report then lists
//! the stalled chase frames per creature (and how many had MoveThing's "stuck" flag).
use ecstatica_engine::thing::mode;
use ecstatica_engine::{key, Game, Input};
use std::collections::{BTreeMap, BTreeSet};

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    fn below(&mut self, n: u32) -> u32 {
        self.next() % n.max(1)
    }
}

/// The nearest live enemy within `range` that targets the hero: (angle difference, distance).
fn nearest_enemy(g: &Game, range: f32) -> Option<(f32, f32)> {
    let h = g.hero_thing()?;
    let hp = h.actor.pos;
    g.world_order()
        .into_iter()
        .filter(|&i| i != g.hero_idx)
        .filter_map(|i| g.things[i].as_ref())
        .filter(|t| t.rep_action(34) >= 0 && matches!(t.mode, mode::FIGHT | mode::CHASE | mode::APPROACH) && t.held_by.is_none())
        .map(|t| {
            let (dx, dz) = (t.actor.pos[0] - hp[0], t.actor.pos[2] - hp[2]);
            let ang = ecstatica_engine::math::atan2_16(dx, dz);
            (ecstatica_engine::math::wrap16(h.actor.ang[1] - ang), (dx * dx + dz * dz).sqrt())
        })
        .filter(|&(_, d)| d < range)
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

#[test]
fn soak() {
    let Ok(iso) = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../game/ecstatica.iso")) else {
        return;
    };
    let total: u32 = std::env::var("SOAK_TICKS").ok().and_then(|s| s.parse().ok()).unwrap_or(40_000);
    let t_start = std::time::Instant::now();
    let mut g = Game::new(iso).expect("boot");
    // SOAK_ENHANCE="15=1,16=1": run with enhancement settings (id=value) switched on
    if let Ok(e) = std::env::var("SOAK_ENHANCE") {
        for kv in e.split(',').filter(|s| !s.is_empty()) {
            let mut it = kv.split('=');
            let id: u32 = it.next().and_then(|s| s.trim().parse().ok()).expect("SOAK_ENHANCE id");
            let v: i32 = it.next().and_then(|s| s.trim().parse().ok()).unwrap_or(1);
            g.set_enhancement(id, v);
        }
        println!("enhancements: {:?}", g.enhance);
    }
    let mut rng = Rng(0x5eed_1234);
    // the intro, then SPACE skips to scene `start`
    for _ in 0..120 {
        g.tick(Input { keys: 0 }, 17);
    }
    g.tick(Input { keys: key::ACTION1 }, 17);
    for _ in 0..300 {
        g.tick(Input { keys: 0 }, 17);
        if g.hero_has_control() {
            break;
        }
    }
    assert!(g.hero_has_control(), "control after skipping the intro");
    let mut cams = BTreeSet::new();
    let mut max_world = 0;
    let mut max_scenes = 0;
    let mut menus = 0;
    let mut new_games = 0;
    let mut saves = 0;
    let mut fights = 0u64;
    let mut attack = key::KP9;
    let mut seg_keys = 0u32;
    let mut seg_left = 0u32;
    let mut stuck = 0u32;
    let mut last_pos = [0.0f32; 3];
    let mut frames = 0u64;
    let mut max_tick_us = 0u128;
    let mut last_codes: BTreeMap<u32, u32> = BTreeMap::new();
    // chasers (modes 1/10) walking forward: frames, and frames in which they did not move
    let mut chase_pos: BTreeMap<usize, [f32; 3]> = BTreeMap::new();
    let (mut chase_frames, mut chase_stalled) = (0u64, 0u64);
    let mut chase_stall_run: BTreeMap<usize, u32> = BTreeMap::new();
    let mut chase_long_stalls = 0u64;
    // stalled chase frames by thing name: (stalled, of which MoveThing's "stuck" flag was set)
    let mut stall_by_name: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    let mut last_frame_no = 0u64;
    while g.ticks() < total as u64 {
        frames += 1;
        if frames > total as u64 * 4 {
            panic!("the game stopped advancing (ticks {})", g.ticks());
        }
        // the menu: after a death (or ForceEscapeKey) start a new game with the other sex
        if g.menu_open() {
            menus += 1;
            if g.front_is_title() {
                g.pointer(160, 100, 1);
                g.pointer(160, 100, 0);
            }
            let female = new_games % 2 == 0;
            let y = if female { 64 } else { 49 };
            g.pointer(160, y, 1);
            g.pointer(160, y, 0);
            new_games += 1;
            for _ in 0..40 {
                g.tick(Input { keys: 0 }, 17);
            }
            g.tick(Input { keys: key::ACTION1 }, 17);
            continue;
        }
        let t = g.ticks();
        // teleport across the views now and then (and when stuck)
        if t % 1500 < 2 && t > 0 || stuck > 400 {
            stuck = 0;
            for _ in 0..20 {
                let c = 1 + rng.below(254) as usize;
                let before = g.cam;
                g.teleport_to_camera(c);
                if g.cam != before {
                    break;
                }
            }
        }
        // save / load in place now and then
        if t % 5000 == 2500 {
            let d = g.save_state();
            g.load_state(&d).expect("reload own save");
            saves += 1;
        }
        // input: fight what is near, otherwise a random segment
        let keys = if let Some((dturn, d)) = nearest_enemy(&g, 900.0) {
            fights += 1;
            if dturn.abs() > 3000.0 {
                if dturn > 0.0 { key::LEFT } else { key::RIGHT }
            } else if d > 330.0 {
                key::UP
            } else {
                // one attack held for a while (a different request each frame would keep
                // replacing the swing before its strike key)
                if fights % 60 == 1 {
                    attack = match rng.below(4) {
                        0 => key::KP7,
                        1 => key::KP5,
                        2 => key::KP7,
                        _ => key::KP9,
                    };
                }
                attack
            }
        } else {
            if seg_left == 0 {
                seg_left = 20 + rng.below(180);
                seg_keys = match rng.below(20) {
                    0..=6 => key::UP,
                    7..=8 => key::UP | key::LEFT,
                    9..=10 => key::UP | key::RIGHT,
                    11 => key::LEFT,
                    12 => key::RIGHT,
                    13 => key::DOWN,
                    14 => key::KP3,
                    15 => key::KP1,
                    16 => key::ACTION1 | key::RIGHT,
                    17 => key::F1 << (rng.below(12)),
                    18 => key::ACTION1,
                    _ => 0,
                };
            }
            seg_left -= 1;
            seg_keys
        };
        let t0 = std::time::Instant::now();
        g.tick(Input { keys }, 16 + (frames % 3) as u32);
        max_tick_us = max_tick_us.max(t0.elapsed().as_micros());
        // bookkeeping
        cams.insert(g.cam);
        let w = g.world_order().len();
        max_world = max_world.max(w);
        let sc = g.playing_scenes().len();
        max_scenes = max_scenes.max(sc);
        assert!(w < 300, "world list grew to {w}");
        assert!(sc < 64, "{sc} scenes playing");
        let p = g.hero().pos;
        if (p[0] - last_pos[0]).abs() + (p[2] - last_pos[2]).abs() < 1.0 && keys & key::UP != 0 {
            stuck += 1;
        } else {
            stuck = 0;
        }
        last_pos = p;
        // sample once per GameFrame (one every 3 game ticks)
        let frame_no = g.ticks() / 3;
        let new_frame = frame_no != last_frame_no;
        last_frame_no = frame_no;
        let world = if new_frame { g.world_order() } else { Vec::new() };
        for &i in &world {
            let Some(t) = g.things[i].as_ref() else { continue };
            let chasing = matches!(t.mode, mode::CHASE | mode::APPROACH) && t.actor.slot == 1 && t.scene.is_none();
            let now = t.actor.pos;
            if chasing {
                if let Some(prev) = chase_pos.get(&i) {
                    chase_frames += 1;
                    let run = chase_stall_run.entry(i).or_default();
                    if (now[0] - prev[0]).abs() + (now[2] - prev[2]).abs() < 0.5 {
                        chase_stalled += 1;
                        let e = stall_by_name.entry(t.name.clone()).or_default();
                        e.0 += 1;
                        e.1 += (t.flags & 4 != 0) as u64;
                        *run += 1;
                        if *run == 40 {
                            let hp = g.hero().pos;
                            println!("stall: {} at {:?} mode {} slot {} bump {} stuck {} hero {:?} cam {} act {:?}", t.name, now, t.mode, t.actor.slot, t.bump, t.flags & 4, hp, g.cam, t.actor.run.action.as_ref().map(|a| a.name.clone()));
                            chase_long_stalls += 1;
                        }
                    } else {
                        *run = 0;
                    }
                }
                chase_pos.insert(i, now);
            } else {
                chase_pos.remove(&i);
                chase_stall_run.remove(&i);
            }
        }
        *last_codes.entry((g.vm.codes_run / 100_000) as u32).or_default() += 1;
    }
    let vm = &g.vm;
    println!("== soak: {} game ticks in {:.1} s ({frames} frames, max tick {max_tick_us} µs)", g.ticks(), t_start.elapsed().as_secs_f64());
    println!("views visited {}: {:?}", cams.len(), cams);
    println!("max world things {max_world}, max playing scenes {max_scenes}, menus {menus}, new games {new_games}, save/load cycles {saves}, fight frames {fights}");
    println!("combat {:?}", g.stats);
    println!("chasers walking forward: {chase_frames} frames, {chase_stalled} without movement, {chase_long_stalls} stalls of 40+ frames (≈ 2.2 s)");
    println!("stalled chase frames by thing (stalled, with the stuck flag): {stall_by_name:?}");
    println!("enemies encountered (frames within 8000): {:?}", g.encountered);
    println!(
        "VM: codes run {}, bad tokens {}, stray conditions {}, missing codes {}, depth exceeded {}, budget exceeded {}",
        vm.codes_run, vm.bad_tokens, vm.stray_conditions, vm.missing_codes, vm.depth_exceeded, vm.budget_exceeded
    );
    println!("unhandled events {:?}, unhandled INTERACT kinds {:?}", g.unhandled_events, g.unhandled_interacts);
    let mut unused = Vec::new();
    for k in ecstatica_engine::script::KEYWORDS {
        if vm.hits[k.tok as usize] == 0 {
            unused.push(k.name);
        }
    }
    let used = ecstatica_engine::script::KEYWORDS.len() - unused.len();
    println!("keywords executed {used}/{}; never: {unused:?}", ecstatica_engine::script::KEYWORDS.len());
    // (before milestone 4 the MoveThing probes looked 90° off: 82 % of these frames stood still;
    // what remains are walk cycles with pauses (rampant_walk) and corridors narrower than the
    // ±0x3000 probes — MoveThing's exact "stuck" rule)
    assert!(chase_stalled * 4 <= chase_frames, "chasers stall in {chase_stalled} of {chase_frames} frames");
    assert_eq!(vm.depth_exceeded, 0, "ExecuteCode nesting overrun");
    assert_eq!(vm.budget_exceeded, 0, "instruction budget overrun");
    assert!(g.framebuffer().iter().all(|&p| p >> 24 == 0xff));
}
