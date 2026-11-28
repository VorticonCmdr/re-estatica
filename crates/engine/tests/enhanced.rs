//! Enhanced renderer against the real disc (skipped when the ISO is absent): defaults stay the
//! original path bit for bit, frame sizes per scale, determinism, every setting renders.
use ecstatica_engine::{Game, Input};

fn game() -> Option<Game> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../game/ecstatica.iso");
    let iso = std::fs::read(p).ok()?;
    let mut g = Game::new_instant(iso).ok()?;
    for _ in 0..10 {
        g.tick(Input { keys: 0 }, 55);
    }
    Some(g)
}

#[test]
fn defaults_bit_exact_and_sizes() {
    let Some(mut g) = game() else {
        eprintln!("skipped: no disc");
        return;
    };
    g.render();
    let orig = g.framebuffer().to_vec();
    assert_eq!(g.frame_size(), (320, 200));
    // MaxDetail and BackdropScaler alone keep the original rasteriser at 320×200
    g.set_enhancement(9, 2);
    g.render();
    assert_eq!(g.frame_size(), (320, 200));
    assert_eq!(g.framebuffer(), &orig[..]);
    g.set_enhancement(9, 0);
    for scale in 0..=3 {
        g.set_enhancement(1, scale);
        g.set_enhancement(4, 1);
        g.render();
        let s = scale as usize + 1;
        assert_eq!(g.frame_size(), (320 * s, 200 * s));
        assert_eq!(g.framebuffer().len(), 64000 * s * s);
    }
    for id in 1..=9 {
        g.set_enhancement(id, 0);
    }
    g.render();
    assert_eq!(g.frame_size(), (320, 200));
    assert_eq!(g.framebuffer(), &orig[..], "back to the original path after enhancements");
}

#[test]
fn enhanced_deterministic_every_setting() {
    let Some(mut g) = game() else {
        eprintln!("skipped: no disc");
        return;
    };
    let all = [(1, 3), (2, 1), (3, 2), (4, 1), (5, 2), (6, 2), (7, 1), (8, 1), (9, 2)];
    for &(id, v) in &all {
        g.set_enhancement(id, v);
    }
    g.render();
    let a = g.framebuffer().to_vec();
    g.present_enhanced();
    assert_eq!(g.framebuffer(), &a[..]);
    // each setting alone, at 1× and 4×
    for &(id, v) in &all {
        for scale in [0, 3] {
            for k in 1..=9 {
                g.set_enhancement(k, 0);
            }
            g.set_enhancement(1, scale);
            g.set_enhancement(id, v);
            g.render();
            let (w, h) = g.frame_size();
            assert_eq!(g.framebuffer().len(), w * h);
        }
    }
}
