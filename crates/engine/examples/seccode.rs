//! Section code at a position under both index interpretations (debug).
use ecstatica_engine::world::{find_section_idx, section_code};
use ecstatica_formats::fant::NameKind;
fn main() {
    let a: Vec<f32> = std::env::args().skip(1).map(|s| s.parse().unwrap()).collect();
    let iso = std::fs::read("game/ecstatica.iso").unwrap();
    let g = ecstatica_formats::Game::new(&iso[..]).unwrap();
    let w = g.main.world.as_ref().unwrap();
    if let Ok(f) = std::env::var("SECCODE_FIND") {
        let f: usize = f.parse().unwrap();
        for sec in 0..128 * 128 {
            for (i, rec) in ecstatica_engine::world::cell_records(w, sec) {
                if section_code(&rec) == Some(f) {
                    let (x, z) = ecstatica_engine::world::sector_centre(sec % 128, sec / 128);
                    println!("cell ({},{}) centre {x},{z} rec {i} {:?}", sec % 128, sec / 128, rec.0);
                }
            }
        }
        return;
    }
    for p in a.chunks(3) {
        let Some(i) = find_section_idx(w, p[0], p[1], p[2]) else { println!("{p:?}: none"); continue };
        let r = w.section(i).unwrap();
        let c = section_code(&r);
        let by_name = c.map(|c| g.name(NameKind::Code, c as i32));
        let by_pos = c.and_then(|c| g.main.codes.get(c)).map(|k| g.name(NameKind::Code, k.name_idx as i32));
        println!("{p:?}: sec {i} rec {:?} code {:?} by_name {:?} by_pos {:?}", r.0, c, by_name, by_pos);
    }
}
// (usage 2) SECCODE_FIND=<code> lists the cells whose records carry that code.
