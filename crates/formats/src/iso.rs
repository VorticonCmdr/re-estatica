//! Minimal ISO-9660 reader – just enough to walk the Ecstatica CD image (port of `iso.ts`).
use crate::read::{byte, le32_at, latin1};
use crate::{Error, Result};
use std::cmp::Ordering;
use std::collections::BTreeMap;

const SECTOR: u64 = 2048;
const MAX_DEPTH: usize = 32;

/// One file or directory record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IsoEntry {
    /// Full path with `/` separators, e.g. `"VIEWS/0002.RAW"` (version suffix and trailing dot stripped).
    pub path: String,
    /// Last path component.
    pub name: String,
    pub dir: bool,
    /// Byte offset of the extent inside the image.
    pub offset: u64,
    /// Size in bytes.
    pub size: u32,
}

/// ISO-9660 image over any byte buffer (`&[u8]`, `Vec<u8>`, `Box<[u8]>`, …).
#[derive(Debug, Clone)]
pub struct Iso<B: AsRef<[u8]>> {
    bytes: B,
    entries: Vec<IsoEntry>,
    by_path: BTreeMap<String, usize>,
    /// Volume identifier (non-printable runs collapsed, trimmed).
    pub volume_id: String,
}

impl<B: AsRef<[u8]>> Iso<B> {
    /// Parse the primary volume descriptor and walk the whole directory tree.
    pub fn new(bytes: B) -> Result<Self> {
        let b = bytes.as_ref();
        let pvd = 16 * SECTOR as usize;
        if b.len() < pvd + 2048 || &b[pvd + 1..pvd + 6] != b"CD001" {
            return Err(Error::BadSignature { what: "ISO-9660 CD001", offset: pvd + 1 });
        }
        let volume_id = clean_volume_id(&b[pvd + 40..pvd + 72]);
        let root = pvd + 156;
        let lba = le32_at(b, root + 2)?;
        let size = le32_at(b, root + 10)?;
        let mut entries = Vec::new();
        walk(b, lba, size, "", 0, &mut entries)?;
        entries.sort_by(|a, b| locale_compare(&a.path, &b.path));
        let mut by_path = BTreeMap::new();
        for (i, e) in entries.iter().enumerate() {
            by_path.insert(e.path.to_uppercase(), i);
        }
        Ok(Iso { bytes, entries, by_path, volume_id })
    }

    /// The whole image.
    pub fn bytes(&self) -> &[u8] {
        self.bytes.as_ref()
    }

    /// All entries (files and directories), sorted by path like the TS (`localeCompare`).
    pub fn entries(&self) -> &[IsoEntry] {
        &self.entries
    }

    /// Case-insensitive existence check.
    pub fn has(&self, path: &str) -> bool {
        self.by_path.contains_key(&path.to_uppercase())
    }

    /// Case-insensitive lookup.
    pub fn entry(&self, path: &str) -> Option<&IsoEntry> {
        self.by_path.get(&path.to_uppercase()).map(|&i| &self.entries[i])
    }

    /// Zero-copy view of a file's contents. `None` for missing files, directories,
    /// or extents that lie outside the image.
    pub fn file(&self, path: &str) -> Option<&[u8]> {
        let e = self.entry(path)?;
        if e.dir {
            return None;
        }
        self.extent(e)
    }

    /// Like [`Iso::file`] but with an error naming the path.
    pub fn file_required(&self, path: &str) -> Result<&[u8]> {
        self.file(path).ok_or_else(|| Error::NotFound(path.to_string()))
    }

    /// Bytes of any entry's extent (bounds-checked).
    pub fn extent(&self, e: &IsoEntry) -> Option<&[u8]> {
        let start = usize::try_from(e.offset).ok()?;
        let end = start.checked_add(e.size as usize)?;
        self.bytes.as_ref().get(start..end)
    }

    /// Direct children of a directory (`""` for the root), case-insensitive.
    pub fn list(&self, dir_path: &str) -> Vec<&IsoEntry> {
        let pre = if dir_path.is_empty() { String::new() } else { dir_path.to_uppercase() + "/" };
        self.entries
            .iter()
            .filter(|e| {
                let up = e.path.to_uppercase();
                up.starts_with(&pre) && !up[pre.len()..].contains('/')
            })
            .collect()
    }
}

fn clean_volume_id(b: &[u8]) -> String {
    let mut s = String::new();
    let mut in_gap = false;
    for &c in b {
        if (0x21..=0x7e).contains(&c) {
            s.push(c as char);
            in_gap = false;
        } else if !in_gap {
            s.push(' ');
            in_gap = true;
        }
    }
    s.trim().to_string()
}

fn walk(b: &[u8], lba: u32, size: u32, prefix: &str, depth: usize, out: &mut Vec<IsoEntry>) -> Result<()> {
    if depth > MAX_DEPTH {
        return Err(Error::Invalid("ISO directory tree too deep"));
    }
    let start = usize::try_from(lba as u64 * SECTOR).map_err(|_| Error::Invalid("ISO extent out of range"))?;
    let size = size as usize;
    let mut i = 0usize;
    while i < size {
        let p = start.checked_add(i).ok_or(Error::Invalid("ISO extent out of range"))?;
        let len = *b.get(p).ok_or(Error::UnexpectedEof { offset: p })? as usize;
        if len == 0 {
            i = (i / 2048 + 1) * 2048;
            continue;
        }
        let ext = le32_at(b, p + 2)?;
        let sz = le32_at(b, p + 10)?;
        let flags = byte(b, p + 25);
        let nl = byte(b, p + 32) as usize;
        i += len;
        if nl == 1 && byte(b, p + 33) <= 1 {
            continue; // "." and ".."
        }
        let raw = b.get(p + 33..p + 33 + nl).ok_or(Error::UnexpectedEof { offset: p + 33 })?;
        let full = latin1(raw);
        let mut name = full.split(';').next().unwrap_or("").to_string();
        if name.ends_with('.') {
            name.pop();
        }
        let path = format!("{prefix}{name}");
        let dir = flags & 2 != 0;
        out.push(IsoEntry { path: path.clone(), name, dir, offset: ext as u64 * SECTOR, size: sz });
        if dir {
            // Guard against self-referencing directories.
            if ext == lba {
                continue;
            }
            walk(b, ext, sz, &format!("{path}/"), depth + 1, out)?;
        }
    }
    Ok(())
}

/// Primary weight approximating ICU root collation (what `String.prototype.localeCompare` does
/// in V8 for ASCII): whitespace < punctuation/symbols < digits < letters (case-insensitive).
fn primary(c: char) -> u32 {
    const PUNCT: &str = "\t\n\u{b}\u{c}\r _-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$";
    if let Some(i) = PUNCT.find(c) {
        return 1 + i as u32;
    }
    if c.is_ascii_digit() {
        return 100 + (c as u32 - '0' as u32);
    }
    if c.is_ascii_alphabetic() {
        return 200 + (c.to_ascii_lowercase() as u32 - 'a' as u32);
    }
    if (c as u32) < 0x20 {
        return 0;
    }
    1000 + c as u32
}

pub(crate) fn locale_compare(a: &str, b: &str) -> Ordering {
    let pa = a.chars().map(primary).filter(|&w| w != 0);
    let pb = b.chars().map(primary).filter(|&w| w != 0);
    pa.cmp(pb)
        .then_with(|| {
            let ta = a.chars().map(|c| c.is_uppercase());
            let tb = b.chars().map(|c| c.is_uppercase());
            ta.cmp(tb)
        })
        .then_with(|| a.cmp(b))
}
