use ecstatica_formats::fant::{event_name, NameKind};
use ecstatica_formats::{ChunkKind, Game};
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let iso = std::fs::read("game/ecstatica.iso").unwrap();
    let g = Game::new(&iso[..]).unwrap();
    match args.get(1).map(|s| s.as_str()).unwrap_or("") {
        "actors" => {
            for i in g.indices(ChunkKind::Actor).into_iter().take(20) {
                println!("actor {i} {}", g.name(NameKind::Actor, i as i32));
            }
        }
        "actor" => {
            let i: usize = args[2].parse().unwrap();
            for e in g.actor_events(i) {
                println!(
                    "{:16} i={:4} {:6} {:6} {:6}  {}",
                    event_name(e.t),
                    e.i,
                    e.a,
                    e.b,
                    e.c,
                    if e.t == 7 || e.t == 10 {
                        g.name(NameKind::Part, e.a as i32)
                    } else {
                        String::new()
                    }
                );
            }
        }
        "rep" => {
            let i: usize = args[2].parse().unwrap();
            println!("rep {}", g.name(NameKind::Rep, i as i32));
            for e in g.rep_events(i) {
                println!(
                    "{:16} i={:4} {:6} {:6} {:6}  {}",
                    event_name(e.t),
                    e.i,
                    e.a,
                    e.b,
                    e.c,
                    g.name(NameKind::Action, e.b as i32)
                );
            }
        }
        "reps" => {
            for (i, n) in g.names(NameKind::Rep).iter().enumerate() {
                println!("{i} {n}");
            }
        }
        "codes" => {
            for c in &g.main.codes {
                println!("=== code {} {} tokens={:x?}", c.name_idx, g.name(NameKind::Code, c.name_idx as i32), c.tokens);
                for l in &c.lines {
                    println!("    {l}");
                }
            }
        }
        "scene" => {
            let i: usize = args[2].parse().unwrap();
            println!("scene {}", g.name(NameKind::Scene, i as i32));
            for e in g.scene_events(i) {
                println!(
                    "{:16} i={:4} {:6} {:6} {:6} {:?}",
                    event_name(e.t),
                    e.i,
                    e.a,
                    e.b,
                    e.c,
                    e.s
                );
            }
        }
        "scenes" => {
            for i in g.indices(ChunkKind::Scene) {
                let ev = g.scene_events(i);
                let scripts: Vec<String> = ev.iter().filter(|e| e.t == 26).map(|e| format!("{}:{}", g.name(NameKind::Actor, e.c as i32), e.a)).collect();
                let hdr = ev.iter().find(|e| e.t == 25).map(|e| (e.i, e.a, e.b, e.c));
                let hdr2 = ev.iter().find(|e| e.t == 52).map(|e| (e.i, e.a, e.b, e.c));
                let other: std::collections::BTreeSet<&str> = ev.iter().map(|e| event_name(e.t)).collect();
                println!("{i} {} hdr={hdr:?} hdr2={hdr2:?} {:?} ev={:?}", g.name(NameKind::Scene, i as i32), scripts, other);
            }
        }
        "things" => {
            for i in g.indices(ChunkKind::Actor) {
                let ev = g.actor_events(i);
                let mut s = String::new();
                for e in &ev {
                    if matches!(e.t, 8 | 9 | 20 | 21 | 51 | 55 | 66 | 49 | 50 | 64 | 65) || (e.t == 46) {
                        s += &format!(" {}({},{},{},{})", event_name(e.t), e.i, e.a, e.b, e.c);
                    }
                }
                let np = ev.iter().filter(|e| e.t == 7 || e.t == 10).count();
                println!("{i} {} parts={np}{s}", g.name(NameKind::Actor, i as i32));
            }
        }
        "names" => {
            let k = match args[2].as_str() { "scene" => NameKind::Scene, "code" => NameKind::Code, "actor" => NameKind::Actor, "map" => NameKind::MapArea, "sound" => NameKind::Sound, "rep" => NameKind::Rep, _ => NameKind::Part };
            for (i, n) in g.names(k).iter().enumerate() {
                println!("{i} {n}");
            }
        }
        "evstats" => {
            for kind in [ChunkKind::Action, ChunkKind::Scene, ChunkKind::Actor] {
                let mut c: std::collections::BTreeMap<String, usize> = Default::default();
                for i in g.indices(kind) {
                    let ev = match kind { ChunkKind::Action => g.action_events(i), ChunkKind::Scene => g.scene_events(i), _ => g.actor_events(i) };
                    for e in ev {
                        let k = if e.t == 46 { format!("INTERACT{}", e.a) } else { event_name(e.t).to_string() };
                        *c.entry(k).or_default() += 1;
                    }
                }
                println!("{kind:?}: {c:?}");
            }
        }
        "nextscene" => {
            let mut c: std::collections::BTreeMap<(i16, i16, Option<String>), usize> = Default::default();
            for i in g.indices(ChunkKind::Scene) {
                for e in g.scene_events(i) {
                    if e.t == 27 { *c.entry((e.i, e.a, e.s.clone())).or_default() += 1; }
                    if e.t == 26 && e.b != 2 { println!("script flags {} in scene {i}", e.b); }
                }
            }
            println!("{c:?}");
        }
        "find" => {
            let t: i16 = args[2].parse().unwrap();
            let mut n = 0;
            for kind in [ChunkKind::Action, ChunkKind::Scene] {
                for i in g.indices(kind) {
                    let ev = if kind == ChunkKind::Action { g.action_events(i) } else { g.scene_events(i) };
                    for (k, e) in ev.iter().enumerate() {
                        if e.t == t && n < 12 {
                            n += 1;
                            println!("{kind:?} {i} #{k}: i={} a={} b={} c={}", e.i, e.a, e.b, e.c);
                            for f in ev.iter().skip(k.saturating_sub(2)).take(6) {
                                println!("     {:16} i={:4} {:6} {:6} {:6}", event_name(f.t), f.i, f.a, f.b, f.c);
                            }
                        }
                    }
                }
            }
        }
        "interact4" => {
            for i in g.indices(ChunkKind::Action) {
                for e in g.action_events(i) {
                    if e.t == 46 && e.a == 4 {
                        println!("action {i} {} part {} code {} {}", g.name(NameKind::Action, i as i32), e.i, e.b, g.name(NameKind::Code, e.b as i32 - 1));
                    }
                }
            }
        }
        "literals" => {
            for c in g.main.codes.iter().take(600) {
                for l in &c.literals {
                    if l.len() % 2 == 1 { println!("{} {:?} {:?}", c.name_idx, String::from_utf8_lossy(l), c.lines.iter().find(|x| x.contains('"'))); }
                }
            }
        }
        "action" => {
            let i: usize = args[2].parse().unwrap();
            println!("action {}", g.name(NameKind::Action, i as i32));
            for e in g.action_events(i) {
                println!(
                    "{:16} i={:4} {:6} {:6} {:6}",
                    event_name(e.t),
                    e.i,
                    e.a,
                    e.b,
                    e.c
                );
            }
        }
        "actions" => {
            for (i, n) in g.names(NameKind::Action).iter().enumerate() {
                if g.chunk_offset(ChunkKind::Action, i).is_some() {
                    println!("{i} {n}");
                }
            }
        }
        "sounds" => {
            for (i, n) in g.names(NameKind::Sound).iter().enumerate() {
                println!("{i} {n} {:?}", g.sound(i).map(|s| (s.rate, s.len())));
            }
        }
        "cams" => {
            let w = g.main.world.as_ref().unwrap();
            for (i, c) in w.cameras.iter().enumerate() {
                println!("{i} {:?} view={}", c, g.view_path(i).is_some());
            }
        }
        "sectors" => {
            let w = g.main.world.as_ref().unwrap();
            for row in 0..128 {
                let mut s = String::new();
                for col in 0..128 {
                    let r = w.sector_records(row * 128 + col);
                    let c = w.sector_cameras(row * 128 + col);
                    s.push(if c.is_empty() {
                        '.'
                    } else {
                        (b'a' + (r[0].height() / 10).min(25)) as char
                    });
                }
                println!("{row:3} {s}");
            }
        }
        "sector" => {
            let w = g.main.world.as_ref().unwrap();
            let col: usize = args[2].parse().unwrap();
            let row: usize = args[3].parse().unwrap();
            println!("{:?}", w.sector_range(row * 128 + col));
            for r in w.sector_records(row * 128 + col) {
                println!("{:?}", r.0);
            }
        }
        _ => {}
    }
}
