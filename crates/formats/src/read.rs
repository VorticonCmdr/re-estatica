//! Bounds-checked byte cursor and lenient helpers.
use crate::{Error, Result};

/// Byte at `i`, or 0 when out of range (mirrors `Uint8Array[i] | 0` semantics in the TS).
#[inline]
pub(crate) fn byte(b: &[u8], i: usize) -> u8 {
    b.get(i).copied().unwrap_or(0)
}

/// Little-endian u16 with lenient (zero) out-of-range bytes.
#[inline]
pub(crate) fn le16_lenient(b: &[u8], i: usize) -> u16 {
    byte(b, i) as u16 | (byte(b, i.wrapping_add(1)) as u16) << 8
}

pub(crate) fn slice(b: &[u8], off: usize, len: usize) -> Result<&[u8]> {
    off.checked_add(len)
        .and_then(|end| b.get(off..end))
        .ok_or(Error::UnexpectedEof { offset: off })
}

pub(crate) fn le32_at(b: &[u8], off: usize) -> Result<u32> {
    let s = slice(b, off, 4)?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// Latin-1 decode (each byte → the code point of the same value), like `String.fromCharCode`.
pub(crate) fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

pub(crate) struct Cur<'a> {
    pub b: &'a [u8],
    pub p: usize,
}

impl<'a> Cur<'a> {
    pub fn new(b: &'a [u8], p: usize) -> Self {
        Cur { b, p }
    }
    fn take<const N: usize>(&mut self) -> Result<[u8; N]> {
        let s = slice(self.b, self.p, N)?;
        let mut a = [0u8; N];
        a.copy_from_slice(s);
        self.p += N;
        Ok(a)
    }
    pub fn skip(&mut self, n: usize) -> Result<()> {
        slice(self.b, self.p, n)?;
        self.p += n;
        Ok(())
    }
    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take::<1>()?[0])
    }
    pub fn be16(&mut self) -> Result<i16> {
        Ok(i16::from_be_bytes(self.take()?))
    }
    pub fn le16(&mut self) -> Result<i16> {
        Ok(i16::from_le_bytes(self.take()?))
    }
    pub fn le16u(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take()?))
    }
    pub fn le32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.take()?))
    }
    pub fn be32(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.take()?))
    }
    /// NUL-terminated Latin-1 string.
    pub fn cstr(&mut self) -> Result<String> {
        let rest = self.b.get(self.p..).unwrap_or(&[]);
        let n = rest
            .iter()
            .position(|&c| c == 0)
            .ok_or(Error::UnexpectedEof { offset: self.b.len() })?;
        let s = latin1(&rest[..n]);
        self.p += n + 1;
        Ok(s)
    }
    /// List of C strings terminated by an empty string.
    pub fn names(&mut self) -> Result<Vec<String>> {
        let mut out = Vec::new();
        loop {
            match self.b.get(self.p) {
                None => return Err(Error::UnexpectedEof { offset: self.p }),
                Some(0) => break,
                Some(_) => out.push(self.cstr()?),
            }
        }
        self.p += 1;
        Ok(out)
    }
}
