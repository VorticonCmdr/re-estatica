//! Actors, poses, actions and scenes (port of `actor.ts`).
//!
//! Ecstatica actors are trees of ellipsoids ("parts"). A part hangs off its parent's ellipsoid
//! centre (+OFFSET), is oriented by three 16-bit angles (R = Ry·Rx·Rz), and draws an ellipsoid
//! with half-axes VECTOR1 centred at VECTOR2 in its own frame. Arms and legs are "2-part limbs":
//! the hand/foot carries an absolute POSITION target in actor space and the two bones above are
//! solved by inverse kinematics. Coordinates: y points down, z forward.
use crate::fant::{ev, Event};
use std::collections::{BTreeMap, BTreeSet};

pub type Vec3 = [f64; 3];
/// Row-major 3×3 matrix.
pub type Mat3 = [f64; 9];

pub const IDENTITY: Mat3 = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub id: i32,
    pub name: String,
    /// Parent part id, -1 for parts added with `ADD_PART_TO_THING`.
    pub parent: i32,
    pub children: Vec<i32>,
    pub offset: Vec3,
    pub position: Vec3,
    pub rotate: Vec3,
    pub radii: Vec3,
    pub centre: Vec3,
    pub disp_pnt: Vec3,
    /// 0..15, see [`shade_index`].
    pub colour: u8,
    pub colour_flags: u16,
    pub flags: u16,
    pub depth: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    pub id: i32,
    pub part: i32,
    pub offset: Vec3,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tri {
    pub id: i32,
    pub points: Vec3,
    pub front: i32,
    pub back: i32,
    pub flags: u16,
}

/// A two-bone limb: `root` (thigh/upper arm) → `mid` (shin/forearm) → `end` (foot/hand).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limb {
    pub root: i32,
    pub mid: i32,
    pub end: i32,
    /// Bend direction: -1 if the mid part's rest x-rotation ≤ 0, else +1.
    pub sign: i32,
}

pub const FLAG_LIMB: u16 = 0x20;

#[derive(Debug, Clone, PartialEq)]
pub struct Actor {
    pub index: i32,
    pub name: String,
    pub parts: BTreeMap<i32, Part>,
    /// Part ids in definition order (solve order).
    pub order: Vec<i32>,
    pub root: i32,
    pub points: BTreeMap<i32, Point>,
    pub tris: Vec<Tri>,
    pub start_position: Vec3,
    pub thing_flags: Vec3,
    pub rep: i32,
    pub codes: Vec3,
    pub held_offset: Vec3,
    pub held_rotate: Vec3,
    pub limbs: Vec<Limb>,
}

#[inline]
fn v3(e: &Event) -> Vec3 {
    [e.a as f64, e.b as f64, e.c as f64]
}

/// Build an actor skeleton from its event stream. `part_name` maps a part id to a name.
pub fn build_actor(index: i32, name: &str, events: &[Event], part_name: impl Fn(i32) -> String) -> Actor {
    let mut a = Actor {
        index,
        name: name.to_string(),
        parts: BTreeMap::new(),
        order: Vec::new(),
        root: -1,
        points: BTreeMap::new(),
        tris: Vec::new(),
        start_position: [0.0; 3],
        thing_flags: [0.0; 3],
        rep: -1,
        codes: [0.0; 3],
        held_offset: [0.0; 3],
        held_rotate: [0.0; 3],
        limbs: Vec::new(),
    };
    let mut tri: Option<usize> = None;
    for e in events {
        let v = v3(e);
        let i = e.i as i32;
        match e.t {
            ev::ADD_PART_TO_THING | ev::ADD_PART => {
                let parent = if e.t == ev::ADD_PART { i } else { -1 };
                let id = e.a as i32;
                let depth = if parent >= 0 { a.parts.get(&parent).map_or(0, |p| p.depth) + 1 } else { 0 };
                let part = Part {
                    id,
                    name: part_name(id),
                    parent,
                    children: Vec::new(),
                    offset: [0.0; 3],
                    position: [0.0; 3],
                    rotate: [0.0; 3],
                    radii: [0.0; 3],
                    centre: [0.0; 3],
                    disp_pnt: [0.0; 3],
                    colour: 0,
                    colour_flags: 0,
                    flags: 0,
                    depth,
                };
                a.parts.insert(id, part);
                a.order.push(id);
                if parent >= 0 {
                    if let Some(p) = a.parts.get_mut(&parent) {
                        p.children.push(id);
                    }
                } else if a.root < 0 {
                    a.root = id;
                }
            }
            ev::OFFSET | ev::POSITION | ev::ROTATE | ev::VECTOR1 | ev::VECTOR2 | ev::DISP_PNT | ev::COLOUR
            | ev::FLAGS => {
                if let Some(p) = a.parts.get_mut(&i) {
                    match e.t {
                        ev::OFFSET => p.offset = v,
                        ev::POSITION => p.position = v,
                        ev::ROTATE => p.rotate = v,
                        ev::VECTOR1 => p.radii = v,
                        ev::VECTOR2 => p.centre = v,
                        ev::DISP_PNT => p.disp_pnt = v,
                        ev::COLOUR => {
                            p.colour = (e.a & 15) as u8;
                            p.colour_flags = e.b as u16;
                        }
                        _ => p.flags = e.a as u16,
                    }
                }
            }
            ev::ADD_POINT => {
                a.points.insert(e.a as i32, Point { id: e.a as i32, part: i, offset: [0.0; 3] });
            }
            ev::OFFSET_POINT => {
                if let Some(pt) = a.points.get_mut(&i) {
                    pt.offset = v;
                }
            }
            ev::ADD_TRIANGLE => {
                a.tris.push(Tri { id: i, points: v, front: 0, back: 0, flags: 0 });
                tri = Some(a.tris.len() - 1);
            }
            ev::COLOUR_TRIANGLE => {
                if let Some(t) = tri.and_then(|k| a.tris.get_mut(k)) {
                    t.front = e.a as i32;
                    t.back = e.b as i32;
                }
            }
            ev::TRIANGLE_FLAGS => {
                if let Some(t) = tri.and_then(|k| a.tris.get_mut(k)) {
                    t.flags = e.a as u16;
                }
            }
            ev::START_POSITION => a.start_position = v,
            ev::THING_FLAGS => a.thing_flags = v,
            ev::ACTOR_REP => a.rep = e.a as i32,
            ev::THING_CODE => a.codes = v,
            ev::HELD_OFFSET => a.held_offset = v,
            ev::HELD_ROTATE => a.held_rotate = v,
            _ => {}
        }
    }
    for &id in &a.order {
        let Some(p) = a.parts.get(&id) else { continue };
        if p.flags & FLAG_LIMB == 0 {
            continue;
        }
        let Some(mid) = p.children.first().and_then(|c| a.parts.get(c)) else { continue };
        let Some(&end) = mid.children.first() else { continue };
        a.limbs.push(Limb { root: id, mid: mid.id, end, sign: if mid.rotate[0] <= 0.0 { -1 } else { 1 } });
    }
    a
}

// ───────────────────────────── maths ─────────────────────────────

const TAU: f64 = std::f64::consts::PI * 2.0;

/// Rotation from three 16-bit angles (x, y, z), `R = Ry · Rx · Rz`.
pub fn rot_from_angles(a: Vec3) -> Mat3 {
    let x = (a[0] / 65536.0) * TAU;
    let y = (a[1] / 65536.0) * TAU;
    let z = (a[2] / 65536.0) * TAU;
    let (sx, cx) = x.sin_cos();
    let (sy, cy) = y.sin_cos();
    let (sz, cz) = z.sin_cos();
    [
        cy * cz + sy * sx * sz,
        -cy * sz + sy * sx * cz,
        sy * cx,
        cx * sz,
        cx * cz,
        -sx,
        -sy * cz + cy * sx * sz,
        sy * sz + cy * sx * cz,
        cy * cx,
    ]
}

/// Matrix product `a · b`.
pub fn mat_mul(a: &Mat3, b: &Mat3) -> Mat3 {
    let mut r = [0.0; 9];
    for i in 0..3 {
        for j in 0..3 {
            r[i * 3 + j] = a[i * 3] * b[j] + a[i * 3 + 1] * b[3 + j] + a[i * 3 + 2] * b[6 + j];
        }
    }
    r
}

/// Matrix × vector.
pub fn xf(m: &Mat3, v: Vec3) -> Vec3 {
    [
        m[0] * v[0] + m[1] * v[1] + m[2] * v[2],
        m[3] * v[0] + m[4] * v[1] + m[5] * v[2],
        m[6] * v[0] + m[7] * v[1] + m[8] * v[2],
    ]
}

#[inline]
fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
#[inline]
fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
#[inline]
fn len(a: Vec3) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}
fn rot_x(t: f64) -> Mat3 {
    let (s, c) = t.sin_cos();
    [1.0, 0.0, 0.0, 0.0, c, -s, 0.0, s, c]
}
fn nz(x: f64) -> f64 {
    if x == 0.0 || x.is_nan() {
        1.0
    } else {
        x
    }
}
/// Shortest-arc rotation taking direction a onto direction b.
fn arc(a: Vec3, b: Vec3) -> Mat3 {
    let la = nz(len(a));
    let lb = nz(len(b));
    let (ax, ay, az) = (a[0] / la, a[1] / la, a[2] / la);
    let (bx, by, bz) = (b[0] / lb, b[1] / lb, b[2] / lb);
    let vx = ay * bz - az * by;
    let vy = az * bx - ax * bz;
    let vz = ax * by - ay * bx;
    let c = ax * bx + ay * by + az * bz;
    if c < -0.999999 {
        return [-1.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 1.0];
    }
    let k = 1.0 / (1.0 + c);
    [
        1.0 - k * (vy * vy + vz * vz),
        -vz + k * vx * vy,
        vy + k * vx * vz,
        vz + k * vx * vy,
        1.0 - k * (vx * vx + vz * vz),
        -vx + k * vy * vz,
        -vy + k * vx * vz,
        vx + k * vy * vz,
        1.0 - k * (vx * vx + vy * vy),
    ]
}

// ───────────────────────────── posing ─────────────────────────────

/// Animatable state of one part.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PartPose {
    pub offset: Vec3,
    pub position: Vec3,
    pub rotate: Vec3,
    pub radii: Vec3,
    pub centre: Vec3,
    pub colour: u8,
}

pub type Pose = BTreeMap<i32, PartPose>;

/// Solved part: joint `t`, orientation `r`, ellipsoid centre `c` (all actor space unless placed).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Solved {
    pub t: Vec3,
    pub r: Mat3,
    pub c: Vec3,
    pub radii: Vec3,
    pub colour: u8,
}

pub type SolvedPose = BTreeMap<i32, Solved>;

/// The actor's rest pose.
pub fn base_pose(a: &Actor) -> Pose {
    a.parts
        .iter()
        .map(|(&id, p)| {
            (id, PartPose { offset: p.offset, position: p.position, rotate: p.rotate, radii: p.radii, centre: p.centre, colour: p.colour })
        })
        .collect()
}

/// Forward kinematics plus two-bone IK for limbs (when `use_ik`). Parts missing from `pose`
/// are skipped.
pub fn solve_pose(a: &Actor, pose: &Pose, use_ik: bool) -> SolvedPose {
    let mut out: SolvedPose = BTreeMap::new();
    let mut preset: BTreeSet<i32> = BTreeSet::new();
    let mut limb_of: BTreeMap<i32, Limb> = BTreeMap::new();
    if use_ik {
        for l in &a.limbs {
            limb_of.insert(l.root, *l);
        }
    }
    for &id in &a.order {
        let (Some(p), Some(s)) = (a.parts.get(&id), pose.get(&id)) else { continue };
        let mut cur = out.get(&id).copied().unwrap_or(Solved { t: [0.0; 3], r: [0.0; 9], c: [0.0; 3], radii: s.radii, colour: s.colour });
        cur.radii = s.radii;
        cur.colour = s.colour;
        if !preset.contains(&id) {
            match (out.get(&p.parent), pose.get(&p.parent)) {
                (Some(parent), Some(ps)) => {
                    cur.t = add(parent.t, xf(&parent.r, add(ps.centre, s.offset)));
                    cur.r = mat_mul(&parent.r, &rot_from_angles(s.rotate));
                }
                (Some(_), None) => {
                    // Parent solved but has no pose entry: the TS would throw here; treat as root.
                    cur.t = s.offset;
                    cur.r = rot_from_angles(s.rotate);
                }
                (None, _) => {
                    cur.t = s.offset;
                    cur.r = rot_from_angles(s.rotate);
                }
            }
        }
        if let Some(limb) = limb_of.get(&id).filter(|_| !preset.contains(&id)) {
            if let (Some(ms), Some(es)) = (pose.get(&limb.mid), pose.get(&limb.end)) {
                let k = add(s.centre, ms.offset); // knee/elbow in root frame
                let h = add(ms.centre, es.offset); // hand/foot in mid frame
                let d = sub(es.position, cur.t);
                let dist = len(d);
                if dist > 1e-3 && len(k) > 1e-3 && len(h) > 1e-3 {
                    let mut t0 = k[1].atan2(k[2]) - h[1].atan2(h[2]);
                    let full = len(k) + len(h);
                    let reach = |t: f64| len(add(k, xf(&rot_x(t), h)));
                    if (reach(t0) - full).abs() > (reach(-t0) - full).abs() {
                        t0 = -t0;
                    }
                    let sign = limb.sign as f64;
                    let (mut lo, mut hi) = (0.0f64, std::f64::consts::PI);
                    for _ in 0..32 {
                        let m = (lo + hi) / 2.0;
                        if reach(t0 + sign * m) > dist {
                            lo = m;
                        } else {
                            hi = m;
                        }
                    }
                    let th = t0 + sign * lo;
                    let bend = rot_x(th);
                    let e = add(k, xf(&bend, h));
                    cur.r = mat_mul(&arc(xf(&cur.r, e), d), &cur.r);
                    let mid_r = mat_mul(&cur.r, &bend);
                    let mid = Solved { t: add(cur.t, xf(&cur.r, k)), r: mid_r, c: [0.0; 3], radii: ms.radii, colour: ms.colour };
                    let end = Solved { t: add(mid.t, xf(&mid.r, h)), r: rot_from_angles(es.rotate), c: [0.0; 3], radii: es.radii, colour: es.colour };
                    out.insert(limb.mid, mid);
                    out.insert(limb.end, end);
                    preset.insert(limb.mid);
                    preset.insert(limb.end);
                    // Degenerate limb that references itself: the TS re-reads `out.get(id)`.
                    if limb.end == id {
                        cur = end;
                    } else if limb.mid == id {
                        cur = mid;
                    }
                }
            }
        }
        cur.c = add(cur.t, xf(&cur.r, s.centre));
        out.insert(id, cur);
    }
    out
}

/// World position (actor space unless placed) of a named point.
pub fn point_world(a: &Actor, pose: &Pose, solved: &SolvedPose, point_id: i32) -> Option<Vec3> {
    let pt = a.points.get(&point_id)?;
    let s = solved.get(&pt.part)?;
    let ps = pose.get(&pt.part)?;
    Some(add(s.t, xf(&s.r, add(ps.centre, pt.offset))))
}

// ───────────────────────────── animation ─────────────────────────────

/// One animated channel. `kind` is the event type (ROTATE, OFFSET, POSITION, VECTOR1, VECTOR2,
/// or SCRIPT_MOVE / SCRIPT_TURN for scene root motion).
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub kind: i16,
    /// Part id (-1 for scene move/turn tracks).
    pub part: i32,
    pub times: Vec<f64>,
    pub values: Vec<Vec3>,
}

impl Track {
    fn new(kind: i16, part: i32) -> Self {
        Track { kind, part, times: Vec::new(), values: Vec::new() }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RootMotion {
    pub time: f64,
    pub moved: Option<Vec3>,
    pub turn: Option<Vec3>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActionCue {
    pub time: f64,
    pub kind: i32,
    pub value: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    pub index: i32,
    pub name: String,
    /// Length in game ticks (≈ 1/70 s); 70 if no PSEUDO_ACTION.
    pub duration: i32,
    pub flags: u16,
    pub param: i32,
    pub next: i32,
    /// Key times, fractions 0…65535 of the duration.
    pub key_times: Vec<u32>,
    pub tracks: Vec<Track>,
    pub parts: BTreeSet<i32>,
    pub event_count: usize,
    pub root_motion: Vec<RootMotion>,
    pub cues: Vec<ActionCue>,
}

impl Action {
    /// Duration in seconds at the assumed 70 Hz tick rate.
    pub fn seconds(&self) -> f64 {
        self.duration as f64 / TICKS_PER_SECOND
    }
}

/// Assumed animation tick rate.
pub const TICKS_PER_SECOND: f64 = 70.0;

fn is_tracked(t: i16) -> bool {
    matches!(t, ev::ROTATE | ev::OFFSET | ev::POSITION | ev::VECTOR1 | ev::VECTOR2)
}

pub fn build_action(index: i32, name: &str, events: &[Event]) -> Action {
    let mut act = Action {
        index,
        name: name.to_string(),
        duration: 70,
        flags: 0,
        param: 0,
        next: -1,
        key_times: Vec::new(),
        tracks: Vec::new(),
        parts: BTreeSet::new(),
        event_count: events.len(),
        root_motion: Vec::new(),
        cues: Vec::new(),
    };
    let mut by_key: BTreeMap<(i16, i32), usize> = BTreeMap::new();
    let mut time = 0f64;
    for e in events {
        match e.t {
            ev::PSEUDO_ACTION => {
                act.duration = (e.a as i32).max(1);
                act.flags = e.b as u16;
                act.param = e.c as i32;
            }
            ev::PSEUDO_ACTION_2 => act.next = e.a as i32,
            ev::PSEUDO_KEY => {
                let k = e.a as u16 as u32;
                time = k as f64;
                act.key_times.push(k);
            }
            t if is_tracked(t) => {
                let part = e.i as i32;
                let k = *by_key.entry((t, part)).or_insert_with(|| {
                    act.tracks.push(Track::new(t, part));
                    act.parts.insert(part);
                    act.tracks.len() - 1
                });
                act.tracks[k].times.push(time);
                act.tracks[k].values.push(v3(e));
            }
            ev::MOVE_THING => act.root_motion.push(RootMotion { time, moved: Some(v3(e)), turn: None }),
            ev::ROTATE_THING => act.root_motion.push(RootMotion { time, moved: None, turn: Some(v3(e)) }),
            ev::INTERACT => act.cues.push(ActionCue { time, kind: e.a as i32, value: e.b as i32 }),
            _ => {}
        }
    }
    act
}

/// Wrap a 16-bit angle difference into [-32768, 32768).
pub fn wrap16(d: f64) -> f64 {
    (((d + 32768.0) % 65536.0) + 65536.0) % 65536.0 - 32768.0
}

/// Interpolate one channel at time `t`. `period > 0` wraps around (looping); otherwise the ends
/// hold, and before the first key the value blends from `rest` at time 0. `angles` interpolates
/// along the shortest 16-bit arc. `None` if the track has no keys.
pub fn sample_track(tr: &Track, t: f64, period: f64, rest: Vec3, angles: bool) -> Option<Vec3> {
    let n = tr.times.len().min(tr.values.len());
    if n == 0 {
        return None;
    }
    let mut k = 0;
    while k < n && tr.times[k] < t {
        k += 1;
    }
    let (t0, t1, v0, v1);
    if k == 0 {
        t1 = tr.times[0];
        v1 = tr.values[0];
        if period > 0.0 {
            t0 = tr.times[n - 1] - period;
            v0 = tr.values[n - 1];
        } else {
            t0 = 0.0;
            v0 = rest;
        }
    } else if k == n {
        t0 = tr.times[n - 1];
        v0 = tr.values[n - 1];
        if period > 0.0 {
            t1 = tr.times[0] + period;
            v1 = tr.values[0];
        } else {
            t1 = t0;
            v1 = v0;
        }
    } else {
        t0 = tr.times[k - 1];
        v0 = tr.values[k - 1];
        t1 = tr.times[k];
        v1 = tr.values[k];
    }
    let u = if t1 > t0 { ((t - t0) / (t1 - t0)).clamp(0.0, 1.0) } else { 1.0 };
    let mut out = [0.0; 3];
    for i in 0..3 {
        out[i] = if angles { v0[i] + wrap16(v1[i] - v0[i]) * u } else { v0[i] + (v1[i] - v0[i]) * u };
    }
    Some(out)
}

/// Reset `out` to `base` and apply every track at time `t` (in-place variant of [`sample_tracks`]).
pub fn sample_tracks_into(base: &Pose, tracks: &[Track], t: f64, period: f64, out: &mut Pose) {
    for (id, b) in base {
        out.insert(*id, *b);
    }
    for tr in tracks {
        let Some(s) = out.get_mut(&tr.part) else { continue };
        let target = match tr.kind {
            ev::ROTATE => &mut s.rotate,
            ev::OFFSET => &mut s.offset,
            ev::POSITION => &mut s.position,
            ev::VECTOR1 => &mut s.radii,
            _ => &mut s.centre,
        };
        if let Some(v) = sample_track(tr, t, period, *target, tr.kind == ev::ROTATE) {
            *target = v;
        }
    }
}

/// Base pose with the tracks applied at time `t`.
pub fn sample_tracks(base: &Pose, tracks: &[Track], t: f64, period: f64) -> Pose {
    let mut out = Pose::new();
    sample_tracks_into(base, tracks, t, period, &mut out);
    out
}

/// Sample an action at `t ∈ [0, 65536)` on top of the actor's base pose.
pub fn sample_action(base: &Pose, act: &Action, t: f64, looping: bool) -> Pose {
    sample_tracks(base, &act.tracks, t, if looping { 65536.0 } else { 0.0 })
}

/// Move a solved (actor-local) pose into the world: `p' = R·p + position`, `R = rot(turn)`.
pub fn place_in_world(solved: &mut SolvedPose, position: Vec3, turn: Vec3) {
    let m = rot_from_angles(turn);
    for s in solved.values_mut() {
        s.t = add(xf(&m, s.t), position);
        s.c = add(xf(&m, s.c), position);
        s.r = mat_mul(&m, &s.r);
    }
}

// ───────────────────────────── scenes ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneCue {
    pub frame: f64,
    pub part: i32,
    pub kind: i32,
    pub value: i32,
}

/// Per-actor script inside a scene; key times are absolute frame numbers.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneTrack {
    /// Actor slot index.
    pub actor: i32,
    pub length: i32,
    pub flags: u16,
    pub key_frames: Vec<u32>,
    /// SCRIPT_MOVE keys (root position).
    pub moves: Track,
    /// SCRIPT_TURN keys (root rotation).
    pub turn: Track,
    pub tracks: Vec<Track>,
    pub cues: Vec<SceneCue>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    pub index: i32,
    pub name: String,
    pub length: i32,
    pub header: Vec3,
    pub header2: Vec3,
    /// NEXT_SCENE names.
    pub links: Vec<String>,
    pub tracks: Vec<SceneTrack>,
    pub event_count: usize,
}

pub fn build_scene(index: i32, name: &str, events: &[Event]) -> Scene {
    let mut sc = Scene {
        index,
        name: name.to_string(),
        length: 1,
        header: [0.0; 3],
        header2: [0.0; 3],
        links: Vec::new(),
        tracks: Vec::new(),
        event_count: events.len(),
    };
    let mut by_key: BTreeMap<(i16, i32), usize> = BTreeMap::new();
    let mut frame = 0f64;
    for e in events {
        match e.t {
            ev::PSEUDO_SCENE => {
                sc.header = v3(e);
                continue;
            }
            ev::PSEUDO_SCENE_2 => {
                sc.header2 = v3(e);
                continue;
            }
            ev::NEXT_SCENE => {
                if let Some(s) = e.s.as_ref().filter(|s| !s.is_empty()) {
                    sc.links.push(s.clone());
                }
                continue;
            }
            ev::PSEUDO_SCRIPT => {
                let cur = SceneTrack {
                    actor: e.c as i32,
                    length: (e.a as i32).max(1),
                    flags: e.b as u16,
                    key_frames: Vec::new(),
                    moves: Track::new(ev::SCRIPT_MOVE, -1),
                    turn: Track::new(ev::SCRIPT_TURN, -1),
                    tracks: Vec::new(),
                    cues: Vec::new(),
                };
                by_key.clear();
                frame = 0.0;
                sc.length = sc.length.max(cur.length);
                sc.tracks.push(cur);
                continue;
            }
            _ => {}
        }
        let Some(cur) = sc.tracks.last_mut() else { continue };
        match e.t {
            ev::PSEUDO_KEY => {
                let f = e.a as u16 as u32;
                frame = f as f64;
                cur.key_frames.push(f);
                sc.length = sc.length.max(f as i32);
            }
            ev::SCRIPT_MOVE => {
                cur.moves.times.push(frame);
                cur.moves.values.push(v3(e));
            }
            ev::SCRIPT_TURN => {
                cur.turn.times.push(frame);
                cur.turn.values.push(v3(e));
            }
            t if is_tracked(t) => {
                let part = e.i as i32;
                let k = *by_key.entry((t, part)).or_insert_with(|| {
                    cur.tracks.push(Track::new(t, part));
                    cur.tracks.len() - 1
                });
                cur.tracks[k].times.push(frame);
                cur.tracks[k].values.push(v3(e));
            }
            ev::INTERACT => cur.cues.push(SceneCue { frame, part: e.i as i32, kind: e.a as i32, value: e.b as i32 }),
            _ => {}
        }
    }
    sc
}

// ───────────────────────────── colours ─────────────────────────────

/// The 16 ellipsoid colours → (palette ramp, darkness bias) as built by the game's map-palette init.
pub const COLOUR_RAMP: [(u8, i32); 16] = [
    (0, 0), (1, 80), (1, 48), (1, 0), (2, 48), (2, 0), (3, 48), (3, 0),
    (4, 48), (4, 0), (5, 48), (5, 0), (6, 48), (6, 0), (7, 48), (8, 0),
];

/// Lightness 0…127 → palette index for one of the 16 part colours.
pub fn shade_index(colour: u8, lightness: i32) -> u8 {
    let (ramp, bias) = COLOUR_RAMP[(colour & 15) as usize];
    let t = ((lightness >> 1) + 63 - bias).clamp(0, 127);
    (ramp as i32 * 32 + (t >> 2)).min(255) as u8
}
