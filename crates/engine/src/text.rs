//! Subtitles and title graphics drawn over the game picture (docs/re/10-frontend-save.md rev 4).
//!
//! * `Subtitle n "text"` (0x30a0a, renderer 0x174fb): line n occupies y = 10·n … 10·n+9 from
//!   x = (320 − 6·len − 2)/2, an opaque box: column x and the last column background, 6 columns
//!   per character, row 10n background, glyph rows 10n+1 … 10n+8, row 10n+9 background. Colour c
//!   (the speaker's THING_FLAGS c, 6 without one): c odd → fg 16c+8, bg 16(c−1)+2; c even →
//!   fg 16c+15, bg 16c. Font: the executable's 115 glyphs of 6×8 (VA 0x45db8, `font6x8.txt`).
//!   Lines are erased by ClearSubtitles, a view load, NewGame, or 140 BIOS ticks after the last
//!   Subtitle.
//! * `PutGraphic x y "name"`: `GRAPHICS/NAME.RAW`, left/top = (x − w/2, y − h/2), 0xff
//!   transparent, frontmost. Graphics stay in the background buffer until the next view load.
use crate::{HEIGHT, WIDTH};

pub const ADVANCE: i32 = 6;
pub const ROW_H: i32 = 10;
/// BIOS ticks after the last Subtitle when all lines are erased (0x16b48).
pub const SUBTITLE_TICKS: u64 = 140;

const FONT_TXT: &str = include_str!("font6x8.txt");

/// The 115 glyphs, 8 rows of 6 bits each (bit 5 = leftmost column).
pub struct Font {
    glyphs: Vec<[u8; 8]>,
}

impl Default for Font {
    fn default() -> Self {
        Font::new()
    }
}

impl Font {
    pub fn new() -> Font {
        let mut glyphs: Vec<[u8; 8]> = Vec::new();
        let mut cur: Option<([u8; 8], usize)> = None;
        for line in FONT_TXT.lines() {
            if line.starts_with("glyph") {
                if let Some((g, _)) = cur.take() {
                    glyphs.push(g);
                }
                cur = Some(([0; 8], 0));
            } else if let Some((g, row)) = cur.as_mut() {
                if *row < 8 && line.len() >= 6 && line.bytes().all(|b| b == b'#' || b == b'.') {
                    for (k, ch) in line.bytes().take(6).enumerate() {
                        if ch == b'#' {
                            g[*row] |= 0x20 >> k;
                        }
                    }
                    *row += 1;
                }
            }
        }
        if let Some((g, _)) = cur {
            glyphs.push(g);
        }
        Font { glyphs }
    }

    pub fn len(&self) -> usize {
        self.glyphs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.glyphs.is_empty()
    }

    /// Character → glyph index (docs/re/10): 0x20–0x7e → c − 0x20, then the accented letters by
    /// their DOS byte (or the same letter as Unicode, for the translation tables); 0x66 otherwise.
    pub fn index(c: char) -> usize {
        match c {
            ' '..='~' => c as usize - 0x20,
            'ß' => 0x5f,
            'Ä' => 0x60,
            'Ö' => 0x61,
            'Ü' => 0x62,
            'ä' | '\u{84}' => 0x63,
            'ö' | '\u{94}' => 0x64,
            'ü' | '\u{81}' => 0x65,
            'à' | '\u{85}' => 0x67,
            'â' | '\u{83}' => 0x68,
            'é' | '\u{82}' => 0x69,
            'è' | '\u{8a}' => 0x6a,
            'ê' | '\u{88}' => 0x6b,
            'î' | '\u{8c}' => 0x6c,
            'ô' | '\u{93}' => 0x6d,
            'ù' | '\u{97}' => 0x6e,
            'û' | '\u{96}' => 0x6f,
            'ç' | '\u{87}' => 0x70,
            'ï' | '\u{8b}' => 0x71,
            'Ç' | '\u{80}' => 0x72,
            _ => 0x66,
        }
    }

    pub fn glyph(&self, c: char) -> [u8; 8] {
        self.glyphs.get(Font::index(c)).copied().unwrap_or([0; 8])
    }
}

/// Subtitle colour c → (foreground, background) palette indices.
pub fn subtitle_colours(c: i32) -> (u8, u8) {
    if c & 1 != 0 {
        ((16 * c + 8) as u8, (16 * (c - 1) + 2) as u8)
    } else {
        ((16 * c + 15) as u8, (16 * c) as u8)
    }
}

/// A still placed by PutGraphic.
#[derive(Clone, Debug)]
pub struct Graphic {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub w: usize,
    pub h: usize,
    pub pixels: Vec<u8>,
}

/// One subtitle line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub row: i32,
    pub text: String,
    pub colour: i32,
}

/// Subtitle lines and title graphics currently on screen.
#[derive(Clone, Debug, Default)]
pub struct Overlay {
    pub lines: Vec<Line>,
    pub graphics: Vec<Graphic>,
    /// BIOS tick of the last Subtitle.
    pub last_subtitle: u64,
}

impl Overlay {
    /// Subtitle n "text": line n := text (a new subtitle replaces the line).
    pub fn subtitle(&mut self, row: i32, text: &str, colour: i32, now: u64) {
        self.lines.retain(|l| l.row != row);
        self.lines.push(Line { row, text: text.to_string(), colour });
        self.last_subtitle = now;
    }

    pub fn clear_subtitles(&mut self) {
        self.lines.clear();
    }

    /// Erase the lines 140 BIOS ticks after the last Subtitle.
    pub fn expire(&mut self, now: u64) {
        if !self.lines.is_empty() && now.saturating_sub(self.last_subtitle) >= SUBTITLE_TICKS {
            self.lines.clear();
        }
    }

    pub fn put_graphic(&mut self, g: Graphic) {
        self.graphics.retain(|o| !o.name.eq_ignore_ascii_case(&g.name));
        self.graphics.push(g);
    }

    pub fn clear_graphic(&mut self, name: &str) {
        self.graphics.retain(|o| !o.name.eq_ignore_ascii_case(name));
    }

    /// Draw graphics and subtitle boxes into the palettised colour plane.
    pub fn draw(&self, colour: &mut [u8], font: &Font) {
        let mut put = |x: i32, y: i32, c: u8| {
            if (0..WIDTH as i32).contains(&x) && (0..HEIGHT as i32).contains(&y) {
                colour[y as usize * WIDTH + x as usize] = c;
            }
        };
        for g in &self.graphics {
            let x0 = g.x - g.w as i32 / 2;
            let y0 = g.y - g.h as i32 / 2;
            for yy in 0..g.h {
                for xx in 0..g.w {
                    let c = g.pixels.get(yy * g.w + xx).copied().unwrap_or(255);
                    if c != 255 {
                        put(x0 + xx as i32, y0 + yy as i32, c);
                    }
                }
            }
        }
        for l in &self.lines {
            let n = l.text.chars().count() as i32;
            let x = (WIDTH as i32 - ADVANCE * n - 2) / 2;
            let y = l.row * ROW_H;
            let (fg, bg) = subtitle_colours(l.colour);
            for yy in 0..ROW_H {
                for xx in 0..ADVANCE * n + 2 {
                    put(x + xx, y + yy, bg);
                }
            }
            for (k, ch) in l.text.chars().enumerate() {
                let g = font.glyph(ch);
                for (r, bits) in g.iter().enumerate() {
                    for col in 0..6 {
                        if bits & (0x20 >> col) != 0 {
                            put(x + 1 + ADVANCE * k as i32 + col, y + 1 + r as i32, fg);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn font_loads_115_glyphs() {
        let f = Font::new();
        assert_eq!(f.len(), 115);
        assert_eq!(f.glyph(' '), [0; 8]);
        assert_ne!(f.glyph('A'), [0; 8]);
        assert_eq!(Font::index('é'), 0x69);
        // rows whose first pixel is set (here the top of 'W' and 'S') are glyph rows, not comments
        assert_eq!(f.glyph('S')[1], 0b100000);
        assert_eq!(f.glyph('W')[0], 0b100010);
        assert_eq!(Font::index('\u{263a}'), 0x66);
    }
    #[test]
    fn layout_matches_the_documented_box() {
        // docs/re/10, verified live: Subtitle 18, 33 chars, colour 2 → x = 60, rows 180–189,
        // first glyph column 61, bg 32, fg 47
        assert_eq!(subtitle_colours(2), (47, 32));
        let mut o = Overlay::default();
        o.subtitle(18, &"x".repeat(33), 2, 0);
        let mut c = vec![0u8; WIDTH * HEIGHT];
        o.draw(&mut c, &Font::new());
        assert_eq!(c[180 * WIDTH + 60], 32);
        assert_eq!(c[180 * WIDTH + 59], 0);
        assert_eq!(c[189 * WIDTH + 60 + 6 * 33 + 1], 32);
        assert!((181..189).any(|y| (61..67).any(|x| c[y * WIDTH + x] == 47)));
        o.subtitle(18, "replaced", 3, 10);
        assert_eq!(o.lines.len(), 1);
        o.expire(149);
        assert_eq!(o.lines.len(), 1);
        o.expire(150);
        assert!(o.lines.is_empty());
        o.subtitle(99, "off screen", 6, 0);
        o.draw(&mut c, &Font::new());
    }
}
