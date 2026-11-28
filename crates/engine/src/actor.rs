//! Runtime actors ("things"): skeleton definition, per-part state, the game's skeleton solve
//! with two-bone IK (docs/re/03-skeleton-ik.md) and action playback (docs/re/04-actions.md).
use crate::fixed::{self, M9};
use crate::math::*;
use ecstatica_formats::fant::{ev, Event};
use std::collections::BTreeMap;
use std::rc::Rc;

pub const FLAG_LOOSE: u16 = 0x0010;
pub const FLAG_LIMB: u16 = 0x0020;
pub const FLAG_FIXED: u16 = 0x0040;
pub const FLAG_AUTOROLL: u16 = 0x0080;
pub const FLAG_ABS: u16 = 0x0200;
pub const FLAG_ABS_REF: u16 = 0x4000;

/// Change-mask bits (+0x134).
pub const CH_POSITION: u8 = 1;
pub const CH_ROTATE: u8 = 2;
pub const CH_OFFSET: u8 = 4;
pub const CH_VECTOR2: u8 = 8;
pub const CH_VECTOR1: u8 = 0x10;
pub const CH_COLOUR: u8 = 0x20;

/// Animatable part values (also the DEF_* defaults).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PartVals {
    pub offset: V3,
    pub position: V3,
    pub rotate: V3,
    /// VECTOR1: half-axes.
    pub v1: V3,
    /// VECTOR2: ellipsoid centre in the part frame.
    pub v2: V3,
    pub colour: u8,
    pub flags: u16,
}

#[derive(Clone, Debug)]
pub struct PartDef {
    pub id: i32,
    /// Index of the parent part, `None` for parts hanging off the thing.
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub def: PartVals,
    /// Removed at run time by CUT_PART (kept in place so indices stay stable).
    pub cut: bool,
}

#[derive(Clone, Debug)]
pub struct PointDef {
    pub id: i32,
    pub part: usize,
    pub offset: V3,
}

#[derive(Clone, Debug)]
pub struct TriDef {
    /// ADD_TRIANGLE i (the triangle's id, written back into saved games).
    pub id: i32,
    /// Point indices.
    pub points: [usize; 3],
    pub front: u8,
    pub back: u8,
    pub flags: u16,
}

#[derive(Clone, Debug, Default)]
pub struct Skeleton {
    pub name: String,
    pub parts: Vec<PartDef>,
    pub by_id: BTreeMap<i32, usize>,
    /// Parts attached directly to the thing (ADD_PART_TO_THING), in order.
    pub roots: Vec<usize>,
    pub points: Vec<PointDef>,
    pub tris: Vec<TriDef>,
    pub start_position: V3,
    pub rep: i32,
}

fn v3(e: &Event) -> V3 {
    [e.a as f32, e.b as f32, e.c as f32]
}

impl Skeleton {
    pub fn from_events(name: &str, events: &[Event]) -> Skeleton {
        let mut s = Skeleton {
            name: name.to_string(),
            rep: -1,
            ..Default::default()
        };
        let mut point_ids: BTreeMap<i32, usize> = BTreeMap::new();
        let mut raw_tris: Vec<([i32; 3], u8, u8, u16, i32)> = Vec::new();
        for e in events {
            let v = v3(e);
            match e.t {
                ev::ADD_PART | ev::ADD_PART_TO_THING => {
                    let id = e.a as i32;
                    if s.by_id.contains_key(&id) {
                        continue;
                    }
                    let parent = if e.t == ev::ADD_PART {
                        s.by_id.get(&(e.i as i32)).copied()
                    } else {
                        None
                    };
                    let idx = s.parts.len();
                    s.parts.push(PartDef {
                        id,
                        parent,
                        children: Vec::new(),
                        def: PartVals::default(),
                        cut: false,
                    });
                    s.by_id.insert(id, idx);
                    match parent {
                        Some(p) => s.parts[p].children.push(idx),
                        None => s.roots.push(idx),
                    }
                }
                ev::OFFSET
                | ev::POSITION
                | ev::ROTATE
                | ev::VECTOR1
                | ev::VECTOR2
                | ev::COLOUR
                | ev::FLAGS => {
                    let Some(&idx) = s.by_id.get(&(e.i as i32)) else {
                        continue;
                    };
                    let d = &mut s.parts[idx].def;
                    match e.t {
                        ev::OFFSET => d.offset = v,
                        ev::POSITION => d.position = v,
                        ev::ROTATE => d.rotate = v,
                        ev::VECTOR1 => d.v1 = v,
                        ev::VECTOR2 => d.v2 = v,
                        ev::COLOUR => d.colour = (e.a & 15) as u8,
                        _ => d.flags = (d.flags & !(e.b as u16)) | e.a as u16,
                    }
                }
                ev::ADD_POINT => {
                    if let Some(&part) = s.by_id.get(&(e.i as i32)) {
                        point_ids.insert(e.a as i32, s.points.len());
                        s.points.push(PointDef {
                            id: e.a as i32,
                            part,
                            offset: [0.0; 3],
                        });
                    }
                }
                ev::OFFSET_POINT => {
                    if let Some(&p) = point_ids.get(&(e.i as i32)) {
                        s.points[p].offset = v;
                    }
                }
                ev::ADD_TRIANGLE => raw_tris.push(([e.a as i32, e.b as i32, e.c as i32], 0, 0, 0, e.i as i32)),
                ev::COLOUR_TRIANGLE => {
                    if let Some(t) = raw_tris.last_mut() {
                        // stored as given (the rasteriser uses the low 4 bits)
                        t.1 = e.a as u8;
                        t.2 = e.b as u8;
                    }
                }
                ev::TRIANGLE_FLAGS => {
                    if let Some(t) = raw_tris.last_mut() {
                        t.3 = e.a as u16;
                    }
                }
                ev::START_POSITION => s.start_position = v,
                ev::ACTOR_REP => s.rep = e.a as i32,
                _ => {}
            }
        }
        for (p, front, back, flags, tid) in raw_tris {
            let ids: Vec<usize> = p
                .iter()
                .filter_map(|id| point_ids.get(id).copied())
                .collect();
            if ids.len() == 3 {
                s.tris.push(TriDef {
                    id: tid,
                    points: [ids[0], ids[1], ids[2]],
                    front,
                    back,
                    flags,
                });
            }
        }
        s
    }
}

impl Skeleton {
    /// ADD_PART at run time ("if the part slot is empty"): returns the new part index.
    /// The thing's flat part list (+0x1e / +0x4c), the order DrawParts walks: ADD_PART inserts a
    /// part right after its parent (top-level parts at the head), which makes it a pre-order walk
    /// with each part's children in reverse ADD order — e.g. fdinhe 2, 38, 33, 42, 28, 27, 17, 25, …
    /// as in the real saved games' memory images.
    pub fn flat_order(&self) -> Vec<usize> {
        fn walk(s: &Skeleton, k: usize, out: &mut Vec<usize>, depth: usize) {
            if depth > 64 || out.len() > s.parts.len() {
                return;
            }
            out.push(k);
            for &c in s.parts[k].children.iter().rev() {
                if c < s.parts.len() {
                    walk(s, c, out, depth + 1);
                }
            }
        }
        let mut out = Vec::with_capacity(self.parts.len());
        for &r in self.roots.iter().rev() {
            if r < self.parts.len() {
                walk(self, r, &mut out, 0);
            }
        }
        out
    }

    pub fn add_part(&mut self, parent_id: i32, id: i32) -> Option<usize> {
        if self.by_id.contains_key(&id) {
            return None;
        }
        let parent = self.by_id.get(&parent_id).copied();
        let idx = self.parts.len();
        self.parts.push(PartDef {
            id,
            parent,
            children: Vec::new(),
            def: PartVals::default(),
            cut: false,
        });
        self.by_id.insert(id, idx);
        match parent {
            Some(p) => self.parts[p].children.push(idx),
            None => self.roots.push(idx),
        }
        Some(idx)
    }

    /// CUT_PART (0x23bd4): detach a part and its subtree.
    pub fn cut_part(&mut self, id: i32) -> bool {
        let Some(idx) = self.by_id.get(&id).copied() else {
            return false;
        };
        let mut stack = vec![idx];
        while let Some(i) = stack.pop() {
            if let Some(p) = self.parts.get_mut(i) {
                p.cut = true;
                let pid = p.id;
                stack.extend(p.children.iter().copied());
                self.by_id.remove(&pid);
            }
        }
        match self.parts[idx].parent {
            Some(p) => self.parts[p].children.retain(|&c| c != idx),
            None => self.roots.retain(|&c| c != idx),
        }
        self.points.retain(|pt| !self.parts[pt.part].cut);
        true
    }
}

/// Per-part runtime state.
#[derive(Clone, Copy, Debug, Default)]
pub struct PartState {
    pub cur: PartVals,
    /// Solved joint position (world).
    pub pos: V3,
    /// Solved world orientation.
    pub m: M3,
    /// The same in 1.14 fixed point (what the original stores at part +6).
    pub mf: fixed::M9,
    /// Solved ellipsoid centre (world).
    pub centre: V3,
    pub changed: u8,
    pub changed_old: u8,
}

impl PartState {
    pub fn new(def: PartVals) -> PartState {
        PartState {
            cur: def,
            pos: [0.0; 3],
            m: I3,
            mf: fixed::ID9,
            centre: [0.0; 3],
            changed: 0,
            changed_old: 0,
        }
    }
}

// ───────────────────────────── actions ─────────────────────────────

#[derive(Clone, Copy, Debug)]
pub struct ActEvent {
    pub t: i16,
    /// Part index (resolved against the skeleton at playback; raw id kept here).
    pub id: i32,
    pub v: V3,
}

#[derive(Clone, Debug)]
pub struct Key {
    pub time: u32,
    pub events: Vec<ActEvent>,
}

#[derive(Clone, Debug)]
pub struct ActionData {
    pub index: i32,
    pub name: String,
    /// Length in game ticks.
    pub duration: u32,
    pub flags: u16,
    /// Follow-on action (PSEUDO_ACTION_2), −1 = none.
    pub next: i32,
    pub keys: Vec<Key>,
    /// (part id, change bits) touched anywhere in the action.
    pub touched: BTreeMap<i32, u8>,
}

pub const ACT_LOOP: u16 = 1;
pub const ACT_TICKS: u16 = 2;
pub const ACT_REBASE: u16 = 4;

fn channel_bit(t: i16) -> u8 {
    match t {
        ev::POSITION => CH_POSITION,
        ev::ROTATE => CH_ROTATE,
        ev::OFFSET => CH_OFFSET,
        ev::VECTOR2 => CH_VECTOR2,
        ev::VECTOR1 => CH_VECTOR1,
        ev::COLOUR => CH_COLOUR,
        _ => 0,
    }
}

impl ActionData {
    pub fn from_events(index: i32, name: &str, events: &[Event]) -> ActionData {
        let mut a = ActionData {
            index,
            name: name.to_string(),
            duration: 70,
            flags: 0,
            next: -1,
            keys: Vec::new(),
            touched: BTreeMap::new(),
        };
        for e in events {
            match e.t {
                ev::PSEUDO_ACTION => {
                    a.duration = (e.a as i32).max(1) as u32;
                    a.flags = e.b as u16;
                }
                ev::PSEUDO_ACTION_2 => a.next = e.a as i32,
                ev::PSEUDO_KEY => a.keys.push(Key {
                    time: e.a as u16 as u32,
                    events: Vec::new(),
                }),
                t => {
                    if a.keys.is_empty() {
                        a.keys.push(Key {
                            time: 0,
                            events: Vec::new(),
                        });
                    }
                    let bit = channel_bit(t);
                    if bit != 0 {
                        *a.touched.entry(e.i as i32).or_default() |= bit;
                    }
                    if let Some(k) = a.keys.last_mut() {
                        k.events.push(ActEvent {
                            t,
                            id: e.i as i32,
                            v: v3(e),
                        });
                    }
                }
            }
        }
        // Keys must be in time order for playback.
        a.keys.sort_by_key(|k| k.time);
        sort_key_events(&mut a.keys);
        a
    }
}

/// Per-type priority of events inside one key (table 0x47b78, docs/re/07 rev 4): the loader
/// inserts events sorted by it, descending, stable within equal priority.
pub fn event_priority(t: i16) -> i8 {
    match t {
        ev::CUT_PART => 2,
        ev::ADD_PART | ev::SCRIPT_MOVE | ev::SCRIPT_TURN => 1,
        ev::ANCHOR_PART
        | ev::LOOSEN_JOINT
        | ev::UNLOOSEN_JOINT
        | ev::TWO_PART_LIMB
        | ev::FIX_PART
        | ev::UNFIX_PART
        | ev::UNMAKE_LIMB
        | ev::REORIENT_THING
        | ev::INTERACT
        | ev::DEF_ROTATE
        | ev::DEF_OFFSET
        | ev::DEF_VECTOR1
        | ev::DEF_VECTOR2
        | ev::DEF_COLOUR
        | ev::DEF_FLAGS
        | ev::DEF_POSITION => -1,
        ev::BACKGROUND => -2,
        _ => 0,
    }
}

/// Apply [`event_priority`] to every key (stable sort).
pub fn sort_key_events(keys: &mut [Key]) {
    for k in keys {
        k.events.sort_by_key(|e| -(event_priority(e.t) as i32));
    }
}

/// The running action ("AI" block at thing+0xa0).
#[derive(Clone, Debug)]
pub struct Runner {
    pub action: Option<Rc<ActionData>>,
    /// Position 0..0xffff (fraction of the duration).
    pub t: u32,
    pub next_key: usize,
    pub t_prev: u32,
    pub finished: bool,
    pub last_move: V3,
    pub last_rot: V3,
    pub ref_m: M3,
    pub ref_pos: V3,
    /// The action was started with its loop bit cleared (idles, forced actions: `flags & ~1`).
    pub no_loop: bool,
    /// A follow-on action (PSEUDO_ACTION_2) was taken since the last start: Advance replaced the
    /// whole ai flags word with the follow-on's own flags, so a runtime 0x40 ("must finish") is
    /// gone (docs/re/04 rev 6). The thing's `forced` bit is cleared by the caller.
    pub chained: bool,
}

impl Default for Runner {
    fn default() -> Self {
        Runner {
            action: None,
            t: 0,
            next_key: 0,
            t_prev: 0,
            finished: false,
            last_move: [0.0; 3],
            last_rot: [0.0; 3],
            ref_m: I3,
            ref_pos: [0.0; 3],
            no_loop: false,
            chained: false,
        }
    }
}

/// A thing-level event an action/scene key produced; the game applies it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cue {
    /// INTERACT (part id, kind, value): 0 pick-up/hit test with code, 1 hit with code, 2 drop,
    /// 3 attach thing, 4 run code value−1, 5 play sound (docs/re/07).
    Interact { part: i32, kind: i32, value: i32 },
    /// ACTOR_REP: switch repertoire.
    Rep(i32),
    /// BACKGROUND a: a = 0 → thing flag 0x0400, 1 → clear.
    Background(i32),
    /// Event type with no run-time handler here (counted by the game).
    Unhandled(i16),
}

/// Things that happened while advancing an action.
#[derive(Clone, Debug, Default)]
pub struct Effects {
    /// World-space displacement requested by MOVE_THING (apply with collision).
    pub moved: V3,
    /// Sound cues (INTERACT kind 5).
    pub sounds: Vec<i32>,
    /// Every other thing-level event, in order.
    pub cues: Vec<Cue>,
}

/// A thing with a skeleton and an action runner.
#[derive(Clone, Debug)]
pub struct Actor {
    pub skel: Rc<Skeleton>,
    pub parts: Vec<PartState>,
    pub pos: V3,
    /// Angles x, y, z (16-bit units, f32, unwrapped).
    pub ang: V3,
    pub run: Runner,
    /// Current repertoire slot (1000 = idle).
    pub slot: i32,
    /// Thing matrix set by PlaceHeld while carried (the angles are not updated then).
    pub held_m: Option<M9>,
    /// Presentation-only knot recorder (SmoothAnimation / SplineInterpolation; `None` when both
    /// are off). Written by the action player, never read by game logic.
    pub anim: Option<Box<crate::anim::trace::AnimTrace>>,
}

impl Actor {
    pub fn new(skel: Rc<Skeleton>) -> Actor {
        let parts = skel.parts.iter().map(|p| PartState::new(p.def)).collect();
        let pos = skel.start_position;
        let mut a = Actor {
            skel,
            parts,
            pos,
            ang: [0.0; 3],
            run: Runner::default(),
            slot: -1,
            held_m: None,
            anim: None,
        };
        a.solve();
        a
    }

    /// Thing matrix M_T (0x168f5): `Ry(ang.y)·Rx(ang.x)·Rz(ang.z)` from the tables, or the matrix
    /// PlaceHeld set while the thing is carried.
    pub fn thing_matrix_fixed(&self) -> M9 {
        match self.held_m {
            Some(m) => m,
            None => rot_yxz_fixed(&fixed::ID9, qa3(self.ang)),
        }
    }

    pub fn thing_matrix(&self) -> M3 {
        fm(&self.thing_matrix_fixed())
    }

    // ── action control ──

    /// ResetActionFrame (0x1d67c).
    pub fn reset_action_frame(&mut self) {
        self.run.ref_m = self.thing_matrix();
        self.run.ref_pos = self.pos;
        self.run.last_rot = [0.0; 3];
        self.run.last_move = [0.0; 3];
        for p in &mut self.parts {
            p.changed_old |= p.changed;
            p.changed = 0;
        }
    }

    /// Start an action from t = 0 (0x1c7c6).
    pub fn start_action(&mut self, act: Rc<ActionData>) {
        self.run.action = Some(act);
        self.run.t = 0;
        self.run.t_prev = 0;
        self.run.next_key = 0;
        self.run.finished = false;
        self.run.no_loop = false;
        self.run.chained = false;
        self.reset_action_frame();
        if let Some(tr) = self.anim.as_deref_mut() {
            // the new action's first segment starts from the actual pose, now
            let g = tr.now_g;
            tr.corner(g, &self.parts, true);
        }
    }

    /// Start an action with ai flags `(flags & ~1) | 0x40` (ForceAction): plays once to its end
    /// (a follow-on is still taken, without the 0x40).
    pub fn start_action_forced(&mut self, act: Rc<ActionData>) {
        self.start_action(act);
        self.run.no_loop = true;
    }

    /// Start an action with its loop bit cleared (plays once, then holds / finishes).
    pub fn start_action_once(&mut self, act: Rc<ActionData>) {
        self.start_action(act);
        self.run.no_loop = true;
    }

    /// Advance by `dt` game ticks. `lookup` resolves follow-on actions.
    pub fn advance(
        &mut self,
        dt: u32,
        lookup: &mut dyn FnMut(i32) -> Option<Rc<ActionData>>,
        fx: &mut Effects,
    ) {
        let Some(mut act) = self.run.action.clone() else {
            return;
        };
        let g0 = self.anim.as_ref().map_or(0.0, |tr| tr.now_g);
        if let Some(tr) = self.anim.as_deref_mut() {
            tr.now_g = g0 + dt as f64;
        }
        if act.flags & ACT_TICKS != 0 {
            // Scene timing (0x1d3ea): t and key times in game ticks; finished when t > duration.
            if self.run.finished {
                return;
            }
            if let Some(tr) = self.anim.as_deref_mut() {
                tr.set_pass(g0, self.run.t as f64, 1.0);
            }
            self.run.t = self.run.t.saturating_add(dt);
            let t = self.run.t.min(act.duration);
            self.interpolate(&act, t, fx);
            if self.run.t > act.duration {
                self.run.finished = true;
            }
            return;
        }
        // Advance 0x1d4e7 (docs/re/04 rev 6): the "hold at the end" test is made once, for the
        // action running at entry; every follow-on is taken and runs with its own flags.
        let mut dt = dt as u64;
        let mut remaining = ((0x10000 - self.run.t as u64) * act.duration as u64) >> 16;
        let looping = act.flags & ACT_LOOP != 0 && !self.run.no_loop;
        let mut gp = g0;
        if let Some(tr) = self.anim.as_deref_mut() {
            tr.set_pass(g0, self.run.t as f64, pass_scale(&act));
        }
        if dt > remaining && act.next < 0 && !looping {
            self.run.t = 0xffff;
            self.interpolate(&act, 0xffff, fx);
            self.run.finished = true;
            return;
        }
        let mut guard = 0;
        while dt > remaining {
            guard += 1;
            if guard > 64 {
                break;
            }
            dt -= remaining;
            // FinishAndRewind (0x1d603)
            self.interpolate(&act, 0xffff, fx);
            self.run.next_key = 0;
            self.run.t = 0;
            self.run.t_prev = 0;
            if act.flags & ACT_REBASE != 0 {
                self.reset_action_frame();
            }
            if act.next >= 0 {
                match lookup(act.next) {
                    Some(n) => {
                        act = n;
                        self.run.action = Some(act.clone());
                        // ai.flags = A.flags: loop bit from the follow-on, runtime 0x40 lost
                        self.run.no_loop = false;
                        self.run.chained = true;
                    }
                    None => {
                        self.run.finished = true;
                        return;
                    }
                }
            }
            if let Some(tr) = self.anim.as_deref_mut() {
                // the next pass (same or follow-on action) starts where this one ended
                gp += remaining as f64;
                tr.set_pass(gp, 0.0, pass_scale(&act));
                tr.corner(gp, &self.parts, true);
            }
            remaining = act.duration as u64;
        }
        self.run.t =
            (self.run.t as u64 + (dt << 16) / act.duration.max(1) as u64).min(0xffff) as u32;
        self.interpolate(&act, self.run.t, fx);
        // a non-looping action standing at t = 0xffff has finished (0x1c8c0)
        if self.run.t == 0xffff && !(act.flags & ACT_LOOP != 0 && !self.run.no_loop) {
            self.run.finished = true;
        }
    }

    /// Apply the keys at t = 0 of the running action right away (scene start).
    pub fn apply_start(&mut self, fx: &mut Effects) {
        if let Some(act) = self.run.action.clone() {
            if let Some(tr) = self.anim.as_deref_mut() {
                tr.set_pass(tr.now_g, self.run.t as f64, pass_scale(&act));
            }
            self.interpolate(&act, 0, fx);
        }
    }

    /// Interpolate(t) (0x1d777).
    fn interpolate(&mut self, act: &ActionData, t: u32, fx: &mut Effects) {
        while let Some(k) = act.keys.get(self.run.next_key) {
            if k.time > t {
                break;
            }
            if self.run.next_key == 0 && act.flags & ACT_TICKS == 0 {
                self.relax_untouched(act, 1.0);
            }
            for e in &k.events {
                self.apply_event(e, 1.0, fx);
            }
            if let Some(tr) = self.anim.as_deref_mut() {
                let g = tr.time_of(k.time as f64);
                tr.corner(g, &self.parts, true);
            }
            self.run.t_prev = k.time;
            self.run.next_key += 1;
        }
        if let Some(k) = act.keys.get(self.run.next_key) {
            let span = k.time.saturating_sub(self.run.t_prev);
            let f = if span == 0 {
                1.0
            } else {
                (t.saturating_sub(self.run.t_prev)) as f32 / span as f32
            };
            for e in &k.events {
                self.apply_event(e, f, fx);
            }
            if self.run.next_key == 0 && act.flags & ACT_TICKS == 0 {
                self.relax_untouched(act, f);
            }
        }
        self.run.t_prev = t;
    }

    /// RelaxUntouched (0x1d8b9): channels changed by earlier actions but not driven by this one
    /// move towards their defaults (POSITION snaps).
    fn relax_untouched(&mut self, act: &ActionData, f: f32) {
        for (i, p) in self.parts.iter_mut().enumerate() {
            if p.changed_old == 0 {
                continue;
            }
            let id = self.skel.parts[i].id;
            let touched = act.touched.get(&id).copied().unwrap_or(0);
            let bits = p.changed_old & !touched;
            let d = &self.skel.parts[i].def;
            let lerp = |c: &mut V3, t: V3| {
                for k in 0..3 {
                    c[k] += (t[k] - c[k]) * f;
                }
            };
            if bits & CH_ROTATE != 0 {
                for k in 0..3 {
                    p.cur.rotate[k] += wrap16(d.rotate[k] - p.cur.rotate[k]) * f;
                }
            }
            if bits & CH_OFFSET != 0 {
                lerp(&mut p.cur.offset, d.offset);
            }
            if bits & CH_VECTOR1 != 0 {
                lerp(&mut p.cur.v1, d.v1);
            }
            if bits & CH_VECTOR2 != 0 {
                lerp(&mut p.cur.v2, d.v2);
            }
            if bits & CH_POSITION != 0 {
                p.cur.position = d.position;
            }
            if f >= 1.0 {
                p.changed_old &= touched;
            }
        }
    }

    /// ApplyEvent / InterpEvent with fraction `f` (1 = in full).
    fn apply_event(&mut self, e: &ActEvent, f: f32, fx: &mut Effects) {
        let full = f >= 1.0;
        match e.t {
            ev::MOVE_THING => {
                let mut d = [0.0; 3];
                for k in 0..3 {
                    d[k] = (e.v[k] - self.run.last_move[k]) * f;
                    self.run.last_move[k] += d[k];
                }
                fx.moved = add(fx.moved, xf(&self.run.ref_m, d));
            }
            ev::ROTATE_THING => {
                for k in 0..3 {
                    let d = (e.v[k] - self.run.last_rot[k]) * f;
                    self.run.last_rot[k] += d;
                    self.ang[k] += d;
                }
            }
            ev::INTERACT => {
                if full {
                    let (kind, value) = (e.v[0] as i32, e.v[1] as i32);
                    if kind == 5 {
                        fx.sounds.push(value);
                    }
                    fx.cues.push(Cue::Interact {
                        part: e.id,
                        kind,
                        value,
                    });
                }
            }
            // SCRIPT_MOVE / SCRIPT_TURN (scene tracks): absolute world position / angles, linear,
            // angles with 16-bit wrap (docs/re/04 InterpEvent).
            // in full: then ResetActionFrame (0x1de37 / 0x1de71)
            ev::SCRIPT_MOVE => {
                let before = self.pos;
                for k in 0..3 {
                    self.pos[k] += (e.v[k] - self.pos[k]) * f;
                }
                if let Some(tr) = self.anim.as_deref_mut() {
                    // a move completed in full within the frame its segment began is a jump
                    if full && tr.fresh && len(sub(self.pos, before)) > 0.5 {
                        tr.jumped = true;
                    }
                }
                if full {
                    self.reset_action_frame();
                }
            }
            ev::SCRIPT_TURN => {
                let before = self.ang;
                for k in 0..3 {
                    self.ang[k] += wrap16(e.v[k] - self.ang[k]) * f;
                }
                if let Some(tr) = self.anim.as_deref_mut() {
                    if full && tr.fresh && len(sub(self.ang, before)) > 1.0 {
                        tr.jumped = true;
                    }
                }
                if full {
                    self.reset_action_frame();
                }
            }
            ev::ACTOR_REP if full => fx.cues.push(Cue::Rep(e.v[0] as i32)),
            ev::BACKGROUND if full => fx.cues.push(Cue::Background(e.v[0] as i32)),
            ev::ADD_PART if full => {
                let id = e.v[0] as i32;
                if !self.skel.by_id.contains_key(&id) {
                    let skel = Rc::make_mut(&mut self.skel);
                    if let Some(idx) = skel.add_part(e.id, id) {
                        while self.parts.len() <= idx {
                            self.parts.push(PartState::new(PartVals::default()));
                        }
                    }
                }
            }
            ev::CUT_PART if full => {
                if self.skel.by_id.contains_key(&e.id) {
                    Rc::make_mut(&mut self.skel).cut_part(e.id);
                }
            }
            ev::DEF_ROTATE
            | ev::DEF_OFFSET
            | ev::DEF_VECTOR1
            | ev::DEF_VECTOR2
            | ev::DEF_COLOUR
            | ev::DEF_FLAGS
            | ev::DEF_POSITION
                if full =>
            {
                let Some(&i) = self.skel.by_id.get(&e.id) else {
                    return;
                };
                let d = &mut Rc::make_mut(&mut self.skel).parts[i].def;
                match e.t {
                    ev::DEF_ROTATE => d.rotate = e.v,
                    ev::DEF_OFFSET => d.offset = e.v,
                    ev::DEF_VECTOR1 => d.v1 = e.v,
                    ev::DEF_VECTOR2 => d.v2 = e.v,
                    ev::DEF_POSITION => d.position = e.v,
                    ev::DEF_COLOUR => d.colour = (e.v[0] as i32 & 15) as u8,
                    _ => d.flags = e.v[0] as i32 as u16,
                }
            }
            ev::OFFSET_POINT if full => {
                // Point ids are global to the skeleton (ADD_POINT a).
                let id = e.id;
                if self.skel.points.iter().any(|p| p.id == id) {
                    let skel = Rc::make_mut(&mut self.skel);
                    for p in skel.points.iter_mut().filter(|p| p.id == id) {
                        p.offset = e.v;
                    }
                }
            }
            ev::TWO_PART_LIMB if full => {
                // 0x1f2c1: end.POSITION from the current pose (thing space), then flag 0x20 on the root.
                let Some(&root) = self.skel.by_id.get(&e.id) else {
                    return;
                };
                let end = self.skel.parts[root]
                    .children
                    .first()
                    .and_then(|&m| self.skel.parts[m].children.first().copied());
                if let Some(end) = end {
                    let mt = self.thing_matrix();
                    self.parts[end].cur.position = xft(&mt, sub(self.parts[end].pos, self.pos));
                    self.parts[end].cur.flags &= !(FLAG_ABS | FLAG_ABS_REF);
                }
                self.parts[root].cur.flags |= FLAG_LIMB;
                if let Some(tr) = self.anim.as_deref_mut() {
                    tr.pending_brk = true;
                }
            }
            // triangle colours / flags changed by a key (i = the triangle's id)
            ev::COLOUR_TRIANGLE | ev::TRIANGLE_FLAGS if full => {
                if self.skel.tris.iter().any(|t| t.id == e.id) {
                    let skel = Rc::make_mut(&mut self.skel);
                    for t in skel.tris.iter_mut().filter(|t| t.id == e.id) {
                        if e.t == ev::COLOUR_TRIANGLE {
                            t.front = e.v[0] as i32 as u8;
                            t.back = e.v[1] as i32 as u8;
                        } else {
                            t.flags = (t.flags & !(e.v[1] as i32 as u16)) | e.v[0] as i32 as u16;
                        }
                    }
                }
            }
            ev::DISP_PNT => {}
            ev::ROTATE
            | ev::OFFSET
            | ev::POSITION
            | ev::VECTOR1
            | ev::VECTOR2
            | ev::COLOUR
            | ev::FLAGS => {
                let Some(&i) = self.skel.by_id.get(&e.id) else {
                    return;
                };
                if i >= self.parts.len() {
                    return;
                }
                let p = &mut self.parts[i];
                let lerp = |c: &mut V3| {
                    for k in 0..3 {
                        c[k] += (e.v[k] - c[k]) * f;
                    }
                };
                match e.t {
                    ev::ROTATE => {
                        for k in 0..3 {
                            p.cur.rotate[k] += wrap16(e.v[k] - p.cur.rotate[k]) * f;
                        }
                        p.cur.flags &= !(FLAG_ABS | FLAG_ABS_REF);
                        p.changed |= CH_ROTATE;
                    }
                    ev::OFFSET => {
                        lerp(&mut p.cur.offset);
                        p.changed |= CH_OFFSET;
                    }
                    ev::POSITION => {
                        lerp(&mut p.cur.position);
                        p.cur.flags &= !(FLAG_ABS | FLAG_ABS_REF);
                        p.changed |= CH_POSITION;
                    }
                    ev::VECTOR1 => {
                        lerp(&mut p.cur.v1);
                        p.changed |= CH_VECTOR1;
                    }
                    ev::VECTOR2 => {
                        lerp(&mut p.cur.v2);
                        p.changed |= CH_VECTOR2;
                    }
                    ev::COLOUR if full => {
                        p.cur.colour = (e.v[0] as i32 & 15) as u8;
                        p.changed |= CH_COLOUR;
                    }
                    ev::FLAGS if full => {
                        p.cur.flags =
                            (p.cur.flags & !(e.v[1] as i32 as u16)) | e.v[0] as i32 as u16;
                    }
                    _ => {}
                }
            }
            t => {
                if full {
                    fx.cues.push(Cue::Unhandled(t));
                }
            }
        }
    }

    // ── skeleton solve (docs/re/03), in the original's fixed point ──

    /// Solve(thing) 0x18d0c — fills `pos`, `m` (and `mf`), `centre` of every part with the
    /// original's arithmetic: int16 values, 1.14 matrices, every product `>> 14` (floor), trig
    /// from the 256-entry tables (`angle >> 8`), Atan2 / Asin table based. Verified against the
    /// parts of the real saved games' memory images (tests/m4.rs).
    pub fn solve(&mut self) {
        let mt = self.thing_matrix_fixed();
        let tpos = qv(self.pos);
        let skel = self.skel.clone();
        for &r in &skel.roots {
            if r >= self.parts.len() {
                continue;
            }
            let off = qv(self.parts[r].cur.offset);
            let pos = vadd(tpos, fixed::matvec(&mt, off));
            self.solve_child(&skel, &mt, r, pos, mt);
        }
    }

    fn set_solved(&mut self, c: usize, pos: [i64; 3], m: M9) {
        let v2 = qv(self.parts[c].cur.v2);
        let centre = vadd(fixed::matvec(&m, v2), pos);
        let p = &mut self.parts[c];
        p.pos = fv(pos);
        p.mf = m;
        p.m = fm(&m);
        p.centre = fv(centre);
    }

    fn solve_child(&mut self, skel: &Skeleton, mt: &M9, c: usize, pos: [i64; 3], parent_m: M9) {
        if self.parts[c].cur.flags & FLAG_LIMB != 0 {
            self.parts[c].pos = fv(pos);
            self.parts[c].mf = parent_m;
            if self.solve_limb(skel, mt, c) {
                return;
            }
        }
        let m = rot_yxz_fixed(&parent_m, qa3(self.parts[c].cur.rotate));
        self.set_solved(c, pos, m);
        self.solve_children(skel, mt, c, 0);
    }

    fn solve_children(&mut self, skel: &Skeleton, mt: &M9, node: usize, skip: usize) {
        let (m, pos, v2) = (self.parts[node].mf, qv(self.parts[node].pos), qv(self.parts[node].cur.v2));
        for &c in skel.parts[node].children.iter().skip(skip) {
            if c >= self.parts.len() {
                continue;
            }
            let base = vadd(v2, qv(self.parts[c].cur.offset));
            let cp = vadd(pos, fixed::matvec(&m, base));
            self.solve_child(skel, mt, c, cp, m);
        }
    }

    /// PlaceEnd (0x18bba).
    fn place_end(&mut self, mt: &M9, end: usize) {
        let p = &self.parts[end];
        if p.cur.flags & FLAG_FIXED != 0 {
            return;
        }
        let position = qv(p.cur.position);
        let (pos, m) = if p.cur.flags & FLAG_ABS == 0 {
            (vadd(qv(self.pos), fixed::matvec(mt, position)), *mt)
        } else if p.cur.flags & FLAG_ABS_REF != 0 {
            let rm = qm(&self.run.ref_m);
            (vadd(qv(self.run.ref_pos), fixed::matvec(&rm, position)), rm)
        } else {
            (position, fixed::ID9)
        };
        let m = rot_yxz_fixed(&m, qa3(p.cur.rotate));
        self.set_solved(end, pos, m);
    }

    /// SolveLimb (0x19004…0x19409). Returns false if the limb is malformed (then solved as a
    /// plain part).
    fn solve_limb(&mut self, skel: &Skeleton, mt: &M9, root: usize) -> bool {
        let Some(&mid) = skel.parts[root].children.first() else {
            return false;
        };
        let Some(&end) = skel.parts[mid].children.first() else {
            return false;
        };
        if mid == root || end == root || end == mid || mid >= self.parts.len() || end >= self.parts.len() {
            return false;
        }
        let at = fixed::Atan::new();
        self.place_end(mt, end);
        let rm = self.parts[root].mf;
        let rpos = qv(self.parts[root].pos);
        let d = vsub(qv(self.parts[end].pos), rpos);
        let mut l = fixed::matvec(&transpose9(&rm), d);
        let yaw = at.atan2(l[0], l[2]);
        l = fixed::matvec(&fixed::rot(b'y', -yaw), l);
        let pit = at.atan2(-l[1], l[2]);
        l = fixed::matvec(&fixed::rot(b'x', -pit), l);
        let dist = l[2];
        let (rdef, mdef, edef) = (skel.parts[root].def, skel.parts[mid].def, skel.parts[end].def);
        let z = |v: V3| fixed::s16(q(v[2]));
        let l1 = z(rdef.v2) + z(mdef.offset);
        let l2 = z(mdef.v2) + z(edef.offset);
        let (a, b);
        if l1 + l2 > dist {
            self.parts[root].cur.v1[2] = rdef.v1[2];
            self.parts[root].cur.v2[2] = rdef.v2[2];
            self.parts[mid].cur.offset[2] = mdef.offset[2];
            self.parts[mid].cur.v1[2] = mdef.v1[2];
            self.parts[mid].cur.v2[2] = mdef.v2[2];
            self.parts[end].cur.offset[2] = edef.offset[2];
            if dist == 0 {
                a = 0x4000;
                b = 0x4000;
            } else if l1 == 0 || l2 == 0 {
                a = 0;
                b = 0;
            } else {
                let t = fixed::idiv(l1 * l1 - l2 * l2, dist) >> 1;
                let a1 = (dist >> 1) + t;
                let a2 = (dist >> 1) - t;
                a = 0x4000 - asin16(fixed::idiv(a1 << 14, l1));
                b = 0x4000 - asin16(fixed::idiv(a2 << 14, l2));
            }
        } else {
            a = 0;
            b = 0;
            let k = fixed::idiv(dist << 13, l1 + l2);
            let sc = |v: f32| ((q(v) * k) >> 13) as f32;
            self.parts[root].cur.v1[2] = sc(rdef.v1[2]);
            self.parts[root].cur.v2[2] = sc(rdef.v2[2]);
            self.parts[mid].cur.offset[2] = sc(mdef.offset[2]);
            self.parts[mid].cur.v1[2] = sc(mdef.v1[2]);
            self.parts[mid].cur.v2[2] = sc(mdef.v2[2]);
            self.parts[end].cur.offset[2] = sc(edef.offset[2]);
        }
        self.parts[mid].cur.rotate = [fixed::s16(-(a + b)) as f32, 0.0, 0.0];
        let mut m = fixed::matmul(&fixed::matmul(&rm, &fixed::rot(b'y', yaw)), &fixed::rot(b'x', pit));
        let mut roll = qa(self.parts[root].cur.rotate[2]);
        if self.parts[root].cur.flags & FLAG_AUTOROLL != 0 {
            let em = self.parts[end].mf;
            let col = [em[2] - em[1], em[5] - em[4], em[8] - em[7]];
            let e = fixed::matvec(&transpose9(&m), col);
            roll += at.atan2(e[0], -e[1]);
        }
        m = fixed::matmul(&fixed::matmul(&m, &fixed::rot(b'z', roll)), &fixed::rot(b'x', a));
        self.set_solved(root, rpos, m);
        // PlaceMid (0x1942a)
        let mm = rot_yxz_fixed(&m, qa3(self.parts[mid].cur.rotate));
        let base = vadd(qv(self.parts[root].cur.v2), qv(self.parts[mid].cur.offset));
        let mpos = vadd(rpos, fixed::matvec(&m, base));
        self.set_solved(mid, mpos, mm);
        self.solve_children(skel, mt, root, 1);
        self.solve_children(skel, mt, mid, 1);
        self.solve_children(skel, mt, end, 0);
        true
    }

    /// World position of point `i` (points hang off the part centre: `M·offset + centreW`).
    pub fn point_world(&self, i: usize) -> Option<V3> {
        let pt = self.skel.points.get(i)?;
        let p = self.parts.get(pt.part)?;
        Some(fv(vadd(fixed::matvec(&p.mf, qv(pt.offset)), qv(p.centre))))
    }

    /// Lowest point (max y) of the solved parts' ellipsoid bounding spheres, relative to `pos.y`.
    pub fn foot_clearance(&self) -> f32 {
        let mut best = f32::MIN;
        for (i, p) in self.parts.iter().enumerate() {
            let fl = p.cur.flags;
            if fl & 0x1c00 != 0 || self.skel.parts[i].def.v1 == [0.0; 3] {
                continue;
            }
            // extent along world y of the ellipsoid
            let mut ext = 0.0f32;
            for k in 0..3 {
                ext += (p.m[1][k] * p.cur.v1[k]).powi(2);
            }
            best = best.max(p.centre[1] + ext.sqrt());
        }
        best - self.pos[1]
    }
}

/// Game ticks per action-time unit (for the presentation knot recorder).
fn pass_scale(act: &ActionData) -> f64 {
    if act.flags & ACT_TICKS != 0 {
        1.0
    } else {
        act.duration.max(1) as f64 / 65536.0
    }
}

/// f32 → int16 world value (rounded, wrapped like a 16-bit store).
fn q(x: f32) -> i64 {
    if x.is_finite() {
        fixed::s16(x.round() as i64)
    } else {
        0
    }
}

/// f32 → u16 angle.
fn qa(x: f32) -> i64 {
    if x.is_finite() {
        (x.round() as i64) & 0xffff
    } else {
        0
    }
}

fn qv(v: V3) -> [i64; 3] {
    [q(v[0]), q(v[1]), q(v[2])]
}

fn qa3(v: V3) -> [i64; 3] {
    [qa(v[0]), qa(v[1]), qa(v[2])]
}

fn fv(v: [i64; 3]) -> V3 {
    [v[0] as f32, v[1] as f32, v[2] as f32]
}

fn vadd(a: [i64; 3], b: [i64; 3]) -> [i64; 3] {
    [fixed::s16(a[0] + b[0]), fixed::s16(a[1] + b[1]), fixed::s16(a[2] + b[2])]
}

fn vsub(a: [i64; 3], b: [i64; 3]) -> [i64; 3] {
    [fixed::s16(a[0] - b[0]), fixed::s16(a[1] - b[1]), fixed::s16(a[2] - b[2])]
}

/// 1.14 matrix → f32 (exact: every value is an int / 16384).
pub fn fm(m: &M9) -> M3 {
    let mut r = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            r[i][j] = m[3 * i + j] as f32 / 16384.0;
        }
    }
    r
}

/// f32 matrix → 1.14 (rounded).
pub fn qm(m: &M3) -> M9 {
    let mut r = [0i64; 9];
    for i in 0..3 {
        for j in 0..3 {
            let v = m[i][j] * 16384.0;
            r[3 * i + j] = if v.is_finite() { fixed::s16(v.round() as i64) } else { 0 };
        }
    }
    r
}

fn transpose9(m: &M9) -> M9 {
    [m[0], m[3], m[6], m[1], m[4], m[7], m[2], m[5], m[8]]
}

/// `M·Ry(r.y)·Rx(r.x)·Rz(r.z)` with a truncating 1.14 product after each factor.
pub fn rot_yxz_fixed(m: &M9, r: [i64; 3]) -> M9 {
    let m = fixed::matmul(m, &fixed::rot(b'y', r[1]));
    let m = fixed::matmul(&m, &fixed::rot(b'x', r[0]));
    fixed::matmul(&m, &fixed::rot(b'z', r[2]))
}

/// Asin 0x21b82: `s` in 1.14 → u16 angle in 256 steps. PROVISIONAL table form, inferred from
/// the 18 limb solves in the real saved games' memory images (all 18 reproduced; plain rounding
/// and other table steps fail): a 2049-entry table indexed by `|s| >> 3` holding
/// round(asin·128/π), sign restored.
pub fn asin16(s: i64) -> i64 {
    let m = (s.abs().min(16384) >> 3) << 3;
    let v = ((m as f64 / 16384.0).asin() * 128.0 / core::f64::consts::PI).round() as i64;
    (if s < 0 { -v } else { v }) << 8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(t: i16, i: i16, a: i16, b: i16, c: i16) -> Event {
        Event {
            t,
            i,
            a,
            b,
            c,
            s: None,
        }
    }

    /// A body with one two-bone leg: thigh (limb) → shin → foot.
    fn leg() -> Skeleton {
        let evs = vec![
            e(ev::ADD_PART_TO_THING, 0, 1, 0, 0),
            e(ev::OFFSET, 1, 0, -400, 0),
            e(ev::VECTOR1, 1, 50, 50, 50),
            e(ev::ADD_PART, 1, 2, 0, 0),
            e(ev::FLAGS, 2, 0x20, -1, 0),
            e(ev::ROTATE, 2, 16384, 0, 0),
            e(ev::VECTOR1, 2, 20, 20, 100),
            e(ev::VECTOR2, 2, 0, 0, 100),
            e(ev::ADD_PART, 2, 3, 0, 0),
            e(ev::OFFSET, 3, 0, 0, 100),
            e(ev::VECTOR1, 3, 20, 20, 100),
            e(ev::VECTOR2, 3, 0, 0, 100),
            e(ev::ADD_PART, 3, 4, 0, 0),
            e(ev::OFFSET, 4, 0, 0, 100),
            e(ev::POSITION, 4, 0, -50, 0),
            e(ev::VECTOR1, 4, 10, 10, 30),
        ];
        Skeleton::from_events("leg", &evs)
    }

    #[test]
    fn limb_reaches_target() {
        let mut a = Actor::new(Rc::new(leg()));
        a.pos = [100.0, 0.0, 50.0];
        a.solve();
        let foot = a.skel.by_id[&4];
        let mid = a.skel.by_id[&3];
        let root = a.skel.by_id[&2];
        // end joint exactly at the target
        let target = [100.0, -50.0, 50.0];
        assert!(len(sub(a.parts[foot].pos, target)) < 1e-3);
        // mid joint at distance L1 from the hip and L2 from the foot
        let hip = a.parts[root].pos;
        let knee = a.parts[mid].pos;
        assert!(
            (len(sub(knee, hip)) - 200.0).abs() < 2.0,
            "{}",
            len(sub(knee, hip))
        );
        // the shin's end (its centre + v2) lands on the foot, up to the 1/256-turn angle steps
        let shin_end = add(knee, xf(&a.parts[mid].m, [0.0, 0.0, 200.0]));
        assert!(len(sub(shin_end, target)) < 12.0, "{shin_end:?}");
    }

    #[test]
    fn limb_stretches_out_of_reach() {
        let mut s = leg();
        let foot = s.by_id[&4];
        s.parts[foot].def.position = [0.0, 300.0, 0.0]; // 700 below the hip, legs only 400
        let mut a = Actor::new(Rc::new(s));
        a.solve();
        let mid = a.skel.by_id[&3];
        let root = a.skel.by_id[&2];
        let k = 700.0 / 400.0;
        assert!((a.parts[root].cur.v2[2] - 100.0 * k).abs() < 0.5);
        assert!((len(sub(a.parts[mid].pos, a.parts[root].pos)) - 350.0).abs() < 1.0);
    }

    #[test]
    fn action_interpolates_and_moves() {
        let mut a = Actor::new(Rc::new(leg()));
        let act = ActionData::from_events(
            0,
            "walk",
            &[
                e(ev::PSEUDO_ACTION, 0, 100, 4 | 1, -1),
                e(ev::PSEUDO_KEY, 0, 32768u16 as i16, 0, 0),
                e(ev::MOVE_THING, 0, 0, 0, 100),
                e(ev::ROTATE, 1, 1000, 0, 0),
                e(ev::PSEUDO_KEY, 0, 65535u16 as i16, 0, 0),
                e(ev::MOVE_THING, 0, 0, 0, 200),
                e(ev::INTERACT, 3, 5, 21, 0),
            ],
        );
        let act = Rc::new(act);
        a.start_action(act.clone());
        let mut fx = Effects::default();
        let mut look = |_| None;
        a.advance(25, &mut look, &mut fx); // quarter way
        assert!((fx.moved[2] - 50.0).abs() < 1.0, "{:?}", fx.moved);
        let r = a.parts[a.skel.by_id[&1]].cur.rotate[0];
        assert!((r - 500.0).abs() < 10.0, "{r}");
        // full loop: total 200 per cycle, the frame is re-based each wrap
        let mut fx = Effects::default();
        for _ in 0..30 {
            a.advance(5, &mut look, &mut fx);
        }
        // 150 more ticks = 1.5 cycles → 300 units
        assert!((fx.moved[2] - 300.0).abs() < 6.0, "{:?}", fx.moved);
        assert_eq!(fx.sounds, vec![21]);
    }
}
