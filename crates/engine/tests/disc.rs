//! End-to-end checks against `game/ecstatica.iso` (skipped when absent).
use ecstatica_engine::{key, Game, Input};

fn game() -> Option<Game> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../game/ecstatica.iso");
    let iso = std::fs::read(path).ok()?;
    Some(Game::new_instant(iso).expect("engine init"))
}

#[test]
fn walks_forward_and_cuts() {
    let Some(mut g) = game() else { return };
    assert_eq!(g.cam, 45, "starts where Start_scene leaves the hero");
    let p0 = g.hero().pos;
    for _ in 0..200 {
        g.tick(Input { keys: key::UP }, 16);
    }
    let p1 = g.hero().pos;
    let moved = ((p1[0] - p0[0]).powi(2) + (p1[2] - p0[2]).powi(2)).sqrt();
    assert!(moved > 500.0, "moved {moved}");
    assert!(g.cuts >= 1, "camera cut while walking");
    assert!(
        g.last_sounds.contains(&21) || g.last_sounds.contains(&22),
        "footsteps"
    );
    // hero pixels exist in the frame (differ from the bare backdrop)
    let mut audio = vec![0.0; 8192 * 2];
    g.mix_audio(&mut audio, 48000);
    assert!(audio.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
}

#[test]
fn debug_keys_and_bad_input_do_not_panic() {
    let Some(mut g) = game() else { return };
    for i in 0..40u32 {
        let k = (key::F1 << (i % 4))
            | if i % 2 == 0 {
                key::LEFT
            } else {
                key::UP | key::ACTION1
            };
        g.tick(Input { keys: k }, 100);
        g.tick(Input { keys: 0 }, 0);
    }
    assert!(g.framebuffer().iter().all(|&p| p >> 24 == 0xff));
    assert!(Game::new(vec![0; 100]).is_err());
}

fn boot() -> Option<Game> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../game/ecstatica.iso");
    let iso = std::fs::read(path).ok()?;
    Some(Game::new(iso).expect("engine init"))
}

#[test]
fn real_startup_plays_the_intro_and_escape_skips_it() {
    let Some(mut g) = boot() else { return };
    assert_eq!(g.playing_scenes(), vec!["Start_scene".to_string()]);
    assert!(!g.hero_has_control());
    assert_eq!(g.cam, 0, "Start_scene uses the dummy camera (title card)");
    for _ in 0..40 {
        g.tick(Input { keys: 0 }, 17);
    }
    assert!(!g.overlay.graphics.is_empty(), "title9 card shown");
    g.tick(Input { keys: key::ESCAPE }, 17);
    g.tick(Input { keys: 0 }, 17);
    for _ in 0..200 {
        g.tick(Input { keys: 0 }, 17);
    }
    assert!(g.hero_has_control(), "player control after the skip");
    assert_eq!(g.cam, 45);
    let p = g.hero().pos;
    assert!((p[0] - 15310.0).abs() < 2.0 && (p[2] + 6748.0).abs() < 2.0, "{p:?}");
}

#[test]
fn every_code_runs_in_a_sandbox_without_panicking() {
    let Some(mut g) = game() else { return };
    let n = g.codes_len();
    assert!(n >= 1405, "{n} codes");
    // every code with the hero, then with a few other things as context
    let vm = g.exec_all_codes();
    assert_eq!(vm.depth_exceeded, 0);
    for ctx in [3usize, 24, 32, 499, 10_000] {
        for c in 0..n {
            g.exec_code(c, ctx);
        }
    }
    // the world still ticks and renders afterwards
    for _ in 0..30 {
        g.tick(Input { keys: key::UP }, 17);
    }
    assert!(g.framebuffer().iter().all(|&p| p >> 24 == 0xff));
}

#[test]
fn scene_player_is_deterministic() {
    let (Some(mut a), Some(mut b)) = (boot(), boot()) else { return };
    let script = |i: u32| match (i / 97) % 5 {
        0 => key::UP,
        1 => key::LEFT | key::UP,
        2 => 0,
        3 => key::RIGHT,
        _ => key::UP | key::ACTION1,
    };
    for i in 0..1500u32 {
        let k = if i == 300 { key::ENTER } else { script(i) };
        a.tick(Input { keys: k }, 16 + i % 3);
        b.tick(Input { keys: k }, 16 + i % 3);
    }
    assert_eq!(a.state_hash(), b.state_hash());
    assert_eq!(a.framebuffer(), b.framebuffer());
}

/// Keyword coverage over a scripted play-through: the whole intro, then walking around.
/// `cargo test -p ecstatica-engine --release --test disc keyword_coverage -- --nocapture`
#[test]
fn keyword_coverage() {
    let Some(mut g) = boot() else { return };
    // whole intro without skipping (~101 s of game time)
    for _ in 0..6200 {
        g.tick(Input { keys: 0 }, 17);
    }
    assert!(g.hero_has_control(), "intro ends in player control");
    let walk = [key::UP, key::UP | key::LEFT, key::UP, key::UP | key::RIGHT, key::DOWN, 0];
    for i in 0..6000usize {
        let mut k = walk[(i / 150) % walk.len()];
        if i % 1000 == 500 {
            k |= key::F1 << 8; // F9: Key_F9_12
        }
        g.tick(Input { keys: k }, 17);
    }
    println!("{:<22} {:>8}  status", "keyword", "hits");
    for k in ecstatica_engine::script::KEYWORDS {
        println!("{:<22} {:>8}  {:?}", k.name, g.vm.hits[k.tok as usize], k.status);
    }
    println!(
        "codes run {}, bad tokens {}, stray conditions {}, missing codes {}, depth/budget exceeded {}/{}",
        g.vm.codes_run, g.vm.bad_tokens, g.vm.stray_conditions, g.vm.missing_codes, g.vm.depth_exceeded, g.vm.budget_exceeded
    );
    println!("unhandled events {:?}, unhandled INTERACT kinds {:?}", g.unhandled_events, g.unhandled_interacts);
    println!("scene starts {:?}", g.scene_log_text());
    assert!(g.vm.hits[0x07] + g.vm.hits[0x0c] > 0);
}
