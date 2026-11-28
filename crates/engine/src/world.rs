//! The sector map: floor heights, which camera covers a position, walkability.
use crate::math::{atan2_16, sin_cos16f, wrap16, V3};
use ecstatica_formats::fant::{SectionRecord, World, SECTORS_PER_SIDE};

pub const SECTOR: f32 = 512.0;

/// Sector `(col, row)` containing world (x, z); `None` outside the map.
pub fn sector_at(x: f32, z: f32) -> Option<(usize, usize)> {
    let c = ((x + 32768.0) / SECTOR).floor();
    let r = ((z + 32768.0) / SECTOR).floor();
    let n = SECTORS_PER_SIDE as f32;
    if (0.0..n).contains(&c) && (0.0..n).contains(&r) {
        Some((c as usize, r as usize))
    } else {
        None
    }
}

pub fn sector_index(col: usize, row: usize) -> usize {
    row * SECTORS_PER_SIDE + col
}

/// Centre of a sector in world x/z.
pub fn sector_centre(col: usize, row: usize) -> (f32, f32) {
    (
        col as f32 * SECTOR - 32768.0 + SECTOR / 2.0,
        row as f32 * SECTOR - 32768.0 + SECTOR / 2.0,
    )
}

/// World y (down-positive) of a record's floor: `y = (0x80 − h) << 7` (docs/re/05-world.md, verified
/// live; also confirmed by examples/calibrate.rs: unprojected ground pixels sit on this plane).
pub fn floor_y(r: &SectionRecord) -> f32 {
    (128.0 - r.height() as f32) * 128.0
}

/// Height units of a world y: `hy = (−y >> 7) + 0x80`.
pub fn height_units(y: f32) -> i32 {
    ((-(y as i32)) >> 7) + 0x80
}

/// Surface kinds that block movement (FloorYForThing 0x2da43: b4 ∈ {1, 2, 9, 10}).
pub fn is_blocking(r: &SectionRecord) -> bool {
    matches!(r.kind(), 1 | 2 | 9 | 10)
}

/// Largest floor change MoveThing accepts, up or down (0x100, docs/re/05-world.md).
pub const MAX_STEP: f32 = 256.0;

/// Collision radius of the hero (thing+0x94): 200, read from live memory (see
/// `thing::DEFAULT_RADIUS`).
pub const HERO_RADIUS: f32 = crate::thing::DEFAULT_RADIUS;

/// Does a record's shape (byte 1) cover local cell coordinates (lx, lz) ∈ [−256, 255]?
pub fn covers(shape: u8, lx: i32, lz: i32) -> bool {
    match shape {
        0 => false,
        1 => true,
        2 => lx >= lz,
        3 => lx <= -lz,
        4 => lx > -lz,
        5 => lx < lz,
        m => {
            let bit = match (lx > 0, lz > 0) {
                (true, true) => 4,
                (true, false) => 1,
                (false, true) => 8,
                (false, false) => 2,
            };
            m & bit != 0
        }
    }
}

/// FindSection (0x2d8ce): among the records covering (x, z) whose bottom (byte 3) is not above the
/// point, the one with the highest top (byte 0).
pub fn find_section(w: &World, x: f32, y: f32, z: f32) -> Option<SectionRecord> {
    find_section_idx(w, x, y, z).and_then(|i| w.section(i))
}

/// [`find_section`] returning the global section index (needed for codes, visibility and MapAreas).
pub fn find_section_idx(w: &World, x: f32, y: f32, z: f32) -> Option<usize> {
    let (c, r) = sector_at(x, z)?;
    let (xi, zi) = (x.floor() as i32, z.floor() as i32);
    let (lx, lz) = ((xi & 0x1ff) - 256, (zi & 0x1ff) - 256);
    let hy = height_units(y);
    let mut best: Option<(usize, u8)> = None;
    for (i, rec) in cell_records(w, sector_index(c, r)) {
        if covers(rec.0[1], lx, lz)
            && (rec.0[3] as i32) <= hy + 1
            && best.is_none_or(|(_, h)| rec.height() > h)
        {
            best = Some((i, rec.height()));
        }
    }
    best.map(|b| b.0)
}

/// Records of a cell: from `sector_map[cell]` up to and including the first record whose code
/// word has bit 15 set ("last record of this cell", docs/re/05). Cells share record runs, so the
/// next cell's start index is not an end marker. 0xffff = empty cell.
pub fn cell_records(w: &World, sector: usize) -> impl Iterator<Item = (usize, SectionRecord)> + '_ {
    let start = w
        .sector_map
        .get(sector)
        .copied()
        .filter(|&s| s != 0xffff)
        .map_or(usize::MAX, |s| s as usize);
    let mut done = start == usize::MAX;
    (0..32usize).map_while(move |k| {
        if done {
            return None;
        }
        let i = start + k;
        let rec = w.section(i)?;
        if rec.0[7] & 0x80 != 0 {
            done = true;
        }
        Some((i, rec))
    })
}

/// Code word of a section record (file bytes 6..7, LE): bits 0..13 = the code's name index used
/// directly (the merge table 0xc2dec is the identity), 0x3fff = none; **0 is a valid code**
/// (docs/re/05 rev 6, verified live: start cell (93,50) word 0xc0a0 → code 159 `intro`, forge
/// cell (79,58) → code 29 `forge3`). Returns the code index.
pub fn section_code(r: &SectionRecord) -> Option<usize> {
    let w = u16::from_le_bytes([r.0[6], r.0[7]]) & 0x3fff;
    (w != 0x3fff).then_some(w as usize)
}

/// Movement blockers at the start of a code (FloorYForThing 0x2da43 scans only the *leading*
/// block tokens and stops at token 0 or the first other token, docs/re/05 rev 6): `BlockActor t`
/// (0x40), `BlockWanderers` (0x41, things with thing-flag 2) and `BlockAll` (0x42, every thing
/// except the hero).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodeBlocks {
    pub actors: Vec<u16>,
    pub flag2: bool,
    pub all: bool,
}

impl CodeBlocks {
    pub fn scan(tokens: &[u16]) -> CodeBlocks {
        let mut b = CodeBlocks::default();
        let mut i = 0;
        while let Some(&t) = tokens.get(i) {
            match t {
                0x40 => {
                    if let Some(&a) = tokens.get(i + 1) {
                        if a >> 12 == 2 {
                            b.actors.push(a & 0xfff);
                        }
                    }
                    i += 2;
                }
                0x41 => {
                    b.flag2 = true;
                    i += 1;
                }
                0x42 => {
                    b.all = true;
                    i += 1;
                }
                _ => break,
            }
        }
        b
    }
    pub fn is_empty(&self) -> bool {
        self.actors.is_empty() && !self.flag2 && !self.all
    }
    /// Does this code block thing `m`?
    pub fn blocks(&self, m: &Mover) -> bool {
        (self.all && !m.is_hero) || (self.flag2 && m.flag2) || self.actors.contains(&(m.thing as u16))
    }
}

/// Run-time world state the movement code needs: working heights (+7, rewritten by MapAreaHeight)
/// and the per-code blockers.
pub struct Ground<'a> {
    pub w: &'a World,
    /// Working height per section (starts as byte 0).
    pub heights: &'a [u8],
    /// Blockers per code index.
    pub blocks: &'a [CodeBlocks],
}

/// Who is moving (for BlockActor / BlockAll).
#[derive(Clone, Copy, Debug)]
pub struct Mover {
    pub thing: usize,
    pub is_hero: bool,
    /// Thing flag 0x0002.
    pub flag2: bool,
}

/// FloorYForThing results for walls / blocked sections and for "no section".
pub const FLOOR_WALL: f32 = -32768.0;
pub const FLOOR_NONE: f32 = 32767.0;

impl Ground<'_> {
    fn blocked_by_code(&self, rec: &SectionRecord, m: &Mover) -> bool {
        section_code(rec).and_then(|c| self.blocks.get(c)).is_some_and(|b| b.blocks(m))
    }

    /// FloorYForThing 0x2da43 exactly: (floor y, blocked-by-code). A section whose leading block
    /// tokens block `m` → (−0x8000, true) — the caller then sets "bumped" (+0x132) to 150;
    /// surface kinds 1/2/9/10 → −0x8000; no section → 0x7fff; else `(0x80 − h) << 7` with the
    /// working height. `m = None` (the final MoveThing test) ignores the code blockers.
    pub fn floor_y_for(&self, x: f32, y: f32, z: f32, m: Option<&Mover>) -> (f32, bool) {
        let Some((i, r)) = find_section_idx(self.w, x, y, z).and_then(|i| self.w.section(i).map(|r| (i, r))) else {
            return (FLOOR_NONE, false);
        };
        if m.is_some_and(|m| self.blocked_by_code(&r, m)) {
            return (FLOOR_WALL, true);
        }
        if is_blocking(&r) {
            return (FLOOR_WALL, false);
        }
        let h = self.heights.get(i).copied().unwrap_or(r.height());
        ((128.0 - h as f32) * 128.0, false)
    }

    /// [`Ground::floor_y_for`] as a result: `Err(true)` = wall / blocked (−0x8000), `Err(false)` =
    /// no section (0x7fff).
    pub fn floor_for_thing(&self, x: f32, y: f32, z: f32, m: &Mover) -> Result<f32, bool> {
        match self.floor_y_for(x, y, z, Some(m)) {
            (f, _) if f == FLOOR_WALL => Err(true),
            (f, _) if f == FLOOR_NONE => Err(false),
            (f, _) => Ok(f),
        }
    }
}

/// FloorYForThing without run-time state (static heights, no code blockers).
pub fn floor_for_thing(w: &World, x: f32, y: f32, z: f32) -> Result<f32, bool> {
    let g = Ground { w, heights: &[], blocks: &[] };
    g.floor_for_thing(x, y, z, &Mover { thing: 0, is_hero: true, flag2: false })
}

/// AngleDist 0x1b9c6 angle: `Atan2(dz, dx)`, i.e. 0 = +x, 0x4000 = +z (docs/re/05 rev 6) — not the
/// behaviour yaw convention (0 = +z).
pub fn angle_dist(dx: f32, dz: f32) -> f32 {
    atan2_16(dz, dx)
}

/// Result of [`move_thing`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moved {
    pub pos: V3,
    /// Blocked on both sides (thing flag 4 in the original).
    pub stuck: bool,
}

/// MoveThing 0x2db4e exactly as docs/re/05 rev 6: solid things within ¾ of the summed radii and
/// the five floor probes (mv, mv ± 0x1000, mv ± 0x3000 at distance R, cos → x / sin → z in the
/// AngleDist convention) collect blocked directions; "bumped" (`bump`, +0x132) becomes 150 when a
/// probe lands in a section whose code blocks the thing and `rand100()` when a blocker lies within
/// ±0x1000 of the move direction while it is 0; slide along the closest blocker; the final
/// position must be within 0x100 of the floor (no code blockers there) and y snaps to it.
/// `solids` = (position, radius) of the other solid things (flag 0x1000, not dead) in world-list
/// order.
#[allow(clippy::too_many_arguments)]
pub fn move_thing(
    g: &Ground,
    m: &Mover,
    pos: V3,
    delta: V3,
    radius: f32,
    solids: &[(V3, f32)],
    bump: &mut i32,
    rand100: &mut dyn FnMut() -> i32,
) -> Moved {
    move_thing_ex(g, m, pos, delta, radius, solids, bump, rand100, false)
}

/// [`move_thing`] with the optional bug fix of the "stuck" rule (enhancement `BugFixes`, see
/// `crates/engine/BUGFIXES.md`, fix 2). The original declares a mover stuck as soon as blockers
/// lie on *both* sides within ±90° of the move — also when they are only the ±67.5° side probes
/// or solid things beside it while the way straight ahead is free, so a creature (or the hero)
/// in a passage narrower than ≈ 370 units, or between a ledge and another creature, cannot move
/// at all (soak: skelton4, spiderman, devil11). With `fix_narrow` such a mover goes straight on
/// (no slide) when no blocker lies strictly within ±22.5° of the move (the straight probe and
/// any solid thing ahead); every other case, the bumped timer and the final floor test are
/// unchanged.
#[allow(clippy::too_many_arguments)]
pub fn move_thing_ex(
    g: &Ground,
    m: &Mover,
    pos: V3,
    delta: V3,
    radius: f32,
    solids: &[(V3, f32)],
    bump: &mut i32,
    rand100: &mut dyn FnMut() -> i32,
    fix_narrow: bool,
) -> Moved {
    let (mut dx, mut dz) = (delta[0], delta[2]);
    let mut out = Moved { pos, stuck: false };
    let y0 = pos[1];
    let mut blocked: Vec<f32> = Vec::new();
    for &(op, orad) in solids {
        let d = [op[0] - pos[0], op[1] - pos[1], op[2] - pos[2]];
        let lim = (((orad + radius) as i32 * 3) >> 2) as f32;
        if d[0].abs() < lim && d[1].abs() < lim && d[2].abs() < lim {
            let dist = (d[0] * d[0] + d[2] * d[2]).sqrt();
            if dist < lim && blocked.len() < 50 {
                blocked.push(angle_dist(d[0], d[2]));
            }
        }
    }
    let mv = angle_dist(dx, dz);
    let r = radius as i64;
    for k in [0.0, 4096.0, -4096.0, 12288.0, -12288.0] {
        let a = wrap16(mv + k);
        let ai = a.round() as i64;
        let px = pos[0] + ((crate::fixed::cos(ai) * r) >> 14) as f32;
        let pz = pos[2] + ((crate::fixed::sin(ai) * r) >> 14) as f32;
        let (fy, code) = g.floor_y_for(px, y0, pz, Some(m));
        if code {
            *bump = 150;
        }
        if (fy - y0).abs() > MAX_STEP && blocked.len() < 50 {
            blocked.push(a);
        }
    }
    let mut best: Option<(f32, f32)> = None;
    let mut ahead = false;
    for &b in &blocked {
        let diff = wrap16(mv - b);
        ahead |= diff.abs() < 4096.0;
        if diff.abs() <= 4096.0 && *bump == 0 {
            *bump = rand100();
        }
        if (-16384.0..=16384.0).contains(&diff) {
            match best {
                Some((_, bd)) if (diff < 0.0) != (bd < 0.0) => out.stuck = true,
                Some((_, bd)) if diff.abs() >= bd.abs() => {}
                _ => best = Some((b, diff)),
            }
        }
    }
    if out.stuck {
        if !fix_narrow || ahead {
            return out;
        }
        // fixed: the way straight ahead is free → go straight on, not stuck
        out.stuck = false;
    } else if let Some((b, bd)) = best {
        let perp = b + if bd < 0.0 { -16384.0 } else { 16384.0 };
        let (s, c) = sin_cos16f(perp);
        let k = (c * dx + s * dz).abs();
        dx = c * k;
        dz = s * k;
    }
    let (nx, nz) = (pos[0] + dx, pos[2] + dz);
    let (fy, _) = g.floor_y_for(nx, y0, nz, None);
    if (fy - y0).abs() <= MAX_STEP {
        out.pos = [nx, fy, nz];
    }
    out
}

/// All sectors covered by camera `cam`.
pub fn camera_sectors(w: &World, cam: u8) -> Vec<(usize, usize, SectionRecord)> {
    let mut out = Vec::new();
    for row in 0..SECTORS_PER_SIDE {
        for col in 0..SECTORS_PER_SIDE {
            for (_, r) in cell_records(w, sector_index(col, row)) {
                if r.camera() == cam {
                    out.push((col, row, r));
                    break;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sectors() {
        assert_eq!(sector_at(-32768.0, -32768.0), Some((0, 0)));
        assert_eq!(sector_at(-8448.0, -15616.0), Some((47, 33)));
        assert_eq!(sector_at(32768.0, 0.0), None);
        let (x, z) = sector_centre(47, 33);
        assert_eq!(sector_at(x, z), Some((47, 33)));
    }
    #[test]
    fn shapes() {
        assert!(covers(1, 0, 0) && !covers(0, 0, 0));
        assert!(covers(2, 10, -10) && !covers(2, -10, 10));
        assert!(covers(6, 10, 10) && covers(6, -10, -10) && !covers(6, 10, -10)); // bits 4|2
        assert_eq!(height_units(1536.0), 116);
        assert_eq!(height_units(0.0), 128);
    }
    #[test]
    fn floor() {
        assert_eq!(
            floor_y(&SectionRecord([116, 1, 162, 0, 4, 4, 233, 0, 255, 63])),
            1536.0
        );
        assert_eq!(
            floor_y(&SectionRecord([128, 1, 2, 0, 4, 4, 0, 0, 0, 0])),
            0.0
        );
    }
}

#[cfg(test)]
mod rev6_tests {
    use super::*;
    #[test]
    fn code_word_zero_is_a_code() {
        let rec = |w: u16| SectionRecord([128, 1, 0, 0, 4, 4, w as u8, (w >> 8) as u8, 0, 0]);
        assert_eq!(section_code(&rec(0)), Some(0));
        assert_eq!(section_code(&rec(0x3fff)), None);
        assert_eq!(section_code(&rec(0xc09f)), Some(159)); // in memory 0xc0a0 = code + 1
        assert_eq!(section_code(&rec(0x001d)), Some(29));
    }
    #[test]
    fn only_leading_block_tokens_and_blockall_spares_the_hero() {
        // BlockAll; BlockActor 0x2005; then a statement — a later BlockWanderers is not read
        let b = CodeBlocks::scan(&[0x42, 0x40, 0x2005, 0x10, 0x41]);
        assert!(b.all && !b.flag2 && b.actors == vec![5]);
        let hero = Mover { thing: 0, is_hero: true, flag2: false };
        let wolf = Mover { thing: 7, is_hero: false, flag2: false };
        assert!(!b.blocks(&hero));
        assert!(b.blocks(&wolf));
        assert!(CodeBlocks::scan(&[0x10, 0x42]).is_empty());
    }
    #[test]
    fn angle_dist_convention() {
        assert_eq!(angle_dist(100.0, 0.0), 0.0); // +x
        assert!((angle_dist(0.0, 100.0) - 16384.0).abs() < 1e-3); // +z
    }
}
