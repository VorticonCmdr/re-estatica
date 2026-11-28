//! Milestone 3 end-to-end checks against `game/ecstatica.iso` (skipped when absent): save/load
//! round trips, original-layout loading, bad saved games, the menu, combat and the death → ending
//! → menu chain.
use ecstatica_engine::thing::mode;
use ecstatica_engine::{key, Game, Input};

fn iso() -> Option<Vec<u8>> {
    std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../game/ecstatica.iso")).ok()
}

fn walk(i: u32) -> u32 {
    match (i / 70) % 6 {
        0 => key::UP,
        1 => key::UP | key::LEFT,
        2 => 0,
        3 => key::RIGHT,
        4 => key::UP | key::RIGHT,
        _ => key::ACTION1,
    }
}

/// Save game A, load it into a fresh game B, run both with the same input: identical frames.
fn roundtrip(mut a: Game, iso: Vec<u8>, ticks: u32) {
    a.tick(Input { keys: 0 }, 17);
    let data = a.save_state();
    let mut b = Game::new_instant(iso).unwrap();
    b.load_state(&data).expect("load own save");
    a.render();
    assert_eq!(a.framebuffer(), b.framebuffer(), "frame right after loading");
    for i in 0..ticks {
        let k = walk(i + 13);
        a.tick(Input { keys: k }, 16 + i % 3);
        b.tick(Input { keys: k }, 16 + i % 3);
        if i % 25 == 0 {
            assert_eq!(a.state_hash(), b.state_hash(), "state diverged at tick {i}");
            assert!(a.framebuffer() == b.framebuffer(), "frames diverged at tick {i}");
        }
    }
    assert_eq!(a.state_hash(), b.state_hash());
    // saving the loaded game again gives the same bytes as saving the original
    assert_eq!(a.save_state(), b.save_state(), "re-save differs");
}

#[test]
fn save_load_roundtrip_in_play() {
    let Some(iso) = iso() else { return };
    let mut a = Game::new_instant(iso.clone()).unwrap();
    for i in 0..400 {
        a.tick(Input { keys: walk(i) }, 17);
    }
    roundtrip(a, iso, 600);
}

#[test]
fn save_load_roundtrip_during_intro_scenes() {
    let Some(iso) = iso() else { return };
    let mut a = Game::new(iso.clone()).unwrap();
    for _ in 0..1500 {
        a.tick(Input { keys: 0 }, 17);
    }
    assert!(!a.playing_scenes().is_empty());
    roundtrip(a, iso, 400);
}

#[test]
fn original_layout_and_bad_data() {
    let Some(iso) = iso() else { return };
    let mut a = Game::new_instant(iso.clone()).unwrap();
    for i in 0..300 {
        a.tick(Input { keys: walk(i) }, 17);
    }
    let data = a.save_state_named("test save");
    let (desc, thumb) = ecstatica_engine::save::header(&data).unwrap();
    assert_eq!(desc, "test save");
    assert_eq!(thumb.len(), 4000);
    // the original layout alone (as a real saved game) loads too, approximately
    let orig = &data[..ecstatica_engine::save::original_len(&data)];
    assert_eq!(&orig[orig.len() - 2..], &0x1234i16.to_le_bytes(), "end marker");
    let mut b = Game::new_instant(iso.clone()).unwrap();
    b.load_state(orig).expect("original layout");
    let (pa, pb) = (a.hero().pos, b.hero().pos);
    assert!((pa[0] - pb[0]).abs() <= 1.0 && (pa[2] - pb[2]).abs() <= 1.0, "{pa:?} {pb:?}");
    for i in 0..200 {
        b.tick(Input { keys: walk(i) }, 17);
    }
    // garbage, truncations and bit flips never panic and leave a working game
    let mut c = Game::new_instant(iso).unwrap();
    assert!(c.load_state(&[]).is_err());
    assert!(c.load_state(&[0u8; 5000]).is_err());
    for cut in [10, 4030, 5000, orig.len() / 2, orig.len() - 3, data.len() - 9, data.len() - 1] {
        let _ = c.load_state(&data[..cut.min(data.len())]);
    }
    let mut x = 0x9e37_79b9u32;
    for _ in 0..40 {
        let mut d = data.clone();
        for _ in 0..8 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let k = x as usize % d.len();
            d[k] ^= (x >> 8) as u8;
        }
        let _ = c.load_state(&d);
        c.tick(Input { keys: key::UP }, 17);
    }
    for _ in 0..50 {
        c.tick(Input { keys: key::UP }, 17);
    }
    assert!(c.framebuffer().iter().all(|&p| p >> 24 == 0xff));
}

#[test]
fn menu_keyboard_pointer_and_options() {
    let Some(iso) = iso() else { return };
    let mut g = Game::new_instant(iso).unwrap();
    g.tick(Input { keys: 0 }, 17);
    g.tick(Input { keys: key::ESCAPE }, 17);
    assert!(g.menu_open(), "Esc opens the menu during play");
    let t0 = g.ticks();
    for _ in 0..30 {
        g.tick(Input { keys: 0 }, 17);
    }
    assert_eq!(g.ticks(), t0, "the game is paused while the menu is open");
    // Cancel is selected first; up → Return to DOS → Settings…
    let press = |g: &mut Game, k: u32| {
        g.tick(Input { keys: k }, 17);
        g.tick(Input { keys: 0 }, 17);
    };
    for _ in 0..2 {
        press(&mut g, key::UP);
    }
    press(&mut g, key::ENTER); // Settings…
    assert_eq!(g.menu_page(), Some(ecstatica_engine::MenuPage::Settings));
    let o = g.options();
    press(&mut g, key::RIGHT); // music toggle (first line, docs/re/10 rev 6)
    assert_eq!(g.options().music, !o.music);
    press(&mut g, key::ESCAPE); // back to the main menu
    press(&mut g, key::ESCAPE); // close
    assert!(!g.menu_open());
    // save into slot 3 through the requester, then load it back
    let click = |g: &mut Game, x: i32, y: i32| {
        g.pointer(x, y, 1);
        g.pointer(x, y, 0);
    };
    for _ in 0..50 {
        g.tick(Input { keys: key::UP }, 17);
    }
    let saved_pos = g.hero().pos;
    press(&mut g, key::ESCAPE);
    click(&mut g, 160, 79); // Save game...
    assert!(g.text_field_active());
    click(&mut g, 200, 81); // slot 3 row (127,77)–(285,85): editing starts
    g.text_input('m');
    g.text_input('3');
    press(&mut g, key::ENTER); // Enter saves at once
    assert!(!g.menu_open(), "saving closes the requester");
    for _ in 0..50 {
        g.tick(Input { keys: key::UP }, 17);
    }
    press(&mut g, key::ESCAPE);
    click(&mut g, 160, 94); // Load game...
    assert_eq!(g.menu_page(), Some(ecstatica_engine::MenuPage::Load));
    click(&mut g, 200, 81); // slot 3 (selects it)
    assert!(g.menu_open(), "a slot click only selects");
    click(&mut g, 60, 168); // OK (35,162)–(91,174)
    assert!(!g.menu_open(), "loading closes the requester");
    assert_eq!(g.hero().pos, saved_pos, "loaded the saved position");
    // pointer: open the menu, click "Start game (Female)" at (160, 64)
    g.tick(Input { keys: key::ESCAPE }, 17);
    g.tick(Input { keys: 0 }, 17);
    g.pointer(160, 64, 1);
    g.pointer(160, 64, 0);
    assert!(!g.menu_open());
    assert!(g.female);
    assert_eq!(g.hero_thing().unwrap().name, "dinette");
    assert!(g.intro_playing(), "a new game starts with the intro");
    // language switch
    let mut o = g.options();
    o.language = ecstatica_engine::Lang::De;
    g.set_options(o);
    for _ in 0..100 {
        g.tick(Input { keys: 0 }, 17);
    }
}

#[test]
fn hero_death_plays_an_ending_then_the_menu() {
    let Some(iso) = iso() else { return };
    let mut g = Game::new_instant(iso).unwrap();
    g.tick(Input { keys: 0 }, 17);
    // as if struck: hp below 0, mode 8 → death action → MakeDead → 200 ticks → ending
    {
        let h = g.hero_thing_mut().unwrap();
        h.hp = -5;
        h.mode = mode::GOT_HIT;
    }
    let mut ended = false;
    for _ in 0..6000 {
        g.tick(Input { keys: 0 }, 17);
        let scenes = g.playing_scenes();
        if scenes.iter().any(|s| s.starts_with("EndSc") || s.starts_with("End")) {
            ended = true;
        }
        if g.menu_open() {
            break;
        }
    }
    assert!(ended, "an ending scene played");
    assert_eq!(g.stats.hero_deaths, 1);
    assert!(g.menu_open(), "ForceEscapeKey opened the menu after the ending");
    // view 45 is not one of the listed cameras: EndScen1 or EndScen2, hero pointer = its first script thing
    assert_ne!(g.hero_idx, 0);
}
