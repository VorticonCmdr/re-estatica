//! Print an action's header and cue events: `actinfo <action index>…`
use ecstatica_formats::fant::{ev, NameKind};
use ecstatica_formats::ChunkKind;
fn main() {
    let iso = std::fs::read("game/ecstatica.iso").unwrap();
    let disc = ecstatica_formats::Game::new(&iso[..]).unwrap();
    for a in std::env::args().skip(1) {
        let i: usize = a.parse().unwrap();
        let evs = disc.chunk(ChunkKind::Action, i).ok().flatten().map(|f| f.action).unwrap_or_default();
        println!("action {i} {}", disc.name(NameKind::Action, i as i32));
        for e in evs.iter().filter(|e| matches!(e.t, ev::PSEUDO_ACTION | ev::PSEUDO_ACTION_2 | ev::PSEUDO_KEY | ev::INTERACT | ev::ACTOR_REP)) {
            println!("  t{} i{} a{} b{} c{}", e.t, e.i, e.a, e.b, e.c);
        }
    }
}
