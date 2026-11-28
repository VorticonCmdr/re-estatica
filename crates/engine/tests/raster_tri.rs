//! Bit-exact checks of DrawBox / DrawTriangle against the rev-5 live dump sets
//! (docs/re/02 "rev 5 — DrawBox / DrawTriangle verified live", `re/work/raster-check/tri/`):
//! * view224_bridge: every static thing's parts (bridge = 10 box parts, horse, gourde) drawn over
//!   view 224 = VRAM page 2 (background layer) and the background z-buffer 0x6d578;
//! * view46_closeup / view46_side: the hero's 43 ellipsoids + its 5 face triangles over view 46 =
//!   the drawn VRAM page and z-buffer (the triangles are hidden behind the head: negative z test).
//!
//! Skipped when the dumps or the ISO are absent.
use ecstatica_engine::assets::ShadeMap;
use ecstatica_engine::fixed::Atan;
use ecstatica_engine::raster::{draw_part, draw_triangle, Frame, IView, PartIn, Tables};

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct Ctx {
    iso: Vec<u8>,
}

impl Ctx {
    fn new() -> Option<Ctx> {
        Some(Ctx { iso: std::fs::read(root().join("game/ecstatica.iso")).ok()? })
    }
    fn run(&self, view: usize, f: impl FnOnce(&Tables, IView, &mut Frame)) -> Frame {
        let disc = ecstatica_formats::Game::new(&self.iso[..]).unwrap();
        let world = disc.main.world.as_ref().unwrap();
        let iv = IView::from_camera(&world.cameras[view]);
        let shade = ShadeMap::parse(disc.iso.file("SHADEMAP.DAT").unwrap()).unwrap();
        let mappal = ecstatica_engine::assets::build_map_palette();
        let light = ecstatica_engine::assets::build_light_table();
        let atan = Atan::new();
        let t = Tables { shade: &shade, mappal: &mappal, light: &light, atan: &atan };
        let v = ecstatica_formats::image::decode_view(disc.iso.file(&format!("VIEWS/{view:04}.RAW")).unwrap()).unwrap();
        let mut fb = Frame::new();
        fb.load(&v.colour, &v.depth);
        f(&t, iv, &mut fb);
        fb
    }
}

fn compare(fb: &Frame, colour: &[u8], z: &[u8]) -> (usize, usize) {
    let c = (0..64000).filter(|&i| fb.colour[i] != colour[i]).count();
    let d = (0..64000).filter(|&i| fb.depth[i] != i16::from_le_bytes([z[2 * i], z[2 * i + 1]])).count();
    (c, d)
}

// ── a minimal JSON reader for scene.json (objects, arrays, integers, strings) ──
#[derive(Debug, Clone)]
enum J {
    N(i64),
    S(String),
    A(Vec<J>),
    O(Vec<(String, J)>),
}

impl J {
    fn get(&self, k: &str) -> &J {
        match self {
            J::O(v) => v.iter().find(|(n, _)| n == k).map(|(_, x)| x).expect(k),
            _ => panic!("not an object"),
        }
    }
    fn n(&self) -> i64 {
        match self {
            J::N(n) => *n,
            _ => panic!("not a number"),
        }
    }
    fn arr(&self) -> &[J] {
        match self {
            J::A(v) => v,
            _ => panic!("not an array"),
        }
    }
    fn ints(&self) -> Vec<i64> {
        self.arr().iter().map(J::n).collect()
    }
}

fn parse(s: &[u8], p: &mut usize) -> J {
    let ws = |p: &mut usize| {
        while *p < s.len() && (s[*p] as char).is_whitespace() {
            *p += 1;
        }
    };
    ws(p);
    match s[*p] {
        b'{' => {
            *p += 1;
            let mut v = Vec::new();
            loop {
                ws(p);
                if s[*p] == b'}' {
                    *p += 1;
                    return J::O(v);
                }
                let J::S(k) = parse(s, p) else { panic!("key") };
                ws(p);
                *p += 1; // ':'
                let x = parse(s, p);
                v.push((k, x));
                ws(p);
                if s[*p] == b',' {
                    *p += 1;
                }
            }
        }
        b'[' => {
            *p += 1;
            let mut v = Vec::new();
            loop {
                ws(p);
                if s[*p] == b']' {
                    *p += 1;
                    return J::A(v);
                }
                v.push(parse(s, p));
                ws(p);
                if s[*p] == b',' {
                    *p += 1;
                }
            }
        }
        b'"' => {
            *p += 1;
            let st = *p;
            while s[*p] != b'"' {
                *p += 1;
            }
            *p += 1;
            J::S(String::from_utf8_lossy(&s[st..*p - 1]).into_owned())
        }
        _ => {
            let st = *p;
            while *p < s.len() && (s[*p] == b'-' || s[*p].is_ascii_digit()) {
                *p += 1;
            }
            J::N(std::str::from_utf8(&s[st..*p]).unwrap().parse().unwrap())
        }
    }
}

#[test]
fn view224_bridge_boxes_are_bit_exact() {
    let dir = root().join("re/work/raster-check/tri/view224_bridge");
    let (Some(ctx), Ok(json), Ok(page2), Ok(zbg)) = (
        Ctx::new(),
        std::fs::read(dir.join("scene.json")),
        std::fs::read(dir.join("vram_page2.bin")),
        std::fs::read(dir.join("zbuf_bg_6d578.bin")),
    ) else {
        eprintln!("dump set / ISO missing: skipped");
        return;
    };
    let scene = parse(&json, &mut 0);
    assert_eq!(scene.get("view").n(), 224);
    let mut boxes = 0;
    let fb = ctx.run(224, |t, iv, fb| {
        assert_eq!(iv.f, scene.get("F").n(), "F of camera 224");
        assert_eq!(iv.pos.to_vec(), scene.get("cam_pos").ints(), "CamPos");
        for th in scene.get("things").arr() {
            if th.get("flags").n() & 0x400 == 0 {
                continue; // only static things are in the background layer
            }
            for q in th.get("parts").arr() {
                let flags = q.get("flags").n() as u16;
                if flags & 0x400 != 0 {
                    continue;
                }
                let m = q.get("M").ints();
                let c = q.get("centreW").ints();
                let v1 = q.get("v1").ints();
                let part = PartIn {
                    m: core::array::from_fn(|i| m[i]),
                    centre: [c[0], c[1], c[2]],
                    v1: [v1[0] & 0xffff, v1[1] & 0xffff, v1[2] & 0xffff],
                    colour: q.get("colour").n() as u8,
                    flags,
                };
                boxes += (flags & 1) as usize;
                draw_part(fb, t, &iv, &part);
            }
        }
    });
    assert!(boxes >= 10, "bridge box parts drawn: {boxes}");
    assert_eq!(compare(&fb, &page2, &zbg), (0, 0), "page 2 / background z mismatches");
}

fn hero_closeup(name: &str) {
    let dir = root().join("re/work/raster-check/tri").join(name);
    let (Some(ctx), Ok(parts), Ok(mem), Ok(vram), Ok(zbuf), Ok(meta)) = (
        Ctx::new(),
        std::fs::read(dir.join("parts_2bf270.bin")),
        std::fs::read(dir.join("mem_410000.bin")),
        std::fs::read(dir.join("vram_page1.bin")),
        std::fs::read(dir.join("zbuf_4e178.bin")),
        std::fs::read(dir.join("meta.json")),
    ) else {
        eprintln!("dump set / ISO missing: skipped");
        return;
    };
    let meta = parse(&meta, &mut 0);
    let hex = |j: &J| match j {
        J::S(s) => i64::from_str_radix(s.trim_start_matches("0x"), 16).unwrap(),
        J::N(n) => *n,
        _ => panic!(),
    };
    assert_eq!(meta.get("drawn_page").n(), 1);
    let base = 0x2bf270usize;
    let w = |a: usize| i16::from_le_bytes([parts[a - base], parts[a - base + 1]]) as i64;
    let d = |a: usize| u32::from_le_bytes(parts[a - base..a - base + 4].try_into().unwrap()) as usize;
    let mw = |a: usize| i16::from_le_bytes([mem[a - 0x410000], mem[a - 0x410000 + 1]]) as i64;
    let md = |a: usize| u32::from_le_bytes(mem[a - 0x410000..a - 0x410000 + 4].try_into().unwrap()) as usize;
    let mut tris = 0;
    let fb = ctx.run(46, |t, iv, fb| {
        assert_eq!(iv.f, hex(meta.get("F")), "F of camera 46");
        let mut p = base;
        let mut n = 0;
        while p != 0 && n < 100 {
            let part = PartIn {
                m: core::array::from_fn(|i| w(p + 6 + 2 * i)),
                centre: [w(p + 0x80), w(p + 0x82), w(p + 0x84)],
                v1: [w(p + 0x68) & 0xffff, w(p + 0x6a) & 0xffff, w(p + 0x6c) & 0xffff],
                colour: w(p + 0xcc) as u8,
                flags: w(p + 2) as u16,
            };
            draw_part(fb, t, &iv, &part);
            p = d(p + 0x4c);
            n += 1;
        }
        assert_eq!(n, 43, "hero parts");
        // the hero's triangle list: points' screen coordinates at point +0x16/+0x18/+0x1a
        let mut tr = hex(meta.get("tri_list")) as usize;
        while tr != 0 && tris < 64 {
            let pt = |o: usize| {
                let q = md(tr + o);
                [mw(q + 0x16), mw(q + 0x18), mw(q + 0x1a)]
            };
            draw_triangle(
                fb,
                t,
                pt(4),
                pt(8),
                pt(0xc),
                mw(tr + 2) as u16,
                mw(tr + 0x10) as u8,
                mw(tr + 0x12) as u8,
            );
            tris += 1;
            tr = md(tr + 0x1a);
        }
    });
    assert_eq!(tris, 5, "hero face triangles");
    assert_eq!(compare(&fb, &vram, &zbuf), (0, 0), "{name}: colour / z mismatches");
}

#[test]
fn view46_closeup_is_bit_exact() {
    hero_closeup("view46_closeup");
}

#[test]
fn view46_side_is_bit_exact() {
    hero_closeup("view46_side");
}
