//! Print the state of some things over time (debug): `things <ticks-per-line> <lines> id,id,…`
use ecstatica_engine::{Game, Input};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let step: u32 = a.get(1).and_then(|s| s.parse().ok()).unwrap_or(100);
    let lines: u32 = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(10);
    let ids: Vec<usize> = a.get(3).map_or(vec![0], |s| s.split(',').filter_map(|x| x.parse().ok()).collect());
    let mut g = Game::new(std::fs::read("game/ecstatica.iso").unwrap()).unwrap();
    for _ in 0..lines {
        for _ in 0..step {
            g.tick(Input { keys: 0 }, 17);
        }
        print!("tick {} cam {} scenes {:?}", g.ticks(), g.cam, g.playing_scenes());
        for &i in &ids {
            if let Some(t) = g.things[i].as_ref() {
                print!(" | {} fl {:04x} m {} sc {:?} held {:?} pos {:.0},{:.0},{:.0} run {:?}/{}", t.name, t.flags, t.mode, t.scene, t.held_by, t.actor.pos[0], t.actor.pos[1], t.actor.pos[2], t.actor.run.action.as_ref().map(|x| x.name.clone()), t.actor.run.t);
            }
        }
        println!();
    }
}
