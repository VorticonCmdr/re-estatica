//! Catalogue over the disc (port of `game.ts`): the OFFSETS slot table into `FILES/ECSTATIC`,
//! archive chunks, the global palette, sound PCM and subtitles.
use crate::fant::{Event, Fant, NameKind, SoundInfo};
use crate::image::{decode_mhwanh, is_mhwanh};
use crate::iso::Iso;
use crate::read::byte;
use crate::{Error, Result};
use core::ops::Range;

/// Number of entries in OFFSETS.
pub const SLOT_COUNT: usize = 3525;

/// Archive sections of the OFFSETS table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ChunkKind {
    Scene,
    Actor,
    Action,
    Rep,
    Sound,
    /// Music slot = sound card (device) × 75 + tune. Not a FANT chunk: see [`crate::music`].
    Music,
}

impl ChunkKind {
    pub const ALL: [ChunkKind; 6] =
        [ChunkKind::Scene, ChunkKind::Actor, ChunkKind::Action, ChunkKind::Rep, ChunkKind::Sound, ChunkKind::Music];

    /// `(first slot, count)` in OFFSETS.
    pub const fn slots(self) -> (usize, usize) {
        match self {
            ChunkKind::Scene => (0, 1000),
            ChunkKind::Actor => (1000, 500),
            ChunkKind::Action => (1500, 1000),
            ChunkKind::Rep => (2500, 150),
            ChunkKind::Sound => (2650, 500),
            ChunkKind::Music => (3150, 375),
        }
    }

    /// Absolute OFFSETS slot range.
    pub const fn slot_range(self) -> Range<usize> {
        let (s, n) = self.slots();
        s..s + n
    }
}

/// Tunes per sound card in the music section.
pub const TUNES_PER_DEVICE: usize = 75;
/// Number of music devices (sound cards).
pub const MUSIC_DEVICES: usize = 5;

/// Music slot index for `(device, tune)`.
pub const fn music_slot(device: usize, tune: usize) -> usize {
    device * TUNES_PER_DEVICE + tune
}

/// A sound effect: header info, sample rate and the raw signed 8-bit PCM bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sound<'a> {
    pub info: SoundInfo,
    /// Sample rate in Hz (u16 LE at +16 of the sample header; 11025 if zero).
    pub rate: u32,
    /// Signed 8-bit PCM stored as bytes (reinterpret each with `as i8`).
    pub pcm: &'a [u8],
}

impl Sound<'_> {
    pub fn len(&self) -> usize {
        self.pcm.len()
    }
    pub fn is_empty(&self) -> bool {
        self.pcm.is_empty()
    }
    /// Samples as `i8`.
    pub fn samples(&self) -> impl Iterator<Item = i8> + '_ {
        self.pcm.iter().map(|&b| b as i8)
    }
    /// Samples as `f32` in [-1, 1).
    pub fn to_f32(&self) -> Vec<f32> {
        self.samples().map(|s| s as f32 / 128.0).collect()
    }
    pub fn seconds(&self) -> f64 {
        self.pcm.len() as f64 / self.rate as f64
    }
}

/// A subtitle entry from `GERMAN.TXT` / `FRENCH.TXT`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subtitle {
    pub key: String,
    pub text: String,
}

/// The whole disc catalogue. `B` is any byte buffer (`&[u8]`, `Vec<u8>`, …) holding the ISO.
#[derive(Debug, Clone)]
pub struct Game<B: AsRef<[u8]>> {
    pub iso: Iso<B>,
    /// `CODE/ECSTATIC.FAN`: every name table, all scripts, the world map.
    pub main: Fant,
    archive: Range<usize>,
    /// OFFSETS (big-endian u32), `0xffffffff` = empty slot.
    pub offsets: Vec<u32>,
    /// Global VGA palette (768 bytes as stored in `TITLE_S.RAW`).
    pub palette: Vec<u8>,
    sorted_offsets: Vec<u64>,
}

impl<B: AsRef<[u8]>> Game<B> {
    pub fn new(bytes: B) -> Result<Self> {
        let iso = Iso::new(bytes)?;
        for need in ["CODE/ECSTATIC.FAN", "FILES/ECSTATIC", "OFFSETS", "TITLE_S.RAW"] {
            if iso.file(need).is_none() {
                return Err(Error::NotFound(need.to_string()));
            }
        }
        let main = Fant::parse(iso.file_required("CODE/ECSTATIC.FAN")?, 0)?;
        let ae = iso.entry("FILES/ECSTATIC").ok_or(Error::NotFound("FILES/ECSTATIC".into()))?;
        let start = usize::try_from(ae.offset).map_err(|_| Error::Invalid("archive offset"))?;
        let archive = start..start + ae.size as usize;
        let off = iso.file_required("OFFSETS")?;
        let offsets: Vec<u32> =
            off.as_chunks::<4>().0.iter().map(|c| u32::from_be_bytes(*c)).collect();
        let mut sorted_offsets: Vec<u64> = offsets.iter().filter(|&&o| o != u32::MAX).map(|&o| o as u64).collect();
        sorted_offsets.sort_unstable();
        sorted_offsets.push(archive.len() as u64);
        let palette = decode_mhwanh(iso.file_required("TITLE_S.RAW")?)?.palette.to_vec();
        Ok(Game { iso, main, archive, offsets, palette, sorted_offsets })
    }

    /// `FILES/ECSTATIC`: thousands of concatenated chunks.
    pub fn archive(&self) -> &[u8] {
        self.iso.bytes().get(self.archive.clone()).unwrap_or(&[])
    }

    /// A name table of the main FAN file.
    pub fn names(&self, kind: NameKind) -> &[String] {
        self.main.names.as_ref().map(|n| n.get(kind)).unwrap_or(&[])
    }

    /// Name or `"#idx"`.
    pub fn name(&self, kind: NameKind, idx: i32) -> String {
        usize::try_from(idx)
            .ok()
            .and_then(|i| self.names(kind).get(i))
            .cloned()
            .unwrap_or_else(|| format!("#{idx}"))
    }

    /// Indices (relative to the section) of the populated slots.
    pub fn indices(&self, kind: ChunkKind) -> Vec<usize> {
        let (start, count) = kind.slots();
        (0..count).filter(|&i| self.offsets.get(start + i).is_some_and(|&o| o != u32::MAX)).collect()
    }

    /// Offset of a chunk inside the archive.
    pub fn chunk_offset(&self, kind: ChunkKind, idx: usize) -> Option<usize> {
        let (start, count) = kind.slots();
        if idx >= count {
            return None;
        }
        match self.offsets.get(start + idx) {
            Some(&o) if o != u32::MAX => Some(o as usize),
            _ => None,
        }
    }

    /// Distance to the next chunk start (or archive end); 0 for empty slots.
    pub fn chunk_size(&self, kind: ChunkKind, idx: usize) -> usize {
        let Some(o) = self.chunk_offset(kind, idx) else { return 0 };
        let o = o as u64;
        let i = self.sorted_offsets.partition_point(|&s| s <= o);
        let next = self.sorted_offsets.get(i).copied().unwrap_or(self.archive.len() as u64);
        next.saturating_sub(o) as usize
    }

    /// Raw chunk bytes (clamped to the archive); `None` for empty slots.
    pub fn chunk_bytes(&self, kind: ChunkKind, idx: usize) -> Option<&[u8]> {
        let o = self.chunk_offset(kind, idx)?;
        let a = self.archive();
        let end = o.saturating_add(self.chunk_size(kind, idx)).min(a.len());
        Some(a.get(o.min(end)..end).unwrap_or(&[]))
    }

    /// Parse a FANT chunk (not for [`ChunkKind::Music`]). `Ok(None)` for empty slots.
    /// Offsets inside the result (e.g. `SoundInfo::data_offset`) are relative to [`Game::archive`].
    pub fn chunk(&self, kind: ChunkKind, idx: usize) -> Result<Option<Fant>> {
        if kind == ChunkKind::Music {
            return Err(Error::Invalid("music slots are not FANT chunks"));
        }
        match self.chunk_offset(kind, idx) {
            None => Ok(None),
            Some(o) => Fant::parse(self.archive(), o).map(Some),
        }
    }

    pub fn actor_events(&self, idx: usize) -> Vec<Event> {
        self.chunk(ChunkKind::Actor, idx).ok().flatten().map(|f| f.actor).unwrap_or_default()
    }
    pub fn action_events(&self, idx: usize) -> Vec<Event> {
        self.chunk(ChunkKind::Action, idx).ok().flatten().map(|f| f.action).unwrap_or_default()
    }
    pub fn scene_events(&self, idx: usize) -> Vec<Event> {
        self.chunk(ChunkKind::Scene, idx).ok().flatten().map(|f| f.scene).unwrap_or_default()
    }
    pub fn rep_events(&self, idx: usize) -> Vec<Event> {
        self.chunk(ChunkKind::Rep, idx).ok().flatten().map(|f| f.rep).unwrap_or_default()
    }

    /// Sound effect `idx`: 32-byte sample header (u16 LE header length at +0, rate at +16), then PCM.
    pub fn sound(&self, idx: usize) -> Option<Sound<'_>> {
        let f = self.chunk(ChunkKind::Sound, idx).ok().flatten()?;
        let info = *f.sounds.first()?;
        let a = self.archive();
        let p = info.data_offset;
        let hdr = byte(a, p) as i64 | (byte(a, p + 1) as i64) << 8;
        let rate = byte(a, p + 16) as u32 | (byte(a, p + 17) as u32) << 8;
        let len = info.length as i64;
        let start = p.saturating_add(if hdr > 0 && hdr < len { hdr as usize } else { 32 });
        let end = p.saturating_add(info.length as usize).min(a.len());
        let pcm = a.get(start.min(end)..end).unwrap_or(&[]);
        Some(Sound { info, rate: if rate == 0 { 11025 } else { rate }, pcm })
    }

    /// Still images: every "mhwanh" `*.RAW` outside `VIEWS/`.
    pub fn image_paths(&self) -> Vec<String> {
        self.iso
            .entries()
            .iter()
            .filter(|e| {
                !e.dir
                    && e.name.to_uppercase().ends_with(".RAW")
                    && !e.path.to_uppercase().starts_with("VIEWS/")
                    && self.iso.extent(e).is_some_and(is_mhwanh)
            })
            .map(|e| e.path.clone())
            .collect()
    }

    /// Every file under `VIEWS/`.
    pub fn view_paths(&self) -> Vec<String> {
        self.iso
            .entries()
            .iter()
            .filter(|e| !e.dir && e.path.to_uppercase().starts_with("VIEWS/"))
            .map(|e| e.path.clone())
            .collect()
    }

    /// Path of view `n` (`VIEWS/0002.RAW` for 2), if present.
    pub fn view_path(&self, n: usize) -> Option<String> {
        let p = format!("VIEWS/{n:04}.RAW");
        self.iso.entry(&p).map(|e| e.path.clone())
    }

    /// Parse a subtitle file (`GERMAN.TXT`, `FRENCH.TXT`); empty if missing.
    pub fn subtitles(&self, path: &str) -> Vec<Subtitle> {
        match self.iso.file(path) {
            Some(b) => parse_subtitles(&decode_dos(b)),
            None => Vec::new(),
        }
    }
}

/// Parse decoded subtitle text into `(key, text)` blocks.
pub fn parse_subtitles(text: &str) -> Vec<Subtitle> {
    let mut out = Vec::new();
    let mut key = String::new();
    let mut buf: Vec<String> = Vec::new();
    fn flush(out: &mut Vec<Subtitle>, key: &mut String, buf: &mut Vec<String>) {
        if !key.is_empty() && !buf.is_empty() {
            out.push(Subtitle { key: key.clone(), text: buf.join("\n") });
        }
        key.clear();
        buf.clear();
    }
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        let l = raw.trim_end_matches(is_js_space);
        let lead = l.trim_start_matches(is_js_space);
        let rule = lead.chars().take_while(|c| matches!(c, '-' | '*' | '_' | '=')).count() >= 5;
        if rule || lead.starts_with('/') {
            flush(&mut out, &mut key, &mut buf);
            continue;
        }
        if lead.is_empty() {
            if !buf.is_empty() {
                flush(&mut out, &mut key, &mut buf);
            }
            continue;
        }
        if key.is_empty() {
            key = lead.to_string();
        } else {
            let s = l.strip_prefix('"').unwrap_or(l);
            let s = s.strip_suffix('"').unwrap_or(s);
            buf.push(s.to_string());
        }
    }
    flush(&mut out, &mut key, &mut buf);
    out
}

/// JavaScript `\s` / `String.prototype.trim` whitespace.
fn is_js_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

const CP850: [char; 128] = [
    'Ç', 'ü', 'é', 'â', 'ä', 'à', 'å', 'ç', 'ê', 'ë', 'è', 'ï', 'î', 'ì', 'Ä', 'Å', 'É', 'æ', 'Æ', 'ô', 'ö', 'ò',
    'û', 'ù', 'ÿ', 'Ö', 'Ü', 'ø', '£', 'Ø', '×', 'ƒ', 'á', 'í', 'ó', 'ú', 'ñ', 'Ñ', 'ª', 'º', '¿', '®', '¬', '½',
    '¼', '¡', '«', '»', '░', '▒', '▓', '│', '┤', 'Á', 'Â', 'À', '©', '╣', '║', '╗', '╝', '¢', '¥', '┐', '└', '┴',
    '┬', '├', '─', '┼', 'ã', 'Ã', '╚', '╔', '╩', '╦', '╠', '═', '╬', '¤', 'ð', 'Ð', 'Ê', 'Ë', 'È', 'ı', 'Í', 'Î',
    'Ï', '┘', '┌', '█', '▄', '¦', 'Ì', '▀', 'Ó', 'ß', 'Ô', 'Ò', 'õ', 'Õ', 'µ', 'þ', 'Þ', 'Ú', 'Û', 'Ù', 'ý', 'Ý',
    '¯', '´', '\u{ad}', '±', '‗', '¾', '¶', '§', '÷', '¸', '°', '¨', '·', '¹', '³', '²', '■', '\u{a0}',
];

/// Text files on the disc are not consistent: FRENCH.TXT is DOS code page 850, GERMAN.TXT is
/// Latin-1. Decode both ways and keep whichever turns more of the high bytes into letters.
pub fn decode_dos(b: &[u8]) -> String {
    let mut dos = String::with_capacity(b.len());
    let mut latin = String::with_capacity(b.len());
    let (mut ds, mut ls) = (0usize, 0usize);
    for &c in b {
        if c < 0x80 {
            dos.push(c as char);
            latin.push(c as char);
            continue;
        }
        let a = CP850[(c - 0x80) as usize];
        let l = if c < 0xa0 { '\u{fffd}' } else { c as char };
        dos.push(a);
        latin.push(l);
        if a.is_alphabetic() {
            ds += 1;
        }
        if l.is_alphabetic() {
            ls += 1;
        }
    }
    if ls > ds {
        latin
    } else {
        dos
    }
}
