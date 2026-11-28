//! Disc-backed resources: palette, shading tables, decoded views (LRU), sounds.
use ecstatica_formats::fant::World;
use ecstatica_formats::image::decode_view;
use ecstatica_formats::Game as Disc;

/// Number of decoded views kept in memory.
pub const VIEW_CACHE: usize = 6;

/// SHADEMAP.DAT: 128×128 records (docs/re/02-ellipsoid-raster.md). Row = screen x, column = screen y.
pub struct ShadeMap {
    /// Lightness 0..127, bit 7 = outside the unit disc.
    pub shade: Vec<u8>,
    /// Depth profile ≈ −32767·√(1−r²) (32767 outside).
    pub prof: Vec<i16>,
}

impl ShadeMap {
    pub fn parse(b: &[u8]) -> Option<ShadeMap> {
        if b.len() < 128 * 128 * 3 {
            return None;
        }
        let mut shade = vec![0u8; 16384];
        let mut prof = vec![0i16; 16384];
        for i in 0..16384 {
            shade[i] = b[i * 3];
            prof[i] = i16::from_be_bytes([b[i * 3 + 1], b[i * 3 + 2]]);
        }
        Some(ShadeMap { shade, prof })
    }

    /// Analytic fallback (sphere lit from the upper left) when the file is missing.
    pub fn synthetic() -> ShadeMap {
        let mut shade = vec![0x80u8; 16384];
        let mut prof = vec![32767i16; 16384];
        for r in 0..128 {
            for c in 0..128 {
                let u = (r as f32 + 0.5) / 64.0 - 1.0;
                let v = (c as f32 + 0.5) / 64.0 - 1.0;
                let q = u * u + v * v;
                if q < 1.0 {
                    let w = (1.0 - q).sqrt();
                    let l = (-0.45 * u - 0.45 * v + 0.77 * w).max(0.0);
                    shade[r * 128 + c] = (10.0 + 78.0 * l).min(88.0) as u8;
                    prof[r * 128 + c] = (-32767.0 * w) as i16;
                }
            }
        }
        ShadeMap { shade, prof }
    }
}

/// (ramp, bias) per part colour, as built by InitTrigTables (docs/re/02: colour 15 is ramp 7 / bias 0).
pub const COLOUR_RAMP: [(u8, i32); 16] = [
    (0, 0),
    (1, 80),
    (1, 48),
    (1, 0),
    (2, 48),
    (2, 0),
    (3, 48),
    (3, 0),
    (4, 48),
    (4, 0),
    (5, 48),
    (5, 0),
    (6, 48),
    (6, 0),
    (7, 48),
    (7, 0),
];

/// MAPPAL[colour][lightness] → palette index (out-of-range lightness → index 0, as in the original).
pub fn build_map_palette() -> Vec<u8> {
    let mut m = vec![0u8; 16 * 128];
    for (c, &(ramp, bias)) in COLOUR_RAMP.iter().enumerate() {
        for s in 0..128i32 {
            let t = s / 2 + 63 - bias;
            if (0..=127).contains(&t) {
                m[c * 128 + s as usize] = (ramp as i32 * 32 + (t >> 2)) as u8;
            }
        }
    }
    m
}

/// "Lighten" table used by part flag 0x0002 (docs/re/02).
pub fn build_light_table() -> [u8; 256] {
    let mut t = [0u8; 256];
    for (i, v) in t.iter_mut().enumerate() {
        *v = if i == 0 {
            0x61
        } else if (i & 31) > 29 {
            ((i & 0xe0) + 31) as u8
        } else {
            (i + 2) as u8
        };
    }
    t
}

pub struct DecodedView {
    pub cam: usize,
    pub colour: Vec<u8>,
    pub depth: Vec<u16>,
    /// Section visibility bit set from the trailer (u16 LE count, then that many u16 LE words;
    /// bit k of word j = section 16·j + k, docs/re/01 "The view trailer").
    pub vis: Vec<u16>,
}

/// Parse the view trailer's section bit set (empty if absent / truncated).
pub fn parse_vis(trailer: &[u8]) -> Vec<u16> {
    let word = |i: usize| -> Option<u16> {
        Some(u16::from_le_bytes([*trailer.get(i)?, *trailer.get(i + 1)?]))
    };
    let Some(n) = word(0) else {
        return Vec::new();
    };
    (0..n as usize).map_while(|j| word(2 + 2 * j)).collect()
}

pub struct Assets {
    pub disc: Disc<Vec<u8>>,
    /// RGBA (0xAABBGGRR) per palette index.
    pub pal32: [u32; 256],
    pub shade: ShadeMap,
    pub mappal: Vec<u8>,
    pub light: [u8; 256],
    pub atan: crate::fixed::Atan,
    views: Vec<DecodedView>,
    sounds: Vec<Option<std::rc::Rc<SoundData>>>,
    sounds_loaded: Vec<bool>,
}

pub struct SoundData {
    pub rate: u32,
    pub samples: Vec<f32>,
    /// Header volume (percent; 100 = as recorded).
    pub volume: i32,
}

impl Assets {
    pub fn new(iso: Vec<u8>) -> Result<Assets, String> {
        let disc = Disc::new(iso).map_err(|e| format!("cannot read disc: {e}"))?;
        if disc.main.world.is_none() {
            return Err("CODE/ECSTATIC.FAN has no world block".into());
        }
        let mut pal32 = [0xff00_0000u32; 256];
        for (i, p) in pal32.iter_mut().enumerate() {
            let c = |k: usize| disc.palette.get(i * 3 + k).copied().unwrap_or(0) as u32;
            *p = 0xff00_0000 | c(2) << 16 | c(1) << 8 | c(0);
        }
        let shade = disc
            .iso
            .file("SHADEMAP.DAT")
            .and_then(ShadeMap::parse)
            .unwrap_or_else(ShadeMap::synthetic);
        let n_sounds = ecstatica_formats::ChunkKind::Sound.slots().1;
        Ok(Assets {
            disc,
            pal32,
            shade,
            mappal: build_map_palette(),
            light: build_light_table(),
            atan: crate::fixed::Atan::new(),
            views: Vec::new(),
            sounds: vec![None; n_sounds],
            sounds_loaded: vec![false; n_sounds],
        })
    }

    pub fn world(&self) -> &World {
        // Checked in `new`.
        self.disc.main.world.as_ref().expect("world block")
    }

    /// Does view `cam` exist on the disc?
    pub fn has_view(&self, cam: usize) -> bool {
        self.disc.view_path(cam).is_some()
    }

    /// Decoded view `cam` (LRU cache). `None` if missing or undecodable.
    pub fn view(&mut self, cam: usize) -> Option<&DecodedView> {
        if let Some(i) = self.views.iter().position(|v| v.cam == cam) {
            let v = self.views.remove(i);
            self.views.insert(0, v);
            return self.views.first();
        }
        let path = self.disc.view_path(cam)?;
        let bytes = self.disc.iso.file(&path)?;
        let v = decode_view(bytes).ok()?;
        if v.colour.len() != crate::PIXELS || v.depth.len() != crate::PIXELS {
            return None;
        }
        let vis = parse_vis(&v.trailer);
        self.views.insert(
            0,
            DecodedView {
                cam,
                colour: v.colour,
                depth: v.depth,
                vis,
            },
        );
        self.views.truncate(VIEW_CACHE);
        self.views.first()
    }

    /// View `cam` if it is already decoded (no LRU update, no decoding).
    pub fn cached_view(&self, cam: usize) -> Option<&DecodedView> {
        self.views.iter().find(|v| v.cam == cam)
    }

    /// Sound effect as f32 samples (cached).
    pub fn sound(&mut self, idx: usize) -> Option<std::rc::Rc<SoundData>> {
        if idx >= self.sounds.len() {
            return None;
        }
        if !self.sounds_loaded[idx] {
            self.sounds_loaded[idx] = true;
            self.sounds[idx] = self.disc.sound(idx).filter(|s| !s.is_empty()).map(|s| {
                std::rc::Rc::new(SoundData {
                    rate: s.rate.clamp(1000, 48000),
                    samples: s.to_f32(),
                    volume: s.info.volume as i32,
                })
            });
        }
        self.sounds[idx].clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn map_palette() {
        let m = build_map_palette();
        // colour 3 = ramp 1 bias 0: s=0 → t=63 → 32 + 15
        assert_eq!(m[3 * 128], 47);
        // colour 1 (bias 80): s=0 → t<0 → index 0
        assert_eq!(m[128], 0);
        assert_eq!(m[15 * 128 + 127], 7 * 32 + 31);
    }
}
