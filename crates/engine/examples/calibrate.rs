//! Evidence for the projection + floor model: unproject every (sub-sampled) backdrop pixel through
//! its camera (docs/re/01-projection.md), look up the floor that FindSection gives at that x/z, and
//! report how many "floor-like" pixels land on that floor plane `y = (128 − h)·128`.
//! `cargo run -p ecstatica-engine --release --example calibrate`
use ecstatica_engine::camera::View;
use ecstatica_engine::world::{find_section, floor_y};
use ecstatica_formats::image::decode_view;
use ecstatica_formats::Game;

fn main() {
    let iso = std::fs::read("game/ecstatica.iso").expect("game/ecstatica.iso");
    let g = Game::new(&iso[..]).unwrap();
    let w = g.main.world.as_ref().unwrap();
    let (mut views, mut total, mut within4, mut within32) = (0, 0usize, 0usize, 0usize);
    let mut errs = Vec::new();
    for (ci, c) in w.cameras.iter().enumerate() {
        let Some(bytes) = g.view_path(ci).and_then(|p| g.iso.file(&p)) else {
            continue;
        };
        let Ok(view) = decode_view(bytes) else {
            continue;
        };
        let v = View::from_camera(c);
        views += 1;
        for sy in (0..200).step_by(4) {
            for sx in (0..320).step_by(4) {
                let d = view.depth[sy * 320 + sx];
                if d >= 0x7ff0 || d == 0 {
                    continue;
                }
                let p = v.unproject(sx as f32 + 0.5, sy as f32 + 0.5, d as f32);
                // probe from slightly above the point so the floor below it is found
                let Some(r) = find_section(w, p[0], p[1] - 64.0, p[2]) else {
                    continue;
                };
                if r.camera() as usize != ci {
                    continue;
                }
                let e = (p[1] - floor_y(&r)).abs();
                if e > 256.0 {
                    continue; // walls, props, roofs: not floor pixels
                }
                total += 1;
                within4 += (e <= 4.0) as usize;
                within32 += (e <= 32.0) as usize;
                errs.push(e);
            }
        }
    }
    errs.sort_by(|a, b| a.total_cmp(b));
    println!("views {views}, floor-candidate pixels {total}");
    println!(
        "|unprojected y − floor_y| ≤ 4: {:.1}%   ≤ 32: {:.1}%   median {:.2}",
        100.0 * within4 as f64 / total as f64,
        100.0 * within32 as f64 / total as f64,
        errs[errs.len() / 2]
    );
}
