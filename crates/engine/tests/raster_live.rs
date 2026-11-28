//! Bit-exact check of the rasteriser port against a live frame (docs/re/02 "Verification"):
//! the 43 hero parts dumped from DOSBox at the first frame of player control in view 45 are drawn
//! over view 45 and compared with the dumped z-buffer and the VRAM page drawn last.
//! Skipped when the dumps (re/work/raster-check) or the ISO are absent.
use ecstatica_engine::assets::ShadeMap;
use ecstatica_engine::fixed::Atan;
use ecstatica_engine::raster::{
    draw_part, ellipse_setup, view_matrix_for_part, Frame, IView, PartIn, Tables,
};

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn view45_frame_is_bit_exact() {
    let dir = root().join("re/work/raster-check");
    let (Ok(parts), Ok(zbuf), Ok(vram), Ok(iso)) = (
        std::fs::read(dir.join("parts_2bf270.bin")),
        std::fs::read(dir.join("zbuf_4e178.bin")),
        std::fs::read(dir.join("vram_page0.bin")),
        std::fs::read(root().join("game/ecstatica.iso")),
    ) else {
        eprintln!("raster dumps / ISO missing: skipped");
        return;
    };
    let disc = ecstatica_formats::Game::new(&iso[..]).unwrap();
    let base = 0x2bf270usize;
    let w = |a: usize| i16::from_le_bytes([parts[a - base], parts[a - base + 1]]) as i64;
    let d = |a: usize| u32::from_le_bytes(parts[a - base..a - base + 4].try_into().unwrap()) as usize;
    let world = disc.main.world.as_ref().unwrap();
    let cam = world.cameras[45];
    let iv = IView::from_camera(&cam);
    assert_eq!(iv.f, 0x3de000, "F of camera 45");
    assert_eq!(iv.ang, [0xfd00, 0x2d00, 0x0100], "CamAng of camera 45");
    let shade = ShadeMap::parse(disc.iso.file("SHADEMAP.DAT").unwrap()).unwrap();
    let mappal = ecstatica_engine::assets::build_map_palette();
    let light = ecstatica_engine::assets::build_light_table();
    let atan = Atan::new();
    // the exact atan tables, when dumped
    if let Ok(a) = std::fs::read(dir.join("atan.bin")) {
        for i in 0..256 {
            assert_eq!(atan.hi[i], a[i] as i8, "AtanHi[{i}]");
            assert_eq!(atan.lo[i], a[512 + i] as i8, "AtanLo[{i}]");
        }
    }
    let t = Tables { shade: &shade, mappal: &mappal, light: &light, atan: &atan };
    let view = ecstatica_formats::image::decode_view(disc.iso.file("VIEWS/0045.RAW").unwrap()).unwrap();
    let mut fb = Frame::new();
    fb.load(&view.colour, &view.depth);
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
        // intermediate values against the stored ones
        let (rmax, nn) = part.norm();
        assert_eq!(rmax, w(p + 0xd0), "rmax part {n}");
        assert_eq!(nn, [w(p + 0xd2), w(p + 0xd4), w(p + 0xd6)], "n part {n}");
        let mv = view_matrix_for_part(&part.m, iv.ang);
        assert_eq!(mv, core::array::from_fn(|i| w(p + 0x32 + 2 * i)), "Mv part {n}");
        let v = iv.to_cam(part.centre);
        if v[2] >= 0x80 {
            assert_eq!([v[0], v[1]], [w(p + 0x126), w(p + 0x128)], "camera-space centre part {n}");
            let s = ellipse_setup(&atan, &mv, nn, rmax, v[0], v[1], v[2]);
            if part.flags & 1 == 0 {
                assert_eq!(
                    [s.rx, s.ry, s.sh, s.dzdx, s.dzdy, s.zr],
                    [w(p + 0xd8), w(p + 0xda), w(p + 0xdc), w(p + 0x120), w(p + 0x122), w(p + 0x124)],
                    "setup part {n}"
                );
            }
        }
        draw_part(&mut fb, &t, &iv, &part);
        p = d(p + 0x4c);
        n += 1;
    }
    assert_eq!(n, 43, "hero parts");
    let zdiff = (0..64000)
        .filter(|&i| fb.depth[i] != i16::from_le_bytes([zbuf[2 * i], zbuf[2 * i + 1]]))
        .count();
    let cdiff = (0..64000).filter(|&i| fb.colour[i] != vram[i]).count();
    assert_eq!((cdiff, zdiff), (0, 0), "colour / z mismatches out of 64000");
}
