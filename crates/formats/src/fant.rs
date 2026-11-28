//! FANT container – the single file format behind almost everything in Ecstatica:
//! actors (ellipsoid skeletons), actions (key-framed animation), scenes (cut-scene scripts),
//! repertoires, sounds, the "slang" scripts and the world map (port of `fant.ts`).
//!
//! Everything is a stream of 10-byte big-endian events: `(type, index, v1, v2, v3)`.
use crate::read::{slice, Cur};
use crate::{Error, Result};

/// Event type names, indexed by event type.
pub const EVENT_NAMES: [&str; 67] = [
    "NO_EVENT", "ROTATE", "OFFSET", "COLOUR", "VECTOR1", "VECTOR2", "VECTOR3", "ADD_PART", "ADD_THING", "TYPE",
    "ADD_PART_TO_THING", "PSEUDO_ACTION", "PSEUDO_KEY", "DISP_PNT", "FLAGS", "MOVE_ACT", "RAND_ACT", "RAND_INFO",
    "ROTATE_THING", "MOVE_THING", "START_POSITION", "THING_FLAGS", "SCRIPT_MOVE", "SCRIPT_TURN", "SPAWN_ACTION",
    "PSEUDO_SCENE", "PSEUDO_SCRIPT", "NEXT_SCENE", "ANCHOR_PART", "LOOSEN_JOINT", "UNLOOSEN_JOINT", "POSITION",
    "2_PART_LIMB", "FIX_PART", "UNFIX_PART", "UNMAKE_LIMB", "REORIENT_THING", "PSEUDO_ADJUNCT", "PSEUDO_ADJUNCT_2",
    "ABSOLUTE_POS", "ABSOLUTE_ROT", "ADD_POINT", "OFFSET_POINT", "ADD_TRIANGLE", "COLOUR_TRIANGLE", "TRIANGLE_FLAGS",
    "INTERACT", "PSEUDO_ACTION_2", "POINT_TO_POINT", "HELD_OFFSET", "HELD_ROTATE", "BACKGROUND", "PSEUDO_SCENE_2",
    "PSEUDO_REP", "REP_ENTRY", "ACTOR_REP", "DEF_ROTATE", "DEF_OFFSET", "DEF_VECTOR1", "DEF_VECTOR2", "DEF_COLOUR",
    "DEF_FLAGS", "DEF_POSITION", "CUT_PART", "HELD_OFF_LEFT", "HELD_ROT_LEFT", "THING_CODE",
];

/// Name of an event type (`"?"` when unknown).
pub fn event_name(t: i16) -> &'static str {
    usize::try_from(t).ok().and_then(|i| EVENT_NAMES.get(i)).copied().unwrap_or("?")
}

/// Event type constants (`ev::ROTATE`, …).
#[allow(missing_docs)]
pub mod ev {
    pub const NO_EVENT: i16 = 0;
    pub const ROTATE: i16 = 1;
    pub const OFFSET: i16 = 2;
    pub const COLOUR: i16 = 3;
    pub const VECTOR1: i16 = 4;
    pub const VECTOR2: i16 = 5;
    pub const VECTOR3: i16 = 6;
    pub const ADD_PART: i16 = 7;
    pub const ADD_THING: i16 = 8;
    pub const TYPE: i16 = 9;
    pub const ADD_PART_TO_THING: i16 = 10;
    pub const PSEUDO_ACTION: i16 = 11;
    pub const PSEUDO_KEY: i16 = 12;
    pub const DISP_PNT: i16 = 13;
    pub const FLAGS: i16 = 14;
    pub const MOVE_ACT: i16 = 15;
    pub const RAND_ACT: i16 = 16;
    pub const RAND_INFO: i16 = 17;
    pub const ROTATE_THING: i16 = 18;
    pub const MOVE_THING: i16 = 19;
    pub const START_POSITION: i16 = 20;
    pub const THING_FLAGS: i16 = 21;
    pub const SCRIPT_MOVE: i16 = 22;
    pub const SCRIPT_TURN: i16 = 23;
    pub const SPAWN_ACTION: i16 = 24;
    pub const PSEUDO_SCENE: i16 = 25;
    pub const PSEUDO_SCRIPT: i16 = 26;
    pub const NEXT_SCENE: i16 = 27;
    pub const ANCHOR_PART: i16 = 28;
    pub const LOOSEN_JOINT: i16 = 29;
    pub const UNLOOSEN_JOINT: i16 = 30;
    pub const POSITION: i16 = 31;
    pub const TWO_PART_LIMB: i16 = 32;
    pub const FIX_PART: i16 = 33;
    pub const UNFIX_PART: i16 = 34;
    pub const UNMAKE_LIMB: i16 = 35;
    pub const REORIENT_THING: i16 = 36;
    pub const PSEUDO_ADJUNCT: i16 = 37;
    pub const PSEUDO_ADJUNCT_2: i16 = 38;
    pub const ABSOLUTE_POS: i16 = 39;
    pub const ABSOLUTE_ROT: i16 = 40;
    pub const ADD_POINT: i16 = 41;
    pub const OFFSET_POINT: i16 = 42;
    pub const ADD_TRIANGLE: i16 = 43;
    pub const COLOUR_TRIANGLE: i16 = 44;
    pub const TRIANGLE_FLAGS: i16 = 45;
    pub const INTERACT: i16 = 46;
    pub const PSEUDO_ACTION_2: i16 = 47;
    pub const POINT_TO_POINT: i16 = 48;
    pub const HELD_OFFSET: i16 = 49;
    pub const HELD_ROTATE: i16 = 50;
    pub const BACKGROUND: i16 = 51;
    pub const PSEUDO_SCENE_2: i16 = 52;
    pub const PSEUDO_REP: i16 = 53;
    pub const REP_ENTRY: i16 = 54;
    pub const ACTOR_REP: i16 = 55;
    pub const DEF_ROTATE: i16 = 56;
    pub const DEF_OFFSET: i16 = 57;
    pub const DEF_VECTOR1: i16 = 58;
    pub const DEF_VECTOR2: i16 = 59;
    pub const DEF_COLOUR: i16 = 60;
    pub const DEF_FLAGS: i16 = 61;
    pub const DEF_POSITION: i16 = 62;
    pub const CUT_PART: i16 = 63;
    pub const HELD_OFF_LEFT: i16 = 64;
    pub const HELD_ROT_LEFT: i16 = 65;
    pub const THING_CODE: i16 = 66;
}

/// One 10-byte event `(t, i, a, b, c)`; `s` is the scene name following a `NEXT_SCENE` with `i != 0`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub t: i16,
    pub i: i16,
    pub a: i16,
    pub b: i16,
    pub c: i16,
    pub s: Option<String>,
}

/// Sound record. `data_offset` is an absolute index into the buffer passed to [`Fant::parse`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoundInfo {
    pub name_idx: i16,
    pub flags: u16,
    pub rate_field: u16,
    pub length: i32,
    pub volume: i16,
    pub data_offset: usize,
}

/// A compiled script. `tokens` are the 16-bit token words (inline string literals skipped, as in
/// the TS); `literals` holds the bytes of each inline string literal (tokens `0xEnnn`) in order;
/// `lines` is the source text shipped on the disc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Code {
    pub name_idx: i16,
    pub tokens: Vec<u16>,
    pub literals: Vec<Vec<u8>>,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Camera {
    pub x: i16,
    pub y: i16,
    pub z: i16,
    pub ax: i16,
    pub ay: i16,
    pub az: i16,
    pub f: i16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapArea {
    pub name_idx: i16,
    pub values: Vec<i16>,
}

/// One 10-byte sector record (kept raw; field meaning only partly known).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SectionRecord(pub [u8; 10]);

impl SectionRecord {
    /// Terrain height byte (+0).
    pub fn height(&self) -> u8 {
        self.0[0]
    }
    /// Camera / view index covering this record (+2).
    pub fn camera(&self) -> u8 {
        self.0[2]
    }
    /// Sector type byte (+4).
    pub fn kind(&self) -> u8 {
        self.0[4]
    }
}

pub const SECTORS_PER_SIDE: usize = 128;
pub const SECTOR_SIZE: i32 = 512;

/// The world block of the main FAN file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct World {
    /// 128×128 first-record indices (row-major).
    pub sector_map: Vec<u16>,
    /// `section_count * 10` raw record bytes.
    pub sections: Vec<u8>,
    pub section_count: usize,
    pub cameras: Vec<Camera>,
    pub map_areas: Vec<MapArea>,
}

impl World {
    /// Record `i`.
    pub fn section(&self, i: usize) -> Option<SectionRecord> {
        let start = i.checked_mul(10)?;
        let s = self.sections.get(start..start.checked_add(10)?)?;
        let mut a = [0u8; 10];
        a.copy_from_slice(s);
        Some(SectionRecord(a))
    }
    /// Flat sector index → record index range `sector_map[i] .. sector_map[i+1]` (last: `section_count`).
    pub fn sector_range(&self, sector: usize) -> Option<core::ops::Range<usize>> {
        let start = *self.sector_map.get(sector)? as usize;
        let next = self.sector_map.get(sector + 1).map(|&v| v as usize).unwrap_or(self.section_count);
        Some(start..next.max(start).min(self.section_count.max(start)))
    }
    /// Records of a sector as the viewer reads them: at least 1, at most 9.
    pub fn sector_records(&self, sector: usize) -> Vec<SectionRecord> {
        let Some(&start) = self.sector_map.get(sector) else { return Vec::new() };
        let start = start as usize;
        let next = self.sector_map.get(sector + 1).map(|&v| v as usize).unwrap_or(self.section_count);
        let count = (next as isize - start as isize).clamp(1, 9) as usize;
        (start..start + count).filter_map(|i| self.section(i)).collect()
    }
    /// Distinct non-zero cameras covering a sector (first = "top" camera), like the viewer.
    pub fn sector_cameras(&self, sector: usize) -> Vec<u8> {
        let mut here = Vec::new();
        for r in self.sector_records(sector) {
            let c = r.camera();
            if c > 0 && !here.contains(&c) {
                here.push(c);
            }
        }
        here
    }
    /// Sector `(col, row)` containing a world coordinate pair (x, z), `(v + 32768) / 512`.
    pub fn sector_of(x: f64, z: f64) -> (f64, f64) {
        ((x + 32768.0) / 512.0, (z + 32768.0) / 512.0)
    }
}

/// Name table kinds, in file order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NameKind {
    Part,
    Actor,
    Action,
    Scene,
    Point,
    Tri,
    Code,
    Rep,
    Sound,
    MapArea,
}

impl NameKind {
    pub const ALL: [NameKind; 10] = [
        NameKind::Part, NameKind::Actor, NameKind::Action, NameKind::Scene, NameKind::Point,
        NameKind::Tri, NameKind::Code, NameKind::Rep, NameKind::Sound, NameKind::MapArea,
    ];
}

/// The ten name tables of a non-compact FANT file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NameTables(pub [Vec<String>; 10]);

impl NameTables {
    pub fn get(&self, kind: NameKind) -> &[String] {
        &self.0[kind as usize]
    }
    /// Name or `"#idx"` like the TS `Game.name`.
    pub fn name(&self, kind: NameKind, idx: i32) -> String {
        usize::try_from(idx)
            .ok()
            .and_then(|i| self.get(kind).get(i))
            .cloned()
            .unwrap_or_else(|| format!("#{idx}"))
    }
}

/// A parsed FANT file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fant {
    pub version: i16,
    /// `true` → no name tables (archive chunk).
    pub compact: bool,
    pub names: Option<NameTables>,
    pub action: Vec<Event>,
    pub actor: Vec<Event>,
    pub scene: Vec<Event>,
    pub rep: Vec<Event>,
    pub codes: Vec<Code>,
    pub sounds: Vec<SoundInfo>,
    pub world: Option<World>,
    /// Absolute start / end offsets inside the parsed buffer.
    pub start: usize,
    pub end: usize,
}

fn events(r: &mut Cur) -> Result<Vec<Event>> {
    let mut out = Vec::new();
    loop {
        let t = r.be16()?;
        let i = r.be16()?;
        let a = r.be16()?;
        let b = r.be16()?;
        let c = r.be16()?;
        if t == 0 {
            break;
        }
        let s = if t == ev::NEXT_SCENE && i != 0 { Some(r.cstr()?) } else { None };
        out.push(Event { t, i, a, b, c, s });
    }
    Ok(out)
}

impl Fant {
    /// Parse a FANT file starting at `offset` in `bytes`. Reads may run past the logical end of
    /// the chunk (as in the TS, archive chunks are parsed in place inside the whole archive).
    pub fn parse(bytes: &[u8], offset: usize) -> Result<Fant> {
        if slice(bytes, offset, 4).ok() != Some(b"FANT") {
            return Err(Error::BadSignature { what: "FANT", offset });
        }
        let mut r = Cur::new(bytes, offset + 4);
        let version = r.be16()?;
        let compact = r.be16()? != 0;
        r.skip(26)?;
        let names = if compact {
            None
        } else {
            let mut t: [Vec<String>; 10] = Default::default();
            for slot in t.iter_mut() {
                *slot = r.names()?;
            }
            Some(NameTables(t))
        };
        let action = events(&mut r)?;
        let actor = events(&mut r)?;
        let scene = events(&mut r)?;
        let n_codes = r.be16()?;
        let mut codes = Vec::new();
        for _ in 0..n_codes.max(0) {
            let name_idx = r.be16()?;
            let mut tokens = Vec::new();
            let mut literals = Vec::new();
            loop {
                let t = r.be16()? as u16;
                if t == 0 {
                    break;
                }
                tokens.push(t);
                if t & 0xf000 == 0xe000 {
                    let len = (t & 0xfff) as usize;
                    let padded = ((len + 1) >> 1) << 1;
                    literals.push(slice(r.b, r.p, padded)?[..len].to_vec());
                    r.p += padded;
                }
            }
            let nl = r.be16()?;
            let mut lines = Vec::new();
            for _ in 0..nl.max(0) {
                lines.push(r.cstr()?);
            }
            codes.push(Code { name_idx, tokens, literals, lines });
        }
        let rep = events(&mut r)?;
        let mut sounds = Vec::new();
        while r.u8()? != 0 {
            let name_idx = r.le16()?;
            let flags = r.le16u()?;
            let rate_field = r.le16u()?;
            let length = r.le32()?;
            let volume = r.le16()?;
            if length < 0 {
                return Err(Error::Invalid("negative sound length"));
            }
            sounds.push(SoundInfo { name_idx, flags, rate_field, length, volume, data_offset: r.p });
            r.skip(length as usize)?;
        }
        let world = if r.be16()? != 0 {
            let n = SECTORS_PER_SIDE * SECTORS_PER_SIDE;
            let raw = slice(r.b, r.p, n * 2)?;
            let sector_map = raw.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            r.p += n * 2;
            let section_count = r.be32()?;
            let section_count = usize::try_from(section_count).map_err(|_| Error::Invalid("negative section count"))?;
            let sections = slice(r.b, r.p, section_count.checked_mul(10).ok_or(Error::Invalid("section count"))?)?.to_vec();
            r.p += section_count * 10;
            let n_cam = r.le16()?;
            let mut cameras = Vec::new();
            for _ in 0..n_cam.max(0) {
                cameras.push(Camera {
                    x: r.le16()?,
                    y: r.le16()?,
                    z: r.le16()?,
                    ax: r.le16()?,
                    ay: r.le16()?,
                    az: r.le16()?,
                    f: r.le16()?,
                });
            }
            let mut map_areas = Vec::new();
            while r.u8()? != 0 {
                let name_idx = r.le16()?;
                let n = r.le16()?;
                let mut values = Vec::new();
                // As in the TS: at most 10 values are read and any excess is NOT skipped.
                for _ in 0..n.clamp(0, 10) {
                    values.push(r.le16()?);
                }
                map_areas.push(MapArea { name_idx, values });
            }
            Some(World { sector_map, sections, section_count, cameras, map_areas })
        } else {
            None
        };
        Ok(Fant { version, compact, names, action, actor, scene, rep, codes, sounds, world, start: offset, end: r.p })
    }
}
