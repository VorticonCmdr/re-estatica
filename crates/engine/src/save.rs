//! Saved games in the original `saved\NNNN.ecs` layout (Save 0x33425 / Load 0x33902,
//! docs/re/10-frontend-save.md "Saved games"), plus an engine extension block for an exact
//! restore.
//!
//! File = the original layout up to and including the 0x1234 end marker (description, female
//! flag, 80×50 thumbnail, actor dump as big-endian FANT events, repertoires in use, playing
//! scenes, per-thing records with the running action and holder, 1000 scene state words, 500
//! persistent thing records, map-area heights, tune), then the extension (`RSX2` + the engine's
//! full state with exact f32 values), then an 8-byte trailer `RSXT` + u32 LE offset of the
//! extension. The original's loader stops at the end marker, so these files stay loadable by
//! it; files without the trailer (real saves) are loaded from the original layout alone
//! (verified against two real DOS saves, see [`Game::load_original`]).
//!
//! The engine itself does no I/O: the menu reads and writes slots through a [`SaveStore`] the
//! shell provides ([`Game::set_save_store`]); the default keeps them in memory.
use crate::actor::{ActionData, Actor, PartDef, PartState, PartVals, PointDef, Runner, Skeleton, TriDef};
use crate::game::{Game, HERO};
use crate::math::*;
use crate::scene::SceneState;
use crate::text::{Line, Overlay};
use crate::thing::{HeldPose, Thing};
use crate::WIDTH;
use ecstatica_formats::fant::{ev, Event, NameKind};
use std::collections::BTreeMap;
use std::rc::Rc;

/// Save slots offered by the menu (the original: slots 0…9).
pub const SLOTS: usize = 10;
/// End-of-file marker of the original layout.
pub const END_MARKER: i16 = 0x1234;
/// Extension block magic: RSX2 (milestone 4: triangle ids) — RSX1 blocks still load.
const EXT_MAGIC: &[u8; 4] = b"RSX2";
const EXT_MAGIC_V1: &[u8; 4] = b"RSX1";
const TRAILER_MAGIC: &[u8; 4] = b"RSXT";
const DESC_LEN: usize = 26;
const THUMB_W: usize = 80;
const THUMB_H: usize = 50;
const SCENE_WORDS: usize = 1000;
const THING_WORDS: usize = 500;

/// Where the menu's save slots live. Shells implement this over their storage (browser
/// `localStorage`, files…); the engine never does I/O itself.
pub trait SaveStore {
    /// Bytes of slot `slot` (0…9), `None` if empty.
    fn load(&mut self, slot: usize) -> Option<Vec<u8>>;
    /// Store slot `slot`.
    fn store(&mut self, slot: usize, data: Vec<u8>) -> Result<(), String>;
}

/// Slots kept in memory for the session (the default store).
#[derive(Clone, Debug, Default)]
pub struct MemoryStore {
    pub slots: Vec<Option<Vec<u8>>>,
}

impl SaveStore for MemoryStore {
    fn load(&mut self, slot: usize) -> Option<Vec<u8>> {
        self.slots.get(slot).cloned().flatten()
    }
    fn store(&mut self, slot: usize, data: Vec<u8>) -> Result<(), String> {
        if slot >= SLOTS {
            return Err(format!("slot {slot} out of range"));
        }
        if self.slots.len() <= slot {
            self.slots.resize(slot + 1, None);
        }
        self.slots[slot] = Some(data);
        Ok(())
    }
}

/// Description (≤ 25 chars) and 80×50 column-major thumbnail of a saved game.
pub fn header(b: &[u8]) -> Option<(String, Vec<u8>)> {
    let d = b.get(..DESC_LEN)?;
    let end = d.iter().position(|&c| c == 0).unwrap_or(25).min(25);
    let desc: String = d[..end].iter().map(|&c| c as char).collect();
    let thumb = b.get(DESC_LEN + 2..DESC_LEN + 2 + THUMB_W * THUMB_H)?.to_vec();
    Some((desc, thumb))
}

// ───────────────────────────── byte helpers ─────────────────────────────

#[derive(Default)]
struct W(Vec<u8>);

impl W {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn b(&mut self, v: bool) {
        self.0.push(v as u8);
    }
    fn i16(&mut self, v: i16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn i32(&mut self, v: i32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn i64(&mut self, v: i64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.0.extend_from_slice(&v.to_bits().to_le_bytes());
    }
    fn f64(&mut self, v: f64) {
        self.0.extend_from_slice(&v.to_bits().to_le_bytes());
    }
    fn usize(&mut self, v: usize) {
        self.u32(v as u32);
    }
    fn str(&mut self, s: &str) {
        let b = s.as_bytes();
        self.u32(b.len() as u32);
        self.0.extend_from_slice(b);
    }
    fn v3(&mut self, v: V3) {
        v.iter().for_each(|&x| self.f32(x));
    }
    fn m3(&mut self, m: &M3) {
        m.iter().flatten().for_each(|&x| self.f32(x));
    }
    fn opt_usize(&mut self, v: Option<usize>) {
        self.i64(v.map_or(-1, |x| x as i64));
    }
    /// A FANT event, big-endian (type, i, a, b, c).
    fn ev(&mut self, t: i16, i: i16, a: i16, b: i16, c: i16) {
        for v in [t, i, a, b, c] {
            self.0.extend_from_slice(&v.to_be_bytes());
        }
    }
}

struct R<'a> {
    b: &'a [u8],
    p: usize,
    /// Reading an RSX1 extension block (no triangle ids).
    v1: bool,
}

type Res<T> = Result<T, String>;

impl<'a> R<'a> {
    fn new(b: &'a [u8]) -> Self {
        R { b, p: 0, v1: false }
    }
    fn take(&mut self, n: usize) -> Res<&'a [u8]> {
        let s = self
            .b
            .get(self.p..self.p.checked_add(n).ok_or("overflow")?)
            .ok_or_else(|| format!("saved game truncated at byte {}", self.p))?;
        self.p += n;
        Ok(s)
    }
    fn arr<const N: usize>(&mut self) -> Res<[u8; N]> {
        let mut a = [0u8; N];
        a.copy_from_slice(self.take(N)?);
        Ok(a)
    }
    fn u8(&mut self) -> Res<u8> {
        Ok(self.take(1)?[0])
    }
    fn b(&mut self) -> Res<bool> {
        Ok(self.u8()? != 0)
    }
    fn i16(&mut self) -> Res<i16> {
        Ok(i16::from_le_bytes(self.arr()?))
    }
    fn i16be(&mut self) -> Res<i16> {
        Ok(i16::from_be_bytes(self.arr()?))
    }
    fn u16(&mut self) -> Res<u16> {
        Ok(u16::from_le_bytes(self.arr()?))
    }
    fn i32(&mut self) -> Res<i32> {
        Ok(i32::from_le_bytes(self.arr()?))
    }
    fn u32(&mut self) -> Res<u32> {
        Ok(u32::from_le_bytes(self.arr()?))
    }
    fn u64(&mut self) -> Res<u64> {
        Ok(u64::from_le_bytes(self.arr()?))
    }
    fn i64(&mut self) -> Res<i64> {
        Ok(i64::from_le_bytes(self.arr()?))
    }
    fn f32(&mut self) -> Res<f32> {
        Ok(f32::from_bits(self.u32()?))
    }
    fn f64(&mut self) -> Res<f64> {
        Ok(f64::from_bits(self.u64()?))
    }
    /// A count / index, bounded to keep bad data from allocating wildly.
    fn usize(&mut self, max: usize) -> Res<usize> {
        let v = self.u32()? as usize;
        if v > max {
            return Err(format!("value {v} out of range at byte {}", self.p));
        }
        Ok(v)
    }
    fn str(&mut self) -> Res<String> {
        let n = self.usize(1 << 16)?;
        Ok(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
    fn v3(&mut self) -> Res<V3> {
        Ok([self.f32()?, self.f32()?, self.f32()?])
    }
    fn m3(&mut self) -> Res<M3> {
        let mut m = [[0.0; 3]; 3];
        for row in &mut m {
            for x in row.iter_mut() {
                *x = self.f32()?;
            }
        }
        Ok(m)
    }
    fn opt_usize(&mut self, max: usize) -> Res<Option<usize>> {
        let v = self.i64()?;
        if v < 0 {
            Ok(None)
        } else if v as usize > max {
            Err(format!("index {v} out of range"))
        } else {
            Ok(Some(v as usize))
        }
    }
    fn ev(&mut self) -> Res<Event> {
        let t = self.i16be()?;
        let i = self.i16be()?;
        let a = self.i16be()?;
        let b = self.i16be()?;
        let c = self.i16be()?;
        Ok(Event { t, i, a, b, c, s: None })
    }
}

/// f32 world value → i16 (rounded, clamped).
fn q(x: f32) -> i16 {
    if x.is_finite() {
        x.round().clamp(-32768.0, 32767.0) as i16
    } else {
        0
    }
}

/// f32 angle → 16-bit angle word.
fn qa(x: f32) -> i16 {
    if x.is_finite() {
        (x.round() as i64 & 0xffff) as u16 as i16
    } else {
        0
    }
}

/// Matrix element → 1.14 fixed point.
fn qm(x: f32) -> i16 {
    q(x * 16384.0)
}

// ───────────────────────────── save ─────────────────────────────

impl Game {
    /// Replace the store the menu's save / load requesters use.
    pub fn set_save_store(&mut self, store: Box<dyn SaveStore>) {
        self.store = store;
    }

    /// Serialise the game in the original `.ecs` layout (+ exact-state extension).
    pub fn save_state(&self) -> Vec<u8> {
        self.save_state_named(&self.auto_name())
    }

    fn auto_name(&self) -> String {
        format!("View {}", self.cam)
    }

    /// [`Game::save_state`] with a description (≤ 25 characters are kept).
    pub fn save_state_named(&self, name: &str) -> Vec<u8> {
        let mut w = W::default();
        // 26 bytes description: strncpy 25 + one 0 byte
        let mut desc = [0u8; DESC_LEN];
        for (k, c) in name.chars().filter(|c| c.is_ascii()).take(25).enumerate() {
            desc[k] = c as u8;
        }
        w.0.extend_from_slice(&desc);
        w.i16(self.female as i16);
        // thumbnail: 80 columns × 50 rows, column-major, pixel (4x, 4y) of the displayed page
        for x in 0..THUMB_W {
            for y in 0..THUMB_H {
                w.u8(self.snapshot.get(4 * y * WIDTH + 4 * x).copied().unwrap_or(0));
            }
        }
        let world = self.world_order();
        for &i in &world {
            if let Some(t) = self.things[i].as_ref() {
                write_actor(&mut w, t);
            }
        }
        w.ev(0, 0, 0, 0, 0);
        // repertoires in use
        let mut reps: Vec<i32> = world
            .iter()
            .filter_map(|&i| self.things[i].as_ref().map(|t| t.rep_idx))
            .filter(|&r| r >= 0)
            .collect();
        reps.sort_unstable();
        reps.dedup();
        reps.iter().for_each(|&r| w.i16(r as i16));
        w.i16(-1);
        // scenes in the playing list
        for (s, st) in self.scene_state.iter().enumerate() {
            if st.playing() {
                w.i16(s as i16);
            }
        }
        w.i16(-1);
        // per world thing
        for &i in &world {
            let Some(t) = self.things[i].as_ref() else { continue };
            let a = &t.actor;
            w.i16(i as i16);
            w.i16(t.mode as i16);
            a.pos.iter().for_each(|&v| w.i16(q(v)));
            a.run.ref_pos.iter().for_each(|&v| w.i16(q(v)));
            a.ang.iter().for_each(|&v| w.i16(qa(v)));
            w.i16(a.slot as i16);
            w.i16(t.wander_turn as i16);
            w.i16(t.timer as i16);
            w.i16(t.wander_turn as i16);
            w.i16(t.aggression as i16);
            w.i16(t.hp.clamp(-32768, 32767) as i16);
            w.i16(t.full_hp.clamp(-32768, 32767) as i16);
            w.i16(t.hand_state as i16);
            for col in 0..3 {
                for row in &a.run.ref_m {
                    w.i16(qm(row[col]));
                }
            }
            let flags = |act: &ActionData| {
                let mut f = act.flags & !1;
                if act.flags & 1 != 0 && !a.run.no_loop {
                    f |= 1;
                }
                if t.forced {
                    f |= 0x40;
                }
                if a.run.finished {
                    f |= 0x400;
                }
                f as i16
            };
            match (&a.run.action, t.scene) {
                (Some(act), Some(s)) => {
                    w.u8(1);
                    w.i16(s as i16);
                    w.i16(a.run.t.min(0x7fff) as i16);
                    w.i16(flags(act));
                }
                (Some(act), None) if act.index >= 0 => {
                    w.u8(2);
                    w.i16(act.index as i16);
                    w.i16(a.run.t as u16 as i16);
                    w.i16(flags(act));
                }
                _ => w.u8(0),
            }
            match t.held_by {
                Some((h, p)) => {
                    w.i16(h as i16);
                    w.i16(p as i16);
                }
                None => w.i16(-1),
            }
        }
        w.i16(-1);
        // 1000 scene state words
        for s in 0..SCENE_WORDS {
            let st = self.scene_state.get(s).copied().unwrap_or_default();
            w.u16((st.started as u16) << 1 | (st.finished as u16) << 2 | (st.flag as u16) << 3);
        }
        // 500 persistent thing records
        for i in 0..THING_WORDS {
            // refreshed from every loaded thing; the arrays of never-loaded things are zero (BSS)
            match self.things.get(i).and_then(|t| t.as_ref()).filter(|t| t.loaded) {
                Some(t) => {
                    w.i16((t.known as i16) << 1 | (t.dead_bit as i16) << 2);
                    for k in 0..3 {
                        w.i16(q(t.actor.pos[k]));
                        w.i16(qa(t.actor.ang[k]));
                    }
                    w.i16(t.rep_idx as i16);
                    w.i16(t.hp.clamp(-32768, 32767) as i16);
                    w.u16(t.pose_source);
                }
                None => (0..10).for_each(|_| w.i16(0)),
            }
        }
        // map areas: id, 10 × (section; working height if != −1)
        // (list 0xb86e8 is built by head insertion: the reverse of the file order)
        let wld = self.assets.world();
        for a in wld.map_areas.iter().rev() {
            w.i16(a.name_idx);
            for k in 0..10 {
                match a.values.get(k).copied().filter(|&v| v >= 0) {
                    Some(sec) => {
                        w.i16(sec);
                        let h = self.heights.get(sec as usize).copied().unwrap_or(0);
                        w.i16(h as i16);
                    }
                    None => w.i16(-1),
                }
            }
        }
        w.i16(-1);
        // [0x45734]: 0 = no tune (tunes are numbered from 1)
        w.i16(self.music.current.unwrap_or(0) as i16);
        w.i16(END_MARKER);
        // ── extension: exact engine state ──
        let ext = w.0.len();
        w.0.extend_from_slice(EXT_MAGIC);
        self.write_ext(&mut w);
        w.0.extend_from_slice(TRAILER_MAGIC);
        w.u32(ext as u32);
        w.0
    }

    fn write_ext(&self, w: &mut W) {
        w.usize(self.hero_idx);
        w.b(self.female);
        w.usize(self.world_list.len());
        self.world_list.iter().for_each(|&i| w.usize(i));
        w.usize(self.scene_state.len());
        for s in &self.scene_state {
            w.b(s.started);
            w.b(s.finished);
            w.u16(s.running);
            w.u16(s.plays);
            w.b(s.flag);
        }
        w.usize(self.heights.len());
        w.0.extend_from_slice(&self.heights);
        w.usize(self.cam);
        w.usize(self.cam_stamp.len());
        self.cam_stamp.iter().for_each(|&s| w.i64(s));
        w.u64(self.clock.ticks);
        w.f64(self.clock.acc);
        w.u32(self.rng);
        w.u32(self.zero_dt as u32);
        w.u64(self.regen_epoch);
        w.opt_usize(self.end_scene);
        w.i32(self.music.current.unwrap_or(-1));
        w.i32(self.wanted_tune.unwrap_or(-1));
        // overlay
        w.usize(self.overlay.lines.len());
        for l in &self.overlay.lines {
            w.i32(l.row);
            w.str(&l.text);
            w.i32(l.colour);
        }
        w.usize(self.overlay.graphics.len());
        for g in &self.overlay.graphics {
            w.str(&g.name);
            w.i32(g.x);
            w.i32(g.y);
        }
        w.u64(self.overlay.last_subtitle);
        // things
        w.usize(self.things.len());
        for t in &self.things {
            match t {
                Some(t) => {
                    w.u8(1);
                    self.write_thing(w, t);
                }
                None => w.u8(0),
            }
        }
    }

    fn write_thing(&self, w: &mut W, t: &Thing) {
        w.str(&t.name);
        write_skel(w, &t.actor.skel);
        let a = &t.actor;
        w.usize(a.parts.len());
        for p in &a.parts {
            write_vals(w, &p.cur);
            w.v3(p.pos);
            w.m3(&p.m);
            w.v3(p.centre);
            w.u8(p.changed);
            w.u8(p.changed_old);
        }
        w.v3(a.pos);
        w.v3(a.ang);
        w.i32(a.slot);
        // running action reference
        let r = &a.run;
        match &r.action {
            None => w.u8(0),
            Some(act) if act.index >= 0 => {
                w.u8(1);
                w.i32(act.index);
            }
            Some(act) => {
                // a scene script: (scene, track)
                let found = t.scene.and_then(|s| {
                    let d = self.scenes.get(s).cloned().flatten()?;
                    let k = d.tracks.iter().position(|tr| Rc::ptr_eq(&tr.action, act))?;
                    Some((s, k))
                });
                match found {
                    Some((s, k)) => {
                        w.u8(2);
                        w.usize(s);
                        w.usize(k);
                    }
                    None => w.u8(0),
                }
            }
        }
        w.u32(r.t);
        w.usize(r.next_key);
        w.u32(r.t_prev);
        w.b(r.finished);
        w.v3(r.last_move);
        w.v3(r.last_rot);
        w.m3(&r.ref_m);
        w.v3(r.ref_pos);
        w.b(r.no_loop);
        w.b(r.chained);
        w.u16(t.flags);
        w.u16(t.data_flags);
        w.i32(t.mode);
        w.i32(t.sub_colour);
        w.i32(t.rep_idx);
        w.i32(t.default_rep);
        w.i32(t.hp);
        w.i32(t.full_hp);
        w.i64(t.left_world.map_or(-1, |v| v as i64));
        t.codes.iter().for_each(|&c| w.i32(c));
        for hp in [t.held_right, t.held_left] {
            w.v3(hp.offset);
            w.v3(hp.rotate);
        }
        match t.held_by {
            Some((h, p)) => {
                w.u8(1);
                w.usize(h);
                w.i32(p);
            }
            None => w.u8(0),
        }
        w.opt_usize(t.scene);
        w.b(t.forced);
        w.i32(t.pending_action.unwrap_or(-1));
        w.b(t.known);
        w.b(t.dead_bit);
        w.i32(t.aggression);
        w.i32(t.timer);
        w.i32(t.decide);
        w.i32(t.wander_turn);
        w.opt_usize(t.pickup);
        w.f32(t.radius);
        w.v3(t.start_pos);
        w.i32(t.bump);
        w.i32(t.hand_state);
        w.u16(t.pose_source);
        w.i16(t.add_bc.0);
        w.i16(t.add_bc.1);
        w.b(t.loaded);
    }
}

fn write_vals(w: &mut W, v: &PartVals) {
    w.v3(v.offset);
    w.v3(v.position);
    w.v3(v.rotate);
    w.v3(v.v1);
    w.v3(v.v2);
    w.u8(v.colour);
    w.u16(v.flags);
}

fn read_vals(r: &mut R) -> Res<PartVals> {
    Ok(PartVals {
        offset: r.v3()?,
        position: r.v3()?,
        rotate: r.v3()?,
        v1: r.v3()?,
        v2: r.v3()?,
        colour: r.u8()?,
        flags: r.u16()?,
    })
}

fn write_skel(w: &mut W, s: &Skeleton) {
    w.str(&s.name);
    w.usize(s.parts.len());
    for p in &s.parts {
        w.i32(p.id);
        w.opt_usize(p.parent);
        w.usize(p.children.len());
        p.children.iter().for_each(|&c| w.usize(c));
        write_vals(w, &p.def);
        w.b(p.cut);
    }
    w.usize(s.roots.len());
    s.roots.iter().for_each(|&c| w.usize(c));
    w.usize(s.points.len());
    for p in &s.points {
        w.i32(p.id);
        w.usize(p.part);
        w.v3(p.offset);
    }
    w.usize(s.tris.len());
    for t in &s.tris {
        t.points.iter().for_each(|&p| w.usize(p));
        w.u8(t.front);
        w.u8(t.back);
        w.u16(t.flags);
        w.i32(t.id);
    }
    w.v3(s.start_position);
    w.i32(s.rep);
}

const MAX_PARTS: usize = 4096;

fn read_skel(r: &mut R) -> Res<Skeleton> {
    let name = r.str()?;
    let n = r.usize(MAX_PARTS)?;
    let mut parts = Vec::with_capacity(n);
    for _ in 0..n {
        let id = r.i32()?;
        let parent = r.opt_usize(n)?;
        let nc = r.usize(n)?;
        let mut children = Vec::with_capacity(nc);
        for _ in 0..nc {
            children.push(r.usize(n.saturating_sub(1))?);
        }
        let def = read_vals(r)?;
        let cut = r.b()?;
        parts.push(PartDef { id, parent: parent.filter(|&p| p < n), children, def, cut });
    }
    let nr = r.usize(n)?;
    let mut roots = Vec::with_capacity(nr);
    for _ in 0..nr {
        roots.push(r.usize(n.saturating_sub(1))?);
    }
    let np = r.usize(MAX_PARTS * 4)?;
    let mut points = Vec::with_capacity(np);
    for _ in 0..np {
        let id = r.i32()?;
        let part = r.usize(n.saturating_sub(1))?;
        points.push(PointDef { id, part, offset: r.v3()? });
    }
    let nt = r.usize(MAX_PARTS * 4)?;
    let mut tris = Vec::with_capacity(nt);
    for _ in 0..nt {
        let pts = [r.usize(np)?, r.usize(np)?, r.usize(np)?];
        if pts.iter().any(|&p| p >= np) {
            return Err("triangle point out of range".into());
        }
        let (front, back, flags) = (r.u8()?, r.u8()?, r.u16()?);
        let id = if r.v1 { tris.len() as i32 } else { r.i32()? };
        tris.push(TriDef { id, points: pts, front, back, flags });
    }
    let start_position = r.v3()?;
    let rep = r.i32()?;
    let mut by_id = BTreeMap::new();
    for (k, p) in parts.iter().enumerate() {
        if !p.cut {
            by_id.insert(p.id, k);
        }
    }
    // structural sanity: no cycles through children (solve recursion)
    let mut seen = vec![0u8; n];
    fn walk(parts: &[PartDef], k: usize, seen: &mut [u8], depth: usize) -> bool {
        if depth > 256 || seen[k] == 1 {
            return false;
        }
        seen[k] = 1;
        let ok = parts[k].children.iter().all(|&c| walk(parts, c, seen, depth + 1));
        seen[k] = 2;
        ok
    }
    for &rt in &roots {
        if seen[rt] == 0 && !walk(&parts, rt, &mut seen, 0) {
            return Err("cyclic skeleton".into());
        }
    }
    Ok(Skeleton { name, parts, by_id, roots, points, tris, start_position, rep })
}

/// The actor dump of one thing (0x2a5c0): thing events, parts depth first with their current
/// and default values and points, then triangles.
fn write_actor(w: &mut W, t: &Thing) {
    let id = t.id as i16;
    let s = &t.actor.skel;
    let v = |x: V3| (q(x[0]), q(x[1]), q(x[2]));
    let va = |x: V3| (qa(x[0]), qa(x[1]), qa(x[2]));
    // c = the object kind word +4: 7 for things (AllocThing), 4 for parts (docs/re/10 rev 6)
    w.ev(ev::ADD_THING, 0, id, t.flags as i16, 7);
    let (a, b, c) = v(t.start_pos);
    w.ev(ev::START_POSITION, 0, a, b, c);
    w.ev(ev::THING_FLAGS, 0, t.flags as i16, 0, t.sub_colour as i16);
    for (ty, x) in [
        (ev::HELD_OFFSET, t.held_right.offset),
        (ev::HELD_ROTATE, t.held_right.rotate),
        (ev::HELD_OFF_LEFT, t.held_left.offset),
        (ev::HELD_ROT_LEFT, t.held_left.rotate),
    ] {
        let (a, b, c) = if ty == ev::HELD_ROTATE || ty == ev::HELD_ROT_LEFT { va(x) } else { v(x) };
        w.ev(ty, 0, a, b, c);
    }
    w.ev(ev::ACTOR_REP, 0, t.rep_idx as i16, 0, 0);
    w.ev(ev::THING_CODE, 0, (t.codes[0] + 1) as i16, (t.codes[1] + 1) as i16, (t.codes[2] + 1) as i16);
    fn part(w: &mut W, t: &Thing, k: usize, top: bool) {
        let s = &t.actor.skel;
        let Some(d) = s.parts.get(k) else { return };
        if d.cut {
            return;
        }
        let cur = t.actor.parts.get(k).map_or(d.def, |p| p.cur);
        let pid = d.id as i16;
        let v = |x: V3| (q(x[0]), q(x[1]), q(x[2]));
        let va = |x: V3| (qa(x[0]), qa(x[1]), qa(x[2]));
        if top {
            w.ev(ev::ADD_PART_TO_THING, 0, pid, cur.flags as i16, 4);
        } else {
            let parent = d.parent.and_then(|p| s.parts.get(p)).map_or(0, |p| p.id as i16);
            w.ev(ev::ADD_PART, parent, pid, cur.flags as i16, 4);
        }
        for (ty, vals) in [(0, cur), (1, d.def)] {
            let off = v(vals.offset);
            let pos = v(vals.position);
            let rot = va(vals.rotate);
            let v1 = v(vals.v1);
            let v2 = v(vals.v2);
            if ty == 0 {
                w.ev(ev::OFFSET, pid, off.0, off.1, off.2);
                w.ev(ev::POSITION, pid, pos.0, pos.1, pos.2);
                w.ev(ev::ROTATE, pid, rot.0, rot.1, rot.2);
                w.ev(ev::VECTOR1, pid, v1.0, v1.1, v1.2);
                w.ev(ev::VECTOR2, pid, v2.0, v2.1, v2.2);
                // three words from +0xcc: colour, 0, max half-axis (+0xd0)
                let rmax = v1.0.max(v1.1).max(v1.2);
                w.ev(ev::COLOUR, pid, vals.colour as i16, 0, rmax);
                w.ev(ev::FLAGS, pid, vals.flags as i16, -1, 0);
            } else {
                w.ev(ev::DEF_OFFSET, pid, off.0, off.1, off.2);
                w.ev(ev::DEF_POSITION, pid, pos.0, pos.1, pos.2);
                w.ev(ev::DEF_ROTATE, pid, rot.0, rot.1, rot.2);
                w.ev(ev::DEF_VECTOR1, pid, v1.0, v1.1, v1.2);
                w.ev(ev::DEF_VECTOR2, pid, v2.0, v2.1, v2.2);
                // the writer copies three words from +0xc4: DEF_COLOUR, DEF_FLAGS, (pointer junk)
                w.ev(ev::DEF_COLOUR, pid, vals.colour as i16, vals.flags as i16, 0);
                w.ev(ev::DEF_FLAGS, pid, vals.flags as i16, -1, 0);
            }
        }
        for p in s.points.iter().filter(|p| p.part == k) {
            let o = v(p.offset);
            // three words of the point record: id, 0, offset x
            w.ev(ev::ADD_POINT, pid, p.id as i16, 0, o.0);
            w.ev(ev::OFFSET_POINT, p.id as i16, o.0, o.1, o.2);
        }
        for &c in &d.children {
            part(w, t, c, false);
        }
    }
    for &r in &s.roots {
        part(w, t, r, true);
    }
    for tri in &s.tris {
        let pid = |n: usize| s.points.get(tri.points[n]).map_or(0, |p| p.id as i16);
        let k = tri.id as i16;
        w.ev(ev::ADD_TRIANGLE, k, pid(0), pid(1), pid(2));
        w.ev(ev::COLOUR_TRIANGLE, k, tri.front as i16, tri.back as i16, 0);
        w.ev(ev::TRIANGLE_FLAGS, k, tri.flags as i16, -1, 0);
    }
}

// ───────────────────────────── load ─────────────────────────────

impl Game {
    /// Restore a game written by [`Game::save_state`] (exactly) or a saved game of the original
    /// (exact up to what its layout stores). On error the current game is left unchanged.
    pub fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        if data.len() < DESC_LEN + 2 + THUMB_W * THUMB_H + 2 {
            return Err("not a saved game (too short)".into());
        }
        let ext = data
            .len()
            .checked_sub(8)
            .filter(|&k| &data[k..k + 4] == TRAILER_MAGIC)
            .map(|k| u32::from_le_bytes([data[k + 4], data[k + 5], data[k + 6], data[k + 7]]) as usize)
            .filter(|&o| matches!(data.get(o..o + 4), Some(m) if m == EXT_MAGIC.as_slice() || m == EXT_MAGIC_V1.as_slice()));
        // validate the original layout first (also for our own files)
        let orig = parse_original(data)?;
        match ext {
            Some(o) => {
                let mut r = R::new(&data[o + 4..data.len() - 8]);
                r.v1 = &data[o..o + 4] == EXT_MAGIC_V1;
                let st = self.read_ext(&mut r)?;
                self.apply_ext(st);
            }
            None => self.load_original(orig),
        }
        self.front = crate::menu::Front::default();
        self.aborted = true;
        self.render();
        Ok(())
    }

    fn read_ext(&mut self, r: &mut R) -> Res<ExtState> {
        let n_things = self.things.len();
        let hero_idx = r.usize(n_things.saturating_sub(1))?;
        let female = r.b()?;
        let nw = r.usize(n_things)?;
        let mut world_list = Vec::with_capacity(nw);
        for _ in 0..nw {
            world_list.push(r.usize(n_things.saturating_sub(1))?);
        }
        let ns = r.usize(self.scene_state.len())?;
        let mut scene_state = vec![SceneState::default(); self.scene_state.len()];
        for st in scene_state.iter_mut().take(ns) {
            st.started = r.b()?;
            st.finished = r.b()?;
            st.running = r.u16()?;
            st.plays = r.u16()?;
            st.flag = r.b()?;
        }
        let nh = r.usize(self.heights.len())?;
        let heights = r.take(nh)?.to_vec();
        let cam = r.usize(self.cam_stamp.len().max(1) + 4096)?;
        let nc = r.usize(self.cam_stamp.len())?;
        let mut cam_stamp = Vec::with_capacity(nc);
        for _ in 0..nc {
            cam_stamp.push(r.i64()?);
        }
        let ticks = r.u64()?;
        let acc = r.f64()?;
        let rng = r.u32()?;
        let skip_ticks = r.u32()?.min(1000);
        let regen_epoch = r.u64()?;
        let end_scene = r.opt_usize(self.scene_state.len())?;
        let tune = r.i32()?;
        let wanted = r.i32()?;
        let nl = r.usize(64)?;
        let mut lines = Vec::new();
        for _ in 0..nl {
            let row = r.i32()?;
            let text = r.str()?;
            let colour = r.i32()?;
            lines.push(Line { row, text, colour });
        }
        let ng = r.usize(64)?;
        let mut graphics = Vec::new();
        for _ in 0..ng {
            let name = r.str()?;
            let x = r.i32()?;
            let y = r.i32()?;
            graphics.push((name, x, y));
        }
        let last_subtitle = r.u64()?;
        let nt = r.usize(n_things)?;
        if nt != n_things {
            return Err("saved game is from another disc".into());
        }
        let mut things = Vec::with_capacity(nt);
        for i in 0..nt {
            things.push(if r.b()? { Some(self.read_thing(r, i)?) } else { None });
        }
        if things.get(hero_idx).is_none_or(|t| t.is_none()) {
            return Err("saved game has no hero".into());
        }
        Ok(ExtState {
            hero_idx,
            female,
            world_list,
            scene_state,
            heights,
            cam,
            cam_stamp,
            ticks,
            acc,
            rng,
            skip_ticks,
            regen_epoch,
            end_scene,
            tune,
            wanted,
            lines,
            graphics,
            last_subtitle,
            things,
        })
    }

    fn read_thing(&mut self, r: &mut R, id: usize) -> Res<Thing> {
        let name = r.str()?;
        let skel = Rc::new(read_skel(r)?);
        let np = r.usize(MAX_PARTS)?;
        if np < skel.parts.len() {
            return Err("part state missing".into());
        }
        let mut parts = Vec::with_capacity(np);
        for _ in 0..np {
            let cur = read_vals(r)?;
            let pos = r.v3()?;
            let m = r.m3()?;
            parts.push(PartState {
                cur,
                pos,
                m,
                mf: crate::actor::qm(&m),
                centre: r.v3()?,
                changed: r.u8()?,
                changed_old: r.u8()?,
            });
        }
        let pos = r.v3()?;
        let ang = r.v3()?;
        let slot = r.i32()?;
        let action: Option<Rc<ActionData>> = match r.u8()? {
            0 => None,
            1 => {
                let a = r.i32()?;
                Some(self.action(a).ok_or_else(|| format!("missing action {a}"))?)
            }
            2 => {
                let s = r.usize(self.scene_state.len())?;
                let k = r.usize(4096)?;
                let d = self.scene(s).ok_or("missing scene")?;
                Some(d.tracks.get(k).ok_or("missing scene track")?.action.clone())
            }
            _ => return Err("bad action reference".into()),
        };
        let mut run = Runner {
            action,
            t: r.u32()?,
            next_key: r.usize(1 << 20)?,
            t_prev: r.u32()?,
            finished: r.b()?,
            last_move: r.v3()?,
            last_rot: r.v3()?,
            ref_m: r.m3()?,
            ref_pos: r.v3()?,
            no_loop: r.b()?,
            chained: r.b()?,
        };
        if let Some(a) = &run.action {
            run.next_key = run.next_key.min(a.keys.len());
        }
        let actor = Actor { skel, parts, pos, ang, run, slot, held_m: None, anim: None };
        let flags = r.u16()?;
        let data_flags = r.u16()?;
        let mode = r.i32()?;
        let sub_colour = r.i32()?;
        let rep_idx = r.i32()?;
        let default_rep = r.i32()?;
        let hp = r.i32()?;
        let full_hp = r.i32()?;
        let left = r.i64()?;
        let codes = [r.i32()?, r.i32()?, r.i32()?];
        let held_right = HeldPose { offset: r.v3()?, rotate: r.v3()? };
        let held_left = HeldPose { offset: r.v3()?, rotate: r.v3()? };
        let held_by = if r.b()? {
            let h = r.usize(self.things.len().saturating_sub(1))?;
            Some((h, r.i32()?))
        } else {
            None
        };
        let scene = r.opt_usize(self.scene_state.len().saturating_sub(1))?;
        let forced = r.b()?;
        let pa = r.i32()?;
        let known = r.b()?;
        let dead_bit = r.b()?;
        let aggression = r.i32()?;
        let timer = r.i32()?;
        let decide = r.i32()?;
        let wander_turn = r.i32()?;
        let pickup = r.opt_usize(self.things.len().saturating_sub(1))?;
        let radius = r.f32()?;
        let start_pos = r.v3()?;
        let bump = r.i32()?;
        let hand_state = r.i32()?;
        let pose_source = r.u16()?;
        let add_bc = (r.i16()?, r.i16()?);
        let loaded = r.b()?;
        let rep = self.rep_table(rep_idx);
        Ok(Thing {
            id,
            name,
            actor,
            flags,
            data_flags,
            mode,
            sub_colour,
            rep_idx,
            default_rep,
            rep,
            hp,
            full_hp,
            left_world: (left >= 0).then_some(left as u64),
            codes,
            held_right,
            held_left,
            held_by,
            scene,
            forced,
            pending_action: (pa >= 0).then_some(pa),
            known,
            dead_bit,
            aggression,
            timer,
            decide,
            wander_turn,
            pickup,
            radius: if radius.is_finite() { radius } else { crate::thing::DEFAULT_RADIUS },
            start_pos,
            bump,
            hand_state,
            pose_source,
            add_bc,
            loaded,
        })
    }

    fn apply_ext(&mut self, st: ExtState) {
        self.hero_idx = st.hero_idx;
        self.female = st.female;
        self.world_list = st.world_list;
        self.scene_state = st.scene_state;
        if st.heights.len() == self.heights.len() {
            self.heights = st.heights;
        }
        if st.cam_stamp.len() == self.cam_stamp.len() {
            self.cam_stamp = st.cam_stamp;
        }
        self.clock.ticks = st.ticks;
        self.clock.acc = if st.acc.is_finite() { st.acc } else { 0.0 };
        self.rng = st.rng;
        self.zero_dt = st.skip_ticks != 0;
        self.regen_epoch = st.regen_epoch;
        self.end_scene = st.end_scene;
        self.things = st.things;
        self.overlay = Overlay { lines: st.lines, graphics: Vec::new(), last_subtitle: st.last_subtitle };
        for (name, x, y) in st.graphics {
            if let Some(mut g) = self.load_graphic(&name) {
                g.x = x;
                g.y = y;
                self.overlay.graphics.push(g);
            }
        }
        self.restore_music(st.tune, st.wanted);
        self.set_view_quiet(st.cam);
    }

    fn restore_music(&mut self, tune: i32, wanted: i32) {
        self.wanted_tune = (wanted >= 0).then_some(wanted);
        self.mixer = crate::audio::Mixer::new();
        if tune <= 0 {
            self.music.stop();
        } else if self.options.music && self.music.current != Some(tune) {
            let Game { music, assets, .. } = self;
            music.start(&assets.disc, tune);
        }
    }

    /// Camera without the side effects of a cut (no swap, no dt = 0, overlay kept).
    fn set_view_quiet(&mut self, c: usize) {
        let cam = if c == 0 {
            Some(crate::game::DUMMY_CAMERA)
        } else {
            self.assets.world().cameras.get(c).copied()
        };
        let (c, cam) = match cam {
            Some(cam) => (c, cam),
            None => (0, crate::game::DUMMY_CAMERA),
        };
        self.view = crate::camera::View::from_camera(&cam);
        self.iview = crate::raster::IView::from_camera(&cam);
        self.cam = c;
        self.vis = self.assets.view(c).map(|v| v.vis.clone()).unwrap_or_default();
    }

    /// Load from the original layout only (real saved games): poses come from the dumped actor
    /// events (16-bit values), running actions are re-linked at their saved t. Verified against
    /// the two real DOS saves in `re/work/saves/` (tests/m4.rs: state = world dump, first frame =
    /// frame at save time, re-save = original file).
    fn load_original(&mut self, o: Original) {
        self.female = o.female;
        self.reset_world();
        self.hero_idx = HERO;
        // actors from the dump
        for (id, evs) in &o.actors {
            if let Some(slot) = self.things.get_mut(*id) {
                let name = self.assets.disc.name(NameKind::Actor, *id as i32);
                if let Some(mut t) = actor_from_dump(*id, &name, evs) {
                    t.loaded = true;
                    *slot = Some(t);
                }
            }
        }
        // persistent arrays
        for (i, p) in o.persist.iter().enumerate() {
            let rep = p.rep as i32;
            let tab = self.rep_table(rep);
            if let Some(t) = self.things.get_mut(i).and_then(|t| t.as_mut()) {
                t.known = p.state & 2 != 0;
                t.dead_bit = p.state & 4 != 0;
                if t.known {
                    t.loaded = true;
                    t.actor.pos = p.pos.map(|v| v as f32);
                    t.actor.ang = p.ang.map(|v| v as u16 as f32);
                    t.rep_idx = rep;
                    t.rep = tab;
                    t.hp = p.hp as i32;
                    t.pose_source = p.pose as u16;
                    if t.dead_bit {
                        t.mode = crate::thing::mode::DEAD;
                    }
                }
            }
        }
        for (s, &w) in o.scene_words.iter().enumerate() {
            if let Some(st) = self.scene_state.get_mut(s) {
                st.started = w & 2 != 0;
                st.finished = w & 4 != 0;
                st.flag = w & 8 != 0;
                st.running = 0;
            }
        }
        // world things
        for rec in &o.things {
            let Some(t) = self.things.get(rec.id).and_then(|t| t.as_ref()) else {
                continue;
            };
            let _ = t;
            self.add_to_world(rec.id);
            let action = match rec.action {
                Some((1, s, _, _)) => self
                    .scene(s as usize)
                    .and_then(|d| d.tracks.iter().find(|tr| tr.thing == rec.id as i32).map(|tr| tr.action.clone())),
                Some((2, a, _, _)) => self.action(a as i32),
                _ => None,
            };
            let rep = self.things[rec.id].as_ref().map_or(-1, |t| t.rep_idx);
            let tab = self.rep_table(rep);
            if let Some(t) = self.things[rec.id].as_mut() {
                t.known = true;
                t.mode = rec.mode as i32;
                t.actor.pos = rec.pos.map(|v| v as f32);
                t.actor.ang = rec.ang.map(|v| v as u16 as f32);
                t.actor.slot = rec.slot as i32;
                t.wander_turn = rec.turn as i32;
                t.timer = rec.timer as i32;
                t.aggression = rec.aggression as i32;
                t.hp = rec.hp as i32;
                t.full_hp = rec.max_hp as i32;
                t.hand_state = rec.hand as i32;
                t.rep = tab;
                t.actor.run.ref_pos = rec.ref_pos.map(|v| v as f32);
                for col in 0..3 {
                    for row in 0..3 {
                        t.actor.run.ref_m[row][col] = rec.ref_m[col * 3 + row] as f32 / 16384.0;
                    }
                }
                if let (Some(act), Some((kind, s, tt, fl))) = (action, rec.action) {
                    let n = act.keys.iter().take_while(|k| k.time <= tt as u16 as u32).count();
                    t.actor.run.action = Some(act);
                    t.actor.run.t = tt as u16 as u32;
                    t.actor.run.t_prev = tt as u16 as u32;
                    t.actor.run.next_key = n;
                    t.actor.run.no_loop = fl & 1 == 0;
                    t.actor.run.finished = fl & 0x400 != 0;
                    t.forced = fl & 0x40 != 0;
                    if kind == 1 {
                        t.scene = Some(s as usize);
                    }
                }
                t.held_by = rec.holder.map(|(h, p)| (h as usize, p as i32));
            }
            if let Some((1, s, _, _)) = rec.action {
                if let Some(st) = self.scene_state.get_mut(s as usize) {
                    st.running += 1;
                    st.started = true;
                }
            }
        }
        // things without a running action are static (0x0400) from their first Advance on; set
        // it now so the state equals the saved one (THING_FLAGS cleared it)
        for rec in &o.things {
            if let Some(t) = self.things.get_mut(rec.id).and_then(|t| t.as_mut()) {
                if t.actor.run.action.is_none() {
                    t.flags |= crate::thing::tflag::BACKGROUND;
                }
            }
        }
        // world-list order as saved (the frame on screen at save time was drawn in this order;
        // order matters for the lighten parts of overlapping things)
        let saved: Vec<usize> = o.things.iter().map(|r| r.id).filter(|&i| self.world_list.contains(&i)).collect();
        let rest: Vec<usize> = self.world_list.iter().copied().filter(|i| !saved.contains(i)).collect();
        self.world_list = saved.into_iter().chain(rest).collect();
        // map-area heights
        for (sec, h) in &o.heights {
            if let Some(x) = self.heights.get_mut(*sec) {
                *x = *h;
            }
        }
        self.restore_music(o.tune as i32, o.tune as i32);
        // Load leaves the camera at "none": the next frame's UpdateCameraFromHero loads the view
        // (SwapOut / SwapIn, dt = 0). The view is selected quietly here so the state right after
        // loading is the saved one; the swap happens on the first frame.
        let hp = self.hero().pos;
        let cam = crate::world::find_section(self.assets.world(), hp[0], hp[1], hp[2])
            .map(|r| r.camera() as usize)
            .filter(|&c| c > 0 && self.assets.has_view(c))
            .unwrap_or(0);
        self.set_view_quiet(cam);
        self.view_pending = true;
        self.zero_dt = true;
    }
}

struct ExtState {
    hero_idx: usize,
    female: bool,
    world_list: Vec<usize>,
    scene_state: Vec<SceneState>,
    heights: Vec<u8>,
    cam: usize,
    cam_stamp: Vec<i64>,
    ticks: u64,
    acc: f64,
    rng: u32,
    skip_ticks: u32,
    regen_epoch: u64,
    end_scene: Option<usize>,
    tune: i32,
    wanted: i32,
    lines: Vec<Line>,
    graphics: Vec<(String, i32, i32)>,
    last_subtitle: u64,
    things: Vec<Option<Thing>>,
}

/// One per-thing record of the original layout.
struct ThingRec {
    id: usize,
    mode: i16,
    pos: [i16; 3],
    ref_pos: [i16; 3],
    ang: [i16; 3],
    slot: i16,
    turn: i16,
    timer: i16,
    aggression: i16,
    hp: i16,
    max_hp: i16,
    hand: i16,
    ref_m: [i16; 9],
    /// (kind 1 scene / 2 action, id, t, flags)
    action: Option<(u8, i16, i16, i16)>,
    holder: Option<(i16, i16)>,
}

struct Persist {
    state: i16,
    pos: [i16; 3],
    ang: [i16; 3],
    rep: i16,
    hp: i16,
    pose: i16,
}

/// The original layout, parsed.
struct Original {
    female: bool,
    actors: Vec<(usize, Vec<Event>)>,
    things: Vec<ThingRec>,
    scene_words: Vec<u16>,
    persist: Vec<Persist>,
    heights: Vec<(usize, u8)>,
    tune: i16,
}

const MAX_LIST: usize = 100_000;

fn parse_original(data: &[u8]) -> Res<Original> {
    let mut r = R::new(data);
    r.take(DESC_LEN)?;
    let female = r.i16()? != 0;
    r.take(THUMB_W * THUMB_H)?;
    let mut actors: Vec<(usize, Vec<Event>)> = Vec::new();
    let mut n = 0;
    loop {
        let e = r.ev()?;
        n += 1;
        if n > MAX_LIST * 10 {
            return Err("actor dump too long".into());
        }
        if e.t == ev::NO_EVENT && e.i == 0 && e.a == 0 && e.b == 0 && e.c == 0 {
            break;
        }
        if e.t == ev::ADD_THING {
            let id = usize::try_from(e.a).map_err(|_| "bad thing id")?;
            actors.push((id, Vec::new()));
        }
        match actors.last_mut() {
            Some(a) => a.1.push(e),
            None => return Err("actor dump does not start with ADD_THING".into()),
        }
    }
    let list = |r: &mut R| -> Res<Vec<i16>> {
        let mut v = Vec::new();
        loop {
            let x = r.i16()?;
            if x == -1 {
                return Ok(v);
            }
            v.push(x);
            if v.len() > MAX_LIST {
                return Err("list too long".into());
            }
        }
    };
    let _reps = list(&mut r)?;
    let _scenes = list(&mut r)?;
    let mut things = Vec::new();
    loop {
        let id = r.i16()?;
        if id == -1 {
            break;
        }
        if things.len() > THING_WORDS {
            return Err("too many things".into());
        }
        let id = usize::try_from(id).map_err(|_| "bad thing id")?;
        let mode = r.i16()?;
        let pos = [r.i16()?, r.i16()?, r.i16()?];
        let ref_pos = [r.i16()?, r.i16()?, r.i16()?];
        let ang = [r.i16()?, r.i16()?, r.i16()?];
        let slot = r.i16()?;
        let turn = r.i16()?;
        let timer = r.i16()?;
        let _turn2 = r.i16()?;
        let aggression = r.i16()?;
        let hp = r.i16()?;
        let max_hp = r.i16()?;
        let hand = r.i16()?;
        let mut ref_m = [0i16; 9];
        for x in &mut ref_m {
            *x = r.i16()?;
        }
        let action = match r.u8()? {
            0 => None,
            k @ (1 | 2) => Some((k, r.i16()?, r.i16()?, r.i16()?)),
            _ => return Err("bad running-action tag".into()),
        };
        let h = r.i16()?;
        let holder = if h == -1 { None } else { Some((h, r.i16()?)) };
        things.push(ThingRec { id, mode, pos, ref_pos, ang, slot, turn, timer, aggression, hp, max_hp, hand, ref_m, action, holder });
    }
    let mut scene_words = Vec::with_capacity(SCENE_WORDS);
    for _ in 0..SCENE_WORDS {
        scene_words.push(r.u16()?);
    }
    let mut persist = Vec::with_capacity(THING_WORDS);
    for _ in 0..THING_WORDS {
        let state = r.i16()?;
        let mut pos = [0i16; 3];
        let mut ang = [0i16; 3];
        for k in 0..3 {
            pos[k] = r.i16()?;
            ang[k] = r.i16()?;
        }
        persist.push(Persist { state, pos, ang, rep: r.i16()?, hp: r.i16()?, pose: r.i16()? });
    }
    let mut heights = Vec::new();
    loop {
        let id = r.i16()?;
        if id == -1 {
            break;
        }
        if heights.len() > MAX_LIST {
            return Err("map-area list too long".into());
        }
        for _ in 0..10 {
            let sec = r.i16()?;
            if sec != -1 {
                let h = r.i16()?;
                if let Ok(s) = usize::try_from(sec) {
                    heights.push((s, h as u8));
                }
            }
        }
    }
    let tune = r.i16()?;
    if r.i16()? != END_MARKER {
        return Err("End of SavedGame file problem".into());
    }
    Ok(Original { female, actors, things, scene_words, persist, heights, tune })
}

/// Rebuild a thing from its dumped actor events: DEF_* give the skeleton defaults, the plain
/// events the current part values.
fn actor_from_dump(id: usize, name: &str, evs: &[Event]) -> Option<Thing> {
    let mut structure = Vec::new();
    for e in evs {
        let mut e2 = e.clone();
        match e.t {
            ev::OFFSET | ev::POSITION | ev::ROTATE | ev::VECTOR1 | ev::VECTOR2 | ev::COLOUR | ev::FLAGS => continue,
            ev::DEF_OFFSET => e2.t = ev::OFFSET,
            ev::DEF_POSITION => e2.t = ev::POSITION,
            ev::DEF_ROTATE => e2.t = ev::ROTATE,
            ev::DEF_VECTOR1 => e2.t = ev::VECTOR1,
            ev::DEF_VECTOR2 => e2.t = ev::VECTOR2,
            ev::DEF_COLOUR => e2.t = ev::COLOUR,
            ev::DEF_FLAGS => {
                e2.t = ev::FLAGS;
                e2.b = -1;
            }
            _ => {}
        }
        structure.push(e2);
    }
    let mut t = Thing::from_events(id, name, &structure)?;
    for e in evs {
        let Some(&k) = t.actor.skel.by_id.get(&(e.i as i32)) else { continue };
        let Some(p) = t.actor.parts.get_mut(k) else { continue };
        let v = [e.a as f32, e.b as f32, e.c as f32];
        match e.t {
            ev::OFFSET => p.cur.offset = v,
            ev::POSITION => p.cur.position = v,
            ev::ROTATE => p.cur.rotate = v,
            ev::VECTOR1 => p.cur.v1 = v,
            ev::VECTOR2 => p.cur.v2 = v,
            ev::COLOUR => p.cur.colour = (e.a & 15) as u8,
            ev::FLAGS => p.cur.flags = (p.cur.flags & !(e.b as u16)) | e.a as u16,
            _ => {}
        }
    }
    // THING_FLAGS on load additionally clears 0x0008 / 0x0080 / 0x0400
    t.flags &= !(0x0008 | 0x0080 | 0x0400);
    t.data_flags = t.flags;
    Some(t)
}

/// Size of the original-layout part of a saved game (without the extension).
pub fn original_len(data: &[u8]) -> usize {
    data.len()
        .checked_sub(8)
        .filter(|&k| &data[k..k + 4] == TRAILER_MAGIC)
        .map(|k| u32::from_le_bytes([data[k + 4], data[k + 5], data[k + 6], data[k + 7]]) as usize)
        .filter(|&o| o <= data.len())
        .unwrap_or(data.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn helpers_roundtrip() {
        let mut w = W::default();
        w.i16(-2);
        w.ev(46, 3, 0, 22, -1);
        w.str("abc");
        w.f32(1.5);
        let mut r = R::new(&w.0);
        assert_eq!(r.i16().unwrap(), -2);
        let e = r.ev().unwrap();
        assert_eq!((e.t, e.i, e.a, e.b, e.c), (46, 3, 0, 22, -1));
        assert_eq!(&w.0[2..4], &[0, 46], "events are big-endian");
        assert_eq!(r.str().unwrap(), "abc");
        assert_eq!(r.f32().unwrap(), 1.5);
        assert!(r.u8().is_err());
    }
    #[test]
    fn header_and_bad_data() {
        let mut b = vec![0u8; DESC_LEN + 2 + 4000];
        b[..5].copy_from_slice(b"hello");
        let (d, t) = header(&b).unwrap();
        assert_eq!(d, "hello");
        assert_eq!(t.len(), 4000);
        assert!(parse_original(&b).is_err());
        assert!(header(&b[..10]).is_none());
        assert_eq!(qa(-1.0), -1);
        assert_eq!(qa(65535.0), -1);
        assert_eq!(q(1e9), 32767);
    }
    #[test]
    fn memory_store() {
        let mut s = MemoryStore::default();
        assert!(s.load(3).is_none());
        s.store(3, vec![1, 2]).unwrap();
        assert_eq!(s.load(3), Some(vec![1, 2]));
        assert!(s.store(10, vec![]).is_err());
    }
}
