//! Debug probe: boot, skip the intro, optionally teleport, then print the world list over time.
//! `probe <cam|-> <ticks> <every> [keys]`
use ecstatica_engine::{key, Game, Input};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let cam: Option<usize> = a.get(1).and_then(|s| s.parse().ok());
    let ticks: u32 = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(600);
    let every: u32 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(60);
    let keys: u32 = a.get(4).map_or(0, |s| {
        s.chars()
            .map(|c| match c {
                'u' => key::UP,
                'l' => key::LEFT,
                'r' => key::RIGHT,
                'd' => key::DOWN,
                's' => key::ACTION1,
                '3' => key::ACTION3,
                _ => 0,
            })
            .fold(0, |x, y| x | y)
    });
    let mut g = Game::new_instant(std::fs::read("game/ecstatica.iso").unwrap()).unwrap();
    if let Some(c) = cam {
        g.teleport_to_camera(c);
    }
    // near=<thing>,<ticks>: after <ticks>, put the hero 450 units east of <thing>, facing it
    let near: Option<(usize, u32)> = a.get(5).and_then(|s| {
        let mut it = s.split(',');
        Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
    });
    for t in 0..ticks {
        if let Some((n, at)) = near {
            if t == at {
                let p = g.things[n].as_ref().unwrap().actor.pos;
                let cam = g.cam;
                g.place_hero(cam, [p[0] + 450.0, p[1], p[2]], -16384.0, None, 0);
            }
        }
        g.tick(Input { keys }, 18);
        if t % every == 0 {
            println!("tick {} cam {} hero hp {} mode {} scenes {:?} menu {}", g.ticks(), g.cam, g.hero_thing().unwrap().hp, g.hero_thing().unwrap().mode, g.playing_scenes(), g.menu_open());
            for i in g.world_order() {
                let th = g.things[i].as_ref().unwrap();
                println!(
                    "   {:3} {:10} fl {:04x} m {:2} slot {:4} hp {:5}/{:5} pos {:6.0},{:6.0},{:6.0} yaw {:6.0} sc {:?} act {:?}",
                    i,
                    th.name,
                    th.flags,
                    th.mode,
                    th.actor.slot,
                    th.hp,
                    th.full_hp,
                    th.actor.pos[0],
                    th.actor.pos[1],
                    th.actor.pos[2],
                    th.actor.ang[1],
                    th.scene,
                    th.actor.run.action.as_ref().map(|x| x.name.clone())
                );
            }
        }
    }
    println!("stats {:?}", g.stats);
    println!("encountered {:?}", g.encountered);
}
