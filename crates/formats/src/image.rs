//! Image decoders: "mhwanh" palettised RAW stills and the RLE/delta packed backdrop views
//! (port of `images.ts`).
use crate::read::{byte, le16_lenient, le32_at};
use crate::{Error, Result};

/// A palettised still (borrowed from the source bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Indexed<'a> {
    pub width: u32,
    pub height: u32,
    /// Up to 768 bytes of RGB (as stored).
    pub palette: &'a [u8],
    /// Up to `width * height` palette indices (truncated if the file is short, as in the TS).
    pub pixels: &'a [u8],
}

/// `true` if the bytes start with the "mhwanh" signature and are long enough to hold a palette.
pub fn is_mhwanh(b: &[u8]) -> bool {
    b.len() > 800 && b.starts_with(b"mhwanh")
}

/// "mhwanh" – 32 byte header (BE width/height at 8/10), 768 byte RGB palette, 8-bit pixels.
/// Does not check the signature (like the TS); fails only if the header is truncated.
pub fn decode_mhwanh(b: &[u8]) -> Result<Indexed<'_>> {
    if b.len() < 12 {
        return Err(Error::UnexpectedEof { offset: b.len() });
    }
    let width = (b[8] as u32) << 8 | b[9] as u32;
    let height = (b[10] as u32) << 8 | b[11] as u32;
    let sub = |s: usize, e: usize| -> &[u8] {
        let e = e.min(b.len());
        b.get(s.min(e)..e).unwrap_or(&[])
    };
    Ok(Indexed {
        width,
        height,
        palette: sub(32, 800),
        pixels: sub(800, 800usize.saturating_add((width as usize).saturating_mul(height as usize))),
    })
}

pub const VIEW_WIDTH: usize = 320;
pub const VIEW_HEIGHT: usize = 200;
pub const VIEW_PIXELS: usize = VIEW_WIDTH * VIEW_HEIGHT;

/// A decoded backdrop view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    /// 64000 palette indices (row-major, 320 wide).
    pub colour: Vec<u8>,
    /// 64000 depth words (already shifted back `<< 2`).
    pub depth: Vec<u16>,
    /// Packed size of the colour plane (header field at +2).
    pub colour_bytes: u32,
    /// Packed size of the depth plane (header field at +6).
    pub depth_bytes: u32,
    /// Undecoded bytes after the two planes (`b[10 + colour_bytes + depth_bytes ..]`, empty if none).
    pub trailer: Vec<u8>,
}

impl View {
    pub const WIDTH: usize = VIEW_WIDTH;
    pub const HEIGHT: usize = VIEW_HEIGHT;
    /// `b.len() - 10 - colour_bytes - depth_bytes` (may be negative for truncated files).
    pub fn tail_bytes(&self, file_len: usize) -> i64 {
        file_len as i64 - 10 - self.colour_bytes as i64 - self.depth_bytes as i64
    }
}

#[inline]
fn nib(v: i32) -> i32 {
    if v & 8 != 0 {
        v - 16
    } else {
        v
    }
}

/// Colour plane: control byte = (count<<2)|mode. 0: 4-bit signed deltas, 2: literals, 1/3: run.
/// Returns the number of pixels produced (may exceed `out.len()`; excess writes are dropped).
fn unpack8(b: &[u8], mut p: usize, end: usize, out: &mut [u8]) -> usize {
    let mut o = 0usize;
    let mut last: i32 = 0;
    let len = out.len();
    let mut put = |o: &mut usize, v: i32| {
        if let Some(x) = out.get_mut(*o) {
            *x = v as u8;
        }
        *o += 1;
    };
    while p < end && o < len {
        let c = byte(b, p) as usize;
        p += 1;
        let mut n = c >> 2;
        let mode = c & 3;
        if n == 0 {
            break;
        }
        match mode {
            0 => {
                while n > 0 {
                    let v = byte(b, p) as i32;
                    p += 1;
                    last = (last + nib(v & 15)) & 255;
                    put(&mut o, last);
                    n -= 1;
                    if n == 0 {
                        break;
                    }
                    last = (last + nib(v >> 4)) & 255;
                    put(&mut o, last);
                    n -= 1;
                }
            }
            2 => {
                for _ in 0..n {
                    last = byte(b, p) as i32;
                    p += 1;
                    put(&mut o, last);
                }
            }
            _ => {
                last = byte(b, p) as i32;
                p += 1;
                for _ in 0..n {
                    put(&mut o, last);
                }
            }
        }
    }
    o
}

/// Depth plane: same idea on 16-bit words (stored >>2). 0: nibble deltas, 1: byte deltas,
/// 2: literals, 3: run.
fn unpack16(b: &[u8], mut p: usize, end: usize, out: &mut [u16]) -> usize {
    let mut o = 0usize;
    let mut last: i32 = 0;
    let len = out.len();
    let mut put = |o: &mut usize, v: i32| {
        if let Some(x) = out.get_mut(*o) {
            *x = v as u16;
        }
        *o += 1;
    };
    while p < end && o < len {
        let c = byte(b, p) as usize;
        p += 1;
        let mut n = c >> 2;
        let mode = c & 3;
        if n == 0 {
            break;
        }
        match mode {
            0 => {
                while n > 0 {
                    let v = byte(b, p) as i32;
                    p += 1;
                    last = (last + (nib(v & 15) << 2)) & 0xffff;
                    put(&mut o, last);
                    n -= 1;
                    if n == 0 {
                        break;
                    }
                    last = (last + (nib(v >> 4) << 2)) & 0xffff;
                    put(&mut o, last);
                    n -= 1;
                }
            }
            1 => {
                for _ in 0..n {
                    let d = byte(b, p) as i8 as i32;
                    p += 1;
                    last = (last + (d << 2)) & 0xffff;
                    put(&mut o, last);
                }
            }
            2 => {
                for _ in 0..n {
                    last = ((le16_lenient(b, p) as i32) << 2) & 0xffff;
                    p += 2;
                    put(&mut o, last);
                }
            }
            _ => {
                last = ((le16_lenient(b, p) as i32) << 2) & 0xffff;
                p += 2;
                for _ in 0..n {
                    put(&mut o, last);
                }
            }
        }
    }
    o
}

/// Decode a `VIEWS/*.RAW` file: `[u16 ?][u32 LE colour size][u32 LE depth size][colour][depth][trailer]`.
pub fn decode_view(b: &[u8]) -> Result<View> {
    let la = le32_at(b, 2)?;
    let lb = le32_at(b, 6)?;
    let mut colour = vec![0u8; VIEW_PIXELS];
    let mut depth = vec![0u16; VIEW_PIXELS];
    let a_end = 10usize.saturating_add(la as usize);
    let b_end = a_end.saturating_add(lb as usize);
    unpack8(b, 10, a_end, &mut colour);
    unpack16(b, a_end, b_end, &mut depth);
    let trailer = b.get(b_end..).map(<[u8]>::to_vec).unwrap_or_default();
    Ok(View { colour, depth, colour_bytes: la, depth_bytes: lb, trailer })
}

/// Expand palette indices to RGBA8 (palette bytes used as stored).
pub fn indexed_to_rgba(pixels: &[u8], palette: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(pixels.len() * 4);
    for &px in pixels {
        let i = px as usize * 3;
        out.extend_from_slice(&[byte(palette, i), byte(palette, i + 1), byte(palette, i + 2), 255]);
    }
    out
}
