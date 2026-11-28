//! Gameplay enhancements on the real disc (skipped without the ISO): `ModernMovement` (15,
//! camera-relative movement) and `BugFixes` (16, see `crates/engine/BUGFIXES.md`). Every test
//! also checks that the setting at 0 keeps the original behaviour.
use ecstatica_engine::enhance::Setting;
use ecstatica_engine::script::{tok, Arg, Host};
use ecstatica_engine::world::{self, Ground, Mover};
use ecstatica_engine::{key, Game, Input};

fn iso() -> Option<Vec<u8>> {
    std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../game/ecstatica.iso")).ok()
}

fn game(modern: i32, fixes: i32) -> Option<Game> {
    let mut g = Game::new_instant(iso()?).expect("boot");
    g.set_enhancement(Setting::ModernMovement as u32, modern);
    g.set_enhancement(Setting::BugFixes as u32, fixes);
    Some(g)
}

/// Teleport to camera `c` and let the hero settle.
fn at_camera(g: &mut Game, c: usize) {
    g.teleport_to_camera(c);
    assert_eq!(g.cam, c);
    for _ in 0..10 {
        g.tick(Input { keys: 0 }, 17);
    }
}

fn screen(g: &Game) -> [f32; 2] {
    let p = g.view.project(g.hero().pos).expect("hero in front of the camera");
    [p[0], p[1]]
}

/// Hold `keys` for up to `n` ticks of 17 ms while the view stays `g.cam`; returns the screen
/// displacement of the hero's feet in that view.
fn hold_in_view(g: &mut Game, keys: u32, n: usize) -> [f32; 2] {
    let c = g.cam;
    let s0 = screen(g);
    let mut s1 = s0;
    for _ in 0..n {
        g.tick(Input { keys }, 17);
        if g.cam != c {
            break;
        }
        s1 = screen(g);
    }
    [s1[0] - s0[0], s1[1] - s0[1]]
}

#[test]
fn modern_movement_follows_the_screen_in_views_of_different_yaw() {
    let Some(mut g) = game(1, 0) else { return };
    // cameras with yaws spread over the circle (ay −19456, 22016, −25856, −3584, 1280, −21504,
    // 9728, 26112); views where the spot is next to a wall or a hostile creature are left out
    let cams = [82usize, 2, 16, 37, 127, 140, 72, 99];
    let mut yaws = Vec::new();
    for &c in &cams {
        yaws.push(g.assets.world().cameras[c].ay as i32);
        at_camera(&mut g, c);
        let d = hold_in_view(&mut g, key::LEFT, 250);
        assert!(d[0] < -15.0, "cam {c}: holding screen-left moved the hero by {d:?} on screen");
        // the hero walked (slot 1), it did not slide or teleport
        assert_eq!(g.hero_thing().unwrap().actor.slot, 1, "cam {c}");
        // releasing the keys stops: no walk slot after a short while
        for _ in 0..40 {
            g.tick(Input { keys: 0 }, 17);
        }
        assert_ne!(g.hero_thing().unwrap().actor.slot, 1, "cam {c}: still walking after release");
        assert_eq!(g.modern.keys, 0);
    }
    yaws.sort_unstable();
    assert!(yaws.last().unwrap() - yaws.first().unwrap() > 30000, "views of different yaw: {yaws:?}");
    // the other directions: right, up (away from the camera), down (towards it — no backing up)
    at_camera(&mut g, 125);
    let d = hold_in_view(&mut g, key::RIGHT, 250);
    assert!(d[0] > 15.0, "right moved {d:?}");
    at_camera(&mut g, 72);
    let d = hold_in_view(&mut g, key::UP, 250);
    assert!(d[1] < -5.0, "up moved {d:?}");
    at_camera(&mut g, 99);
    let yaw0 = g.hero().ang[1];
    let d = hold_in_view(&mut g, key::DOWN, 250);
    assert!(d[1] > 5.0, "down moved {d:?}");
    assert_ne!(g.hero_thing().unwrap().actor.slot, 7, "DOWN no longer backs up");
    assert!((g.hero().ang[1] - yaw0).abs() > 4000.0, "DOWN turned the hero towards the camera");
}

#[test]
fn modern_movement_keeps_the_mapping_across_a_cut() {
    let Some(mut g) = game(1, 0) else { return };
    // (start view, key, view after the cut) found by walking from the teleport spots
    for (c, k, next) in [(45usize, key::DOWN, 54usize), (17, key::LEFT, 125), (24, key::UP, 98)] {
        at_camera(&mut g, c);
        let mut hist = Vec::new();
        let mut cut = None;
        for f in 0..600 {
            g.tick(Input { keys: k }, 17);
            hist.push(g.hero().pos);
            if g.cam != c && cut.is_none() {
                cut = Some(f);
                assert_eq!(g.cam, next);
            }
            if let Some(cf) = cut {
                // the mapping still comes from the previous view while the key stays held
                assert_eq!(g.modern.cam, c, "view {c} → {next}: mapping re-taken from the new view");
                if f > cf + 120 {
                    break;
                }
            }
        }
        let cf = cut.unwrap_or_else(|| panic!("no cut from view {c}"));
        let pre = [hist[cf][0] - hist[cf - 60][0], hist[cf][2] - hist[cf - 60][2]];
        let post = [hist[cf + 120][0] - hist[cf][0], hist[cf + 120][2] - hist[cf][2]];
        let dot = pre[0] * post[0] + pre[1] * post[1];
        let (lp, lq) = (pre[0].hypot(pre[1]), post[0].hypot(post[1]));
        assert!(lp > 100.0 && lq > 100.0, "view {c}: kept walking ({pre:?}, {post:?})");
        // no reversal (< 60° between the walk before and after; walls may deflect it a little)
        assert!(dot > 0.5 * lp * lq, "view {c} → {next}: direction changed at the cut ({pre:?} → {post:?})");
        // the new view would have mapped the same key differently (the reason for the latch)
        let fresh = ecstatica_engine::behave::screen_dir_to_world(
            &g.view,
            g.hero().pos,
            if k == key::LEFT { -1.0 } else { 0.0 },
            if k == key::UP { -1.0 } else if k == key::DOWN { 1.0 } else { 0.0 },
        );
        let latched = g.modern.dir;
        assert!(fresh[0] * latched[0] + fresh[1] * latched[1] < 0.9, "view {next} maps the key like view {c}");
        // releasing the key ends the latch; pressing again maps with the current view
        for _ in 0..8 {
            g.tick(Input { keys: 0 }, 17);
        }
        assert_eq!(g.modern.keys, 0);
        for _ in 0..8 {
            g.tick(Input { keys: k }, 17);
        }
        assert_eq!(g.modern.cam, g.cam, "control {} scenes {:?} slot {}", g.hero_has_control(), g.playing_scenes(), g.hero_thing().unwrap().actor.slot);
    }
}

#[test]
fn modern_turns_are_animation_driven_and_quick() {
    let Some(mut g) = game(1, 0) else { return };
    at_camera(&mut g, 162);
    // about-face: map "up", then hold "down" (the opposite screen direction)
    hold_in_view(&mut g, key::UP, 150);
    let target = {
        let mut gg = 0;
        let yaw0 = g.hero().ang[1];
        let mut turned = false;
        for _ in 0..200 {
            g.tick(Input { keys: key::DOWN }, 17);
            gg += 1;
            let s = g.hero_thing().unwrap().actor.slot;
            turned |= s == 3 || s == 5;
            if turned && s == 1 {
                break;
            }
        }
        assert!(turned, "the about-face used the turn slots");
        assert!(gg < 110, "about-face took {gg} ticks");
        (g.hero().ang[1] - yaw0).abs()
    };
    assert!(target > 20000.0, "turned {target}");
    // facing the latched direction within the walk tolerance
    let d = ecstatica_engine::math::wrap16(g.hero().ang[1] - g.modern.target).abs();
    assert!(d < ecstatica_engine::behave::modern::WALK_ALIGN + 1.0, "{d}");
}

#[test]
fn original_tank_controls_by_default() {
    let Some(mut g) = game(0, 0) else { return };
    at_camera(&mut g, 162);
    let (p0, yaw0) = (g.hero().pos, g.hero().ang[1]);
    for _ in 0..60 {
        g.tick(Input { keys: key::LEFT }, 17);
    }
    let h = g.hero();
    assert!((h.pos[0] - p0[0]).abs() + (h.pos[2] - p0[2]).abs() < 1.0, "LEFT turns on the spot");
    assert!(h.ang[1] < yaw0 - 1000.0, "LEFT turns left (yaw decreases)");
    assert_eq!(g.hero_thing().unwrap().actor.slot, 3);
    assert_eq!(g.modern.keys, 0);
    // DOWN backs up (slot 7)
    for _ in 0..10 {
        g.tick(Input { keys: key::DOWN }, 17);
    }
    assert_eq!(g.hero_thing().unwrap().actor.slot, 7);
}

// ── BugFixes ──

/// Fix 1: StopTune forgets the current tune.
#[test]
fn bugfix_stop_tune_forgets_the_tune() {
    for fixes in [0, 1] {
        let Some(mut g) = game(0, fixes) else { return };
        let h = g.hero_idx;
        g.statement(tok::START_TUNE, &[Arg::Num(11)], h, 0, 0);
        assert_eq!(g.music.current, Some(11));
        let started = g.music.started;
        g.statement(tok::STOP_TUNE, &[], h, 0, 0);
        assert!(!g.music.is_playing());
        g.statement(tok::START_TUNE, &[Arg::Num(11)], h, 0, 0);
        if fixes == 0 {
            // original: StartTune of the same number is ignored — silence
            assert_eq!(g.music.started, started);
            assert!(!g.music.is_playing());
        } else {
            assert_eq!(g.music.started, started + 1);
            assert!(g.music.is_playing());
        }
        // FadeOutTune is deliberately unchanged (section codes re-issue StartTune every frame)
        g.statement(tok::FADE_OUT_TUNE, &[], h, 0, 0);
        assert_eq!(g.music.current, Some(11));
    }
}

/// Fix 2: MoveThing's "stuck" rule with the way straight ahead free.
#[test]
fn bugfix_narrow_passage_is_not_stuck() {
    let Some(mut g) = game(0, 0) else { return };
    at_camera(&mut g, 162);
    let p = g.hero().pos;
    let w = g.assets.world();
    let gr = Ground { w, heights: &[], blocks: &[] };
    let m = Mover { thing: 7, is_hero: false, flag2: false };
    let d = [0.0, 0.0, 20.0]; // along +z
    // a creature on each side (x ± 250, within ¾ of the summed radii = 300), nothing ahead
    let sides = [([p[0] + 250.0, p[1], p[2]], 200.0), ([p[0] - 250.0, p[1], p[2]], 200.0)];
    let run = |solids: &[([f32; 3], f32)], fix: bool| {
        let mut bump = 0;
        world::move_thing_ex(&gr, &m, p, d, 200.0, solids, &mut bump, &mut || 50, fix)
    };
    let orig = run(&sides, false);
    assert!(orig.stuck && orig.pos == p, "original: wedged between the two");
    assert_eq!(world::move_thing(&gr, &m, p, d, 200.0, &sides, &mut 0, &mut || 50), orig);
    let fixed = run(&sides, true);
    assert!(!fixed.stuck);
    assert!((fixed.pos[2] - (p[2] + 20.0)).abs() < 1e-3 && (fixed.pos[0] - p[0]).abs() < 1e-3, "{:?}", fixed.pos);
    // something straight ahead still stops it, fixed or not
    let mut ahead = sides.to_vec();
    ahead.push(([p[0], p[1], p[2] + 250.0], 200.0));
    for fix in [false, true] {
        let r = run(&ahead, fix);
        assert!(r.stuck && r.pos == p);
    }
    // unblocked movement is identical
    assert_eq!(run(&[], false), run(&[], true));
}

/// Fix 3: PutGraphic overlays survive closing the menu.
#[test]
fn bugfix_menu_close_keeps_graphics() {
    for fixes in [0, 1] {
        let Some(mut g) = game(0, fixes) else { return };
        let h = g.hero_idx;
        g.statement(tok::PUT_GRAPHIC, &[Arg::Num(160), Arg::Num(80), Arg::Str("end2".into())], h, 0, 0);
        assert_eq!(g.overlay.graphics.len(), 1);
        g.open_menu();
        assert!(g.menu_open());
        // Cancel of the main menu, (199,155)–(255,167)
        g.pointer(225, 160, 1);
        g.pointer(225, 160, 0);
        assert!(!g.menu_open());
        assert_eq!(g.overlay.graphics.len(), fixes as usize, "fixes {fixes}");
    }
}
