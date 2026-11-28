//! Debug aids drawn straight into the RGBA framebuffer: a tiny 3×5 bitmap font and text boxes.
use crate::{HEIGHT, WIDTH};

/// 3×5 glyphs, rows top→bottom, 3 bits per row (bit 2 = left).
fn glyph(c: char) -> [u8; 5] {
    match c.to_ascii_uppercase() {
        '0' => [7, 5, 5, 5, 7],
        '1' => [2, 6, 2, 2, 7],
        '2' => [7, 1, 7, 4, 7],
        '3' => [7, 1, 3, 1, 7],
        '4' => [5, 5, 7, 1, 1],
        '5' => [7, 4, 7, 1, 7],
        '6' => [7, 4, 7, 5, 7],
        '7' => [7, 1, 1, 2, 2],
        '8' => [7, 5, 7, 5, 7],
        '9' => [7, 5, 7, 1, 7],
        'A' => [2, 5, 7, 5, 5],
        'B' => [6, 5, 6, 5, 6],
        'C' => [3, 4, 4, 4, 3],
        'D' => [6, 5, 5, 5, 6],
        'E' => [7, 4, 6, 4, 7],
        'F' => [7, 4, 6, 4, 4],
        'G' => [3, 4, 5, 5, 3],
        'H' => [5, 5, 7, 5, 5],
        'I' => [7, 2, 2, 2, 7],
        'J' => [1, 1, 1, 5, 2],
        'K' => [5, 5, 6, 5, 5],
        'L' => [4, 4, 4, 4, 7],
        'M' => [5, 7, 7, 5, 5],
        'N' => [6, 5, 5, 5, 5],
        'O' => [2, 5, 5, 5, 2],
        'P' => [6, 5, 6, 4, 4],
        'Q' => [2, 5, 5, 6, 3],
        'R' => [6, 5, 6, 5, 5],
        'S' => [3, 4, 2, 1, 6],
        'T' => [7, 2, 2, 2, 2],
        'U' => [5, 5, 5, 5, 7],
        'V' => [5, 5, 5, 5, 2],
        'W' => [5, 5, 7, 7, 5],
        'X' => [5, 5, 2, 5, 5],
        'Y' => [5, 5, 2, 2, 2],
        'Z' => [7, 1, 2, 4, 7],
        '.' => [0, 0, 0, 0, 2],
        ',' => [0, 0, 0, 2, 4],
        ':' => [0, 2, 0, 2, 0],
        '-' => [0, 0, 7, 0, 0],
        '+' => [0, 2, 7, 2, 0],
        '=' => [0, 7, 0, 7, 0],
        '/' => [1, 1, 2, 4, 4],
        '(' => [1, 2, 2, 2, 1],
        ')' => [4, 2, 2, 2, 4],
        '%' => [5, 1, 2, 4, 5],
        '#' => [5, 7, 5, 7, 5],
        '_' => [0, 0, 0, 0, 7],
        '>' => [4, 2, 1, 2, 4],
        '<' => [1, 2, 4, 2, 1],
        '!' => [2, 2, 2, 0, 2],
        '?' => [7, 1, 2, 0, 2],
        '\'' => [2, 2, 0, 0, 0],
        '*' => [5, 2, 7, 2, 5],
        '|' => [2, 2, 2, 2, 2],
        _ => [0; 5],
    }
}

pub const CHAR_W: i32 = 4;
pub const LINE_H: i32 = 6;

/// Draw `text` at (x, y) with colour `rgba` (0xAABBGGRR).
pub fn text(fb: &mut [u32], x: i32, y: i32, s: &str, rgba: u32) {
    let mut cx = x;
    let mut cy = y;
    for ch in s.chars() {
        if ch == '\n' {
            cx = x;
            cy += LINE_H;
            continue;
        }
        let g = glyph(ch);
        for (r, bits) in g.iter().enumerate() {
            for b in 0..3 {
                if bits & (4 >> b) != 0 {
                    put(fb, cx + b, cy + r as i32, rgba);
                }
            }
        }
        cx += CHAR_W;
    }
}

#[inline]
fn put(fb: &mut [u32], x: i32, y: i32, c: u32) {
    if (0..WIDTH as i32).contains(&x) && (0..HEIGHT as i32).contains(&y) {
        if let Some(p) = fb.get_mut(y as usize * WIDTH + x as usize) {
            *p = c;
        }
    }
}

/// Darken a rectangle (for legible overlays).
pub fn shade_rect(fb: &mut [u32], x0: i32, y0: i32, w: i32, h: i32) {
    for y in y0.max(0)..(y0 + h).min(HEIGHT as i32) {
        for x in x0.max(0)..(x0 + w).min(WIDTH as i32) {
            let p = &mut fb[y as usize * WIDTH + x as usize];
            let c = *p;
            *p = 0xff00_0000 | ((c >> 2) & 0x003f_3f3f);
        }
    }
}

/// Text block with a dark backing box.
pub fn panel(fb: &mut [u32], x: i32, y: i32, lines: &[String], rgba: u32) {
    let w = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as i32 * CHAR_W + 3;
    let h = lines.len() as i32 * LINE_H + 2;
    shade_rect(fb, x - 1, y - 1, w, h);
    for (i, l) in lines.iter().enumerate() {
        text(fb, x + 1, y + i as i32 * LINE_H, l, rgba);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn draws_and_clips() {
        let mut fb = vec![0u32; WIDTH * HEIGHT];
        text(&mut fb, 0, 0, "A1", 0xffffffff);
        assert_eq!(fb[1], 0xffffffff); // top of 'A'
        text(&mut fb, 318, 198, "WW", 0xffffffff); // clipped, no panic
        text(&mut fb, -10, -10, "XX", 0xffffffff);
    }
}
