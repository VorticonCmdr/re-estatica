//! Unit tests of the enhanced renderer (synthetic inputs, no disc needed).
use super::*;
use crate::assets::{build_light_table, ShadeMap};
use crate::camera::View;
use crate::enhance::Setting;
use crate::math::I3;
use ecstatica_formats::fant::Camera;

fn view() -> View {
    View::from_camera(&Camera { x: 0, y: -400, z: -3000, ax: 1024, ay: 0, az: 0, f: 700 })
}

fn pal() -> [u32; 256] {
    let mut p = [0u32; 256];
    for (i, v) in p.iter_mut().enumerate() {
        let i = i as u32;
        *v = 0xff00_0000 | (i * 7 % 256) << 16 | (i * 3 % 256) << 8 | i;
    }
    p
}

fn backdrop() -> (Vec<u8>, Vec<u16>) {
    // floor-like depth increasing upwards, a near "pillar" occluder at x 150..170
    let mut c = vec![0u8; PIXELS];
    let mut d = vec![0u16; PIXELS];
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let i = y * WIDTH + x;
            c[i] = ((x / 8 + y / 8) % 200) as u8;
            d[i] = if (150..170).contains(&x) { 1500 } else if y < 60 { 0x7fff } else { (9000 - 30 * y) as u16 };
        }
    }
    (c, d)
}

fn part(thing: u16, centre: V3, half: V3, colour: u8, flags: u16) -> DrawPart {
    DrawPart { thing, m: I3, centre, half, colour, flags }
}

/// A small actor plus parts crossing every screen edge, one huge, one degenerate, one behind the
/// camera, one box, a lighten part and a triangle.
fn list() -> DrawList {
    let mut l = DrawList { things: 3, ..DrawList::default() };
    for k in 0..6 {
        l.parts.push(part(0, [0.0, -100.0 * k as f32, 1000.0], [60.0, 80.0, 50.0], (k * 3 % 16) as u8, 0));
    }
    l.parts.push(part(0, [40.0, -250.0, 950.0], [30.0, 30.0, 30.0], 7, 2));
    l.parts.push(part(0, [-90.0, -150.0, 1000.0], [25.0, 25.0, 60.0], 9, 1));
    for (x, y) in [(-2600.0, -300.0), (2600.0, -300.0), (0.0, -2300.0), (0.0, 1500.0)] {
        l.parts.push(part(1, [x, y, 2000.0], [300.0, 200.0, 250.0], 11, 0));
    }
    l.parts.push(part(2, [0.0, -400.0, -2700.0], [3000.0, 3000.0, 3000.0], 5, 0));
    l.parts.push(part(2, [10.0, -300.0, -2000.0], [0.0, 0.0, 0.0], 5, 0));
    l.parts.push(part(2, [10.0, -300.0, -9000.0], [50.0, 50.0, 50.0], 5, 0));
    l.parts.push(part(2, [0.0, -400.0, -2960.0], [500.0, 500.0, 500.0], 5, 0));
    l.tris.push(DrawTri { thing: 0, p: [Some([-200.0, 0.0, 900.0]), Some([200.0, 0.0, 900.0]), Some([0.0, -300.0, 900.0])], flags: 1, front: 3, back: 4 });
    l.tris.push(DrawTri { thing: 0, p: [Some([0.0; 3]), None, Some([1.0; 3])], flags: 0, front: 3, back: 4 });
    l
}

fn enh(pairs: &[(Setting, i32)]) -> Enhancements {
    let mut e = Enhancements::default();
    for &(s, v) in pairs {
        e.set(s, v);
    }
    e
}

fn all_on(scale: i32, scaler: i32) -> Enhancements {
    use Setting::*;
    enh(&[(RenderScale, scale), (TruePerspective, 1), (SmoothShading, 2), (RealLighting, 1), (SoftBlend, 2), (Shadows, 2), (AmbientOcclusion, 1), (MaxDetail, 1), (BackdropScaler, scaler)])
}

fn render(r: &mut Renderer, e: &Enhancements, with_backdrop: bool) -> Vec<u32> {
    let (c, d) = backdrop();
    let v = view();
    let p = pal();
    let sm = ShadeMap::synthetic();
    let lt = build_light_table();
    let inp = Inputs { view: &v, backdrop: with_backdrop.then_some(Backdrop { cam: 7, colour: &c, depth: &d }), pal32: &p, shade: &sm, light: &lt };
    let mut out = Vec::new();
    r.render(&mut out, &inp, &list(), e);
    out
}

#[test]
fn defaults_are_inactive() {
    assert!(!active(&Enhancements::default()));
    assert_eq!(scale_of(&Enhancements::default()), 1);
    // the scaler alone and MaxDetail alone do not switch to the enhanced renderer
    assert!(!active(&enh(&[(Setting::BackdropScaler, 2), (Setting::MaxDetail, 1)])));
    for s in [Setting::RenderScale, Setting::TruePerspective, Setting::SmoothShading, Setting::RealLighting, Setting::SoftBlend, Setting::Shadows, Setting::AmbientOcclusion] {
        assert!(active(&enh(&[(s, 1)])), "{s:?}");
    }
}

#[test]
fn frame_size_per_scale() {
    for sc in 0..=3 {
        let mut r = Renderer::new();
        let e = enh(&[(Setting::RenderScale, sc), (Setting::RealLighting, 1)]);
        let out = render(&mut r, &e, true);
        let s = sc as usize + 1;
        assert_eq!(out.len(), PIXELS * s * s, "scale {s}");
    }
}

#[test]
fn deterministic_and_repeatable() {
    for sc in [0, 1, 3] {
        for scaler in 0..=3 {
            let e = all_on(sc, scaler);
            let mut r1 = Renderer::new();
            let a = render(&mut r1, &e, true);
            // same renderer again (cached backdrop, dirty-row restore) and a fresh one
            let b = render(&mut r1, &e, true);
            let mut r2 = Renderer::new();
            let c = render(&mut r2, &e, true);
            assert!(a == b && a == c, "scale {sc} scaler {scaler}");
        }
    }
}

#[test]
fn every_setting_alone_and_edges_do_not_panic() {
    let mut r = Renderer::new();
    for s in Setting::ALL.iter().copied().filter(|s| (*s as u32) <= 9) {
        for v in 0..=s.max() {
            for sc in [0, 3] {
                let mut e = enh(&[(s, v)]);
                e.set(Setting::RenderScale, sc.max(e.render_scale));
                let out = render(&mut r, &e, true);
                assert!(out.iter().all(|p| p >> 24 == 0xff));
                render(&mut r, &e, false);
            }
        }
    }
}

#[test]
fn characters_draw_and_respect_backdrop_depth() {
    let mut r = Renderer::new();
    let e = enh(&[(Setting::RenderScale, 1)]);
    let mut empty = Renderer::new();
    let (c, d) = backdrop();
    let v = view();
    let p = pal();
    let sm = ShadeMap::synthetic();
    let lt = build_light_table();
    let inp = Inputs { view: &v, backdrop: Some(Backdrop { cam: 7, colour: &c, depth: &d }), pal32: &p, shade: &sm, light: &lt };
    let mut bare = Vec::new();
    empty.render(&mut bare, &inp, &DrawList::default(), &e);
    let drawn = render(&mut r, &e, true);
    assert_eq!(bare.len(), drawn.len());
    let changed = bare.iter().zip(&drawn).filter(|(a, b)| a != b).count();
    assert!(changed > 1000, "{changed}");
    // the near pillar (x 150..170 at 2×) hides parts behind it except the lighten pass
    let w = 640;
    let pillar_changed = (0..400).filter(|&y| (310..330).any(|x| bare[y * w + x] != drawn[y * w + x])).count();
    assert!(pillar_changed < 40, "{pillar_changed}");
}

#[test]
fn overlay_is_composited_at_integer_scale() {
    let mut r = Renderer::new();
    let mut col = vec![0u8; PIXELS];
    let mut mask = vec![0u8; PIXELS];
    col[10 * WIDTH + 20] = 200;
    mask[10 * WIDTH + 20] = 1;
    r.set_overlay(&col, &mask);
    let out = render(&mut r, &enh(&[(Setting::RenderScale, 2)]), true);
    let w = 960;
    let want = pal()[200];
    for y in 30..33 {
        for x in 60..63 {
            assert_eq!(out[y * w + x], want);
        }
    }
}

#[test]
fn true_perspective_matches_weak_for_distant_parts() {
    // a sphere far from the camera: silhouettes of both models agree to within a pixel
    let v = View::from_camera(&Camera { x: 0, y: 0, z: 0, ax: 0, ay: 0, az: 0, f: 700 });
    let p = pal();
    let sm = ShadeMap::synthetic();
    let lt = build_light_table();
    let inp = Inputs { view: &v, backdrop: None, pal32: &p, shade: &sm, light: &lt };
    let mut l = DrawList { things: 1, ..DrawList::default() };
    l.parts.push(part(0, [900.0, 300.0, 8000.0], [120.0, 200.0, 90.0], 13, 0));
    let count = |persp: i32| {
        let mut r = Renderer::new();
        let mut out = Vec::new();
        r.render(&mut out, &inp, &l, &enh(&[(Setting::RenderScale, 3), (Setting::TruePerspective, persp)]));
        let bg = out[0];
        let px: Vec<usize> = (0..out.len()).filter(|&i| out[i] != bg).collect();
        let (xs, ys): (Vec<usize>, Vec<usize>) = px.iter().map(|&i| (i % 1280, i / 1280)).unzip();
        (*xs.iter().min().unwrap(), *xs.iter().max().unwrap(), *ys.iter().min().unwrap(), *ys.iter().max().unwrap())
    };
    let (a, b) = (count(0), count(1));
    // ≤ 1 original pixel = 4 output pixels
    assert!((a.0 as i32 - b.0 as i32).abs() <= 4 && (a.1 as i32 - b.1 as i32).abs() <= 4, "{a:?} {b:?}");
    assert!((a.2 as i32 - b.2 as i32).abs() <= 4 && (a.3 as i32 - b.3 as i32).abs() <= 4, "{a:?} {b:?}");
}
