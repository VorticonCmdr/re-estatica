//! Presentation-side animation: **SmoothAnimation** (setting 10) and **SplineInterpolation**
//! (setting 11). Game logic is untouched by both: it still runs one GameFrame per BIOS tick
//! (18.2 Hz, dt = 3), with the same RNG order, linear key interpolation, 1⁄256-turn table trig,
//! root motion, strike cues and hit points. Everything here only decides how the *drawn* poses
//! look.
//!
//! # What is stored
//! At the end of every GameFrame (while either setting is on) [`Game::anim_end_frame`] takes a
//! [`Snap`] of every drawn thing: thing position / angles / held matrix and holder, root-motion
//! reference frame, the per-part animated inputs (`PartVals`: rotate, offset, position,
//! VECTOR1/2, colour, flags) plus the last solved transform (only used for FIXED parts), the
//! skeleton (`Rc`, for added / cut parts and triangles), scene / repertoire, and — for the spline —
//! the knot list described below. The previous frame's snaps are kept as well.
//!
//! # Presented time, α and latency
//! A display frame between two GameFrames is drawn at `α = (ticks since the last GameFrame ·
//! tick length + accumulator) / frame length` ∈ [0, 1) ([`crate::timestep::Clock::frame_phase`]),
//! blending snap(n−1) → snap(n). So the picture runs **one logic frame (≈ 55 ms) behind** the
//! simulation; at α → 1 it reaches the newest logic pose. Inputs are blended, not matrices:
//! angles along the shortest way (`wrap16`), offsets / positions / IK targets linearly, and the
//! skeleton is re-solved in floating point ([`solve`]) with exact trigonometry (no 1⁄256-turn
//! steps), so parts stay rigid and attached and IK feet are re-placed by the IK.
//!
//! # Discontinuities (snap = draw the newest pose, no blending)
//! Explicit events, not distance thresholds: a camera cut / view load during the frame (the
//! game's cut counter), a dt = 0 frame, any `render` outside the tick loop (debug placement,
//! loads, settings), menus; per thing: not drawn in the previous frame (entering the world /
//! view), a new actor (scene "absolute start", reset, saved-game load: new trace serial), scene
//! entered / left, repertoire swapped, held / released, skeleton topology changed (ADD_PART /
//! CUT_PART), structural part flags changed (limb / absolute / fixed), root-motion frame
//! re-based under ABS_REF parts, and SCRIPT_MOVE / SCRIPT_TURN jumps (a scripted move completed
//! in full within the frame its key segment began). Static ("baked") things are never blended.
//!
//! # Spline
//! The action player records the corners of the original's piecewise-linear channels
//! ([`trace`]); at capture the next two key corners are predicted from the action data exactly
//! as the player will reach them (wrap16 targets, RelaxUntouched in the first segment, loop
//! hold). The presented value is the monotone cubic Hermite through those corners ([`spline`])
//! evaluated at the presented time, so it passes through the same key values at the same key
//! times with continuous velocity. It is checked against the actual logic value at the logic
//! time; a thing whose corners do not reproduce the logic pose (an event the model does not
//! cover) falls back to linear for that frame ([`Stats::spline_fallbacks`]).
pub mod solve;
pub mod spline;
pub mod trace;

use crate::actor::{Actor, PartState, Skeleton, ACT_LOOP, ACT_TICKS, CH_POSITION, CH_ROTATE, CH_OFFSET, CH_VECTOR1, CH_VECTOR2};
use crate::actor::{FLAG_ABS, FLAG_ABS_REF, FLAG_FIXED, FLAG_LIMB};
use crate::enhanced::{DrawList, DrawPart, DrawTri};
use crate::math::*;
use crate::Game;
use solve::{ThingFrame, PP};
use std::rc::Rc;
use trace::{Chan, Corner, CH};

/// Part flags whose change between two frames forbids blending.
const STRUCT_FLAGS: u16 = FLAG_LIMB | FLAG_ABS | FLAG_ABS_REF | FLAG_FIXED;

/// Knots of one thing's spline: corner times and corners (history + predicted).
#[derive(Clone, Debug)]
pub struct Knots {
    pub ts: Vec<f64>,
    pub pts: Vec<Rc<Corner>>,
    /// Parts covered by every corner.
    pub parts: usize,
}

/// What presentation keeps of one drawn thing at one logic frame.
#[derive(Clone, Debug)]
pub struct Snap {
    pub idx: usize,
    pub serial: u64,
    pub pos: V3,
    pub ang: V3,
    pub held_by: Option<(usize, i32)>,
    pub held_m: Option<M3>,
    /// Held pose for the hand it is in: (offset, rotate).
    pub held_pose: (V3, V3),
    pub ref_m: M3,
    pub ref_pos: V3,
    pub skel: Rc<Skeleton>,
    pub parts: Vec<PartState>,
    pub scene: Option<usize>,
    pub rep_idx: i32,
    pub static_: bool,
    /// Do not blend from the previous frame.
    pub snap: bool,
    /// Global animation time of this pose.
    pub g: f64,
    pub knots: Option<Knots>,
    /// Per part: channels that are IK solve outputs (bit per channel), not animated inputs.
    pub out_mask: Vec<u16>,
    /// Spline continuity correction over this frame (per part and channel: value and velocity
    /// offset at the previous logic time, see [`continuity`]).
    pub corr: Option<Vec<[(f32, f32); CH]>>,
}

/// Counters for tests and reports.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub captures: u64,
    pub thing_frames: u64,
    pub snapped_things: u64,
    pub snapped_frames: u64,
    pub spline_things: u64,
    pub spline_fallbacks: u64,
    pub presents: u64,
}

/// One presented thing (scratch, reused).
#[derive(Clone, Debug, Default)]
pub struct Pose {
    pub idx: usize,
    pub parts: Vec<PP>,
    pub frame: Option<ThingFrame>,
}

/// Presentation state (owned by [`crate::enhanced::EnhState`]).
#[derive(Default)]
pub struct Presenter {
    pub prev: Vec<Snap>,
    pub cur: Vec<Snap>,
    pub g_prev: f64,
    pub g_cur: f64,
    /// The whole newest frame is drawn without blending.
    pub snap_all: bool,
    /// Global animation time (sum of GameFrame dt, game ticks).
    pub clock: f64,
    serial: u64,
    last_cuts: u32,
    /// Traces are installed (an animation setting was on at the last frame).
    pub on: bool,
    /// `render` is being called by `tick` right after logic frames (not from outside).
    pub(crate) in_tick: bool,
    pub stats: Stats,
    /// Presented poses of the last [`Game::anim_build_list`] (draw order).
    pub poses: Vec<Pose>,
    /// α used by the last build.
    pub alpha: f32,
}

/// Channel bit masks of the IK outputs (see [`Snap::out_mask`]).
fn limb_out_mask(skel: &Skeleton, parts: &[PartState]) -> Vec<u16> {
    use trace::{C_OFF, C_ROT, C_V1, C_V2};
    let mut m = vec![0u16; parts.len()];
    for (r, p) in parts.iter().enumerate() {
        if p.cur.flags & FLAG_LIMB == 0 {
            continue;
        }
        let Some(&mid) = skel.parts.get(r).and_then(|d| d.children.first()) else { continue };
        let Some(&end) = skel.parts.get(mid).and_then(|d| d.children.first()) else { continue };
        if mid >= m.len() || end >= m.len() {
            continue;
        }
        m[r] |= 1 << (C_V1 + 2) | 1 << (C_V2 + 2);
        m[mid] |= 1 << (C_OFF + 2) | 1 << (C_V1 + 2) | 1 << (C_V2 + 2) | 0b111 << C_ROT;
        m[end] |= 1 << (C_OFF + 2);
    }
    m
}

/// Predict the corners the action player will reach next (at most two) and assemble the knot
/// list of an actor; `None` when there is no usable history.
fn knots_of(a: &Actor) -> Option<Knots> {
    use trace::{group_of, C_OFF, C_POS, C_ROT, C_V1, C_V2};
    let tr = a.anim.as_deref()?;
    let last = tr.corners.back()?.clone();
    if tr.corners.iter().any(|c| c.brk) {
        return None;
    }
    let mut pts: Vec<Rc<Corner>> = tr.corners.iter().cloned().collect();
    if let Some(act) = a.run.action.as_ref().filter(|_| !a.run.finished) {
        let ticks = act.flags & ACT_TICKS != 0;
        let scale = if ticks { 1.0 } else { act.duration.max(1) as f64 / 65536.0 };
        let t_now = if ticks { a.run.t.min(act.duration) } else { a.run.t } as f64;
        let g = |tau: f64| tr.now_g + (tau - t_now) * scale;
        let mut prev: Vec<Chan> = last.vals.clone();
        let mut j = a.run.next_key;
        // RelaxUntouched while heading for the first key: untouched channels changed by earlier
        // actions go to their defaults; POSITION snaps at once (a jump at the segment start)
        let relax: Vec<u8> = if j == 0 && !ticks {
            a.parts
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let id = a.skel.parts.get(i).map_or(-1, |d| d.id);
                    p.changed_old & !act.touched.get(&id).copied().unwrap_or(0)
                })
                .collect()
        } else {
            Vec::new()
        };
        if relax.iter().any(|b| b & CH_POSITION != 0) {
            for (i, b) in relax.iter().enumerate() {
                if b & CH_POSITION != 0 && i < prev.len() {
                    let d = a.skel.parts[i].def.position;
                    prev[i][C_POS..C_POS + 3].copy_from_slice(&d);
                }
            }
            pts.push(Rc::new(Corner { t: last.t, vals: prev.clone(), brk: false }));
        }
        let looping = act.flags & ACT_LOOP != 0 && !a.run.no_loop;
        for _ in 0..2 {
            let t_last = pts.last().map_or(f64::MIN, |c| c.t);
            if let Some(k) = act.keys.get(j) {
                let mut v = prev.clone();
                if j == 0 && !ticks {
                    for (i, b) in relax.iter().enumerate() {
                        if i >= v.len() {
                            continue;
                        }
                        let d = a.skel.parts[i].def;
                        if b & CH_ROTATE != 0 {
                            for c in 0..3 {
                                v[i][C_ROT + c] = prev[i][C_ROT + c] + wrap16(d.rotate[c] - prev[i][C_ROT + c]);
                            }
                        }
                        for (bit, grp, dv) in [(CH_OFFSET, C_OFF, d.offset), (CH_VECTOR1, C_V1, d.v1), (CH_VECTOR2, C_V2, d.v2)] {
                            if b & bit != 0 {
                                v[i][grp..grp + 3].copy_from_slice(&dv);
                            }
                        }
                    }
                }
                for e in &k.events {
                    let Some(grp) = group_of(e.t) else { continue };
                    let Some(&i) = a.skel.by_id.get(&e.id) else { continue };
                    if i >= v.len() {
                        continue;
                    }
                    for c in 0..3 {
                        v[i][grp + c] = if grp == C_ROT { prev[i][grp + c] + wrap16(e.v[c] - prev[i][grp + c]) } else { e.v[c] };
                    }
                }
                let t = g(k.time as f64).max(t_last);
                pts.push(Rc::new(Corner { t, vals: v.clone(), brk: false }));
                prev = v;
                j += 1;
            } else {
                if !ticks && (looping || act.next >= 0) {
                    let t = g(65536.0);
                    if t > t_last + 1e-6 {
                        pts.push(Rc::new(Corner { t, vals: prev.clone(), brk: false }));
                    }
                }
                break;
            }
        }
    }
    let parts = pts.iter().map(|c| c.vals.len()).min().unwrap_or(0);
    let ts = pts.iter().map(|c| c.t).collect();
    Some(Knots { ts, pts, parts })
}

/// Spline continuity across logic frames. Each capture brings a new knot list (an action
/// switch inserts a corner mid-segment, a prediction gets replaced by what actually happened, a
/// thing goes between spline and linear fallback), so the new curve need not start where the
/// presented one ended. The difference in value and velocity at the previous logic time is
/// faded out over the frame with a cubic Hermite term (value and slope at the start, zero at the
/// end): presented motion stays C1 across captures and reaches the new curve exactly at α = 1.
fn continuity(p: &Snap, s: &Snap, g0: f64, frame: f64) -> Option<Vec<[(f32, f32); CH]>> {
    let ks = s.knots.as_ref()?;
    if frame <= 1e-9 || g0 < ks.ts[0] {
        return None;
    }
    let seg_new = spline::locate(&ks.ts, g0);
    let seg_old = p.knots.as_ref().filter(|k| g0 >= k.ts[0]).map(|k| (k, spline::locate(&k.ts, g0)));
    let n = ks.parts.min(p.parts.len());
    let mut out = vec![[(0.0f32, 0.0f32); CH]; s.parts.len()];
    for (i, o) in out.iter_mut().enumerate().take(n) {
        let m = s.out_mask.get(i).copied().unwrap_or(0);
        let lin = trace::chans(&p.parts[i].cur);
        for (c, oc) in o.iter_mut().enumerate() {
            if m & (1 << c) != 0 {
                continue;
            }
            let (nv, nd) = spline::eval_d(&seg_new, |k| ks.pts[k].vals[i][c]);
            let (ov, od) = match &seg_old {
                Some((k, seg)) if i < k.parts => spline::eval_d(seg, |j| k.pts[j].vals[i][c]),
                // the previous frame was linear: it ended on the logic pose
                _ => (lin[c], nd),
            };
            let dv = if c < 3 { wrap16(ov - nv) } else { ov - nv };
            *oc = (dv, od - nd);
        }
    }
    Some(out)
}

/// Does the polyline through the knots reproduce the logic pose at the logic time?
fn knots_consistent(k: &Knots, parts: &[PartState], mask: &[u16], g: f64) -> bool {
    let seg = spline::locate(&k.ts, g);
    for (i, p) in parts.iter().enumerate().take(k.parts) {
        let l = trace::chans(&p.cur);
        let m = mask.get(i).copied().unwrap_or(0);
        for c in 0..CH {
            if m & (1 << c) != 0 {
                continue;
            }
            let v = spline::eval_linear(&seg, |n| k.pts[n].vals[i][c]);
            // the logic's action time is quantised (1/65536 of the duration): allow a few
            // hundredths of a tick of timing difference on fast channels
            let slope = match seg {
                spline::Seg::In { s, h, .. } => ((k.pts[s + 1].vals[i][c] - k.pts[s].vals[i][c]) as f64 / h).abs() as f32,
                spline::Seg::Hold(_) => 0.0,
            };
            let tol = if c < 3 { 2.0 } else { 0.05 + 1e-4 * l[c].abs() } + slope * 0.03;
            if (v - l[c]).abs() > tol {
                return false;
            }
        }
    }
    true
}

fn lerp3(a: V3, b: V3, t: f32) -> V3 {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn lerp_ang3(a: V3, b: V3, t: f32) -> V3 {
    [a[0] + wrap16(b[0] - a[0]) * t, a[1] + wrap16(b[1] - a[1]) * t, a[2] + wrap16(b[2] - a[2]) * t]
}

/// May `s` be blended from `p` (same thing in the previous frame)?
fn blendable(p: &Snap, s: &Snap) -> bool {
    if p.serial != s.serial || p.scene != s.scene || p.rep_idx != s.rep_idx || p.held_by != s.held_by {
        return false;
    }
    if !Rc::ptr_eq(&p.skel, &s.skel) {
        let (a, b) = (&p.skel, &s.skel);
        if a.parts.len() != b.parts.len() || a.roots != b.roots || a.parts.iter().zip(b.parts.iter()).any(|(x, y)| x.cut != y.cut || x.parent != y.parent) {
            return false;
        }
    }
    if p.parts.len() != s.parts.len() {
        return false;
    }
    let mut abs_ref = false;
    for (x, y) in p.parts.iter().zip(s.parts.iter()) {
        if (x.cur.flags ^ y.cur.flags) & STRUCT_FLAGS != 0 {
            return false;
        }
        abs_ref |= y.cur.flags & FLAG_ABS_REF != 0;
    }
    !(abs_ref && (p.ref_m != s.ref_m || p.ref_pos != s.ref_pos))
}

/// Append a presented pose to the draw list like [`DrawList::push_actor`] does for an actor.
pub fn push_pose(list: &mut DrawList, skel: &Skeleton, parts: &[PP], pass: u8) -> u16 {
    let (part_skip, tri_skip) = match pass {
        0 => (0x1800u16, 6u16),
        1 => (0x1000, 4),
        _ => (0, 0),
    };
    let thing = list.things;
    list.things += 1;
    for i in skel.flat_order() {
        let Some(p) = parts.get(i) else { continue };
        if skel.parts.get(i).is_none_or(|d| d.cut) || p.cur.flags & (part_skip | 0x0400) != 0 {
            continue;
        }
        list.parts.push(DrawPart { thing, m: p.m, centre: p.centre, half: p.cur.v1, colour: p.cur.colour, flags: p.cur.flags });
    }
    for tri in skel.tris.iter().filter(|tr| tr.flags & tri_skip == 0) {
        let p = [0, 1, 2].map(|k| solve::point_world(skel, parts, tri.points[k]));
        list.tris.push(DrawTri { thing, p, flags: tri.flags, front: tri.front, back: tri.back });
    }
    thing
}

impl Game {
    /// Is SmoothAnimation or SplineInterpolation on?
    pub fn anim_active(&self) -> bool {
        self.enhance.smooth_animation > 0 || self.enhance.spline_interpolation > 0
    }

    /// Should the shell call [`Game::tick`] at display rate? True while SmoothAnimation is on
    /// (each call then draws a new interpolated frame); otherwise frames only change at the
    /// 18.2 Hz logic rate and calls in between draw nothing.
    pub fn wants_display_rate(&self) -> bool {
        self.enhance.smooth_animation > 0
    }

    /// Start of a GameFrame: install / refresh the knot recorders (or remove them when both
    /// settings went off). Presentation only.
    pub(crate) fn anim_begin_frame(&mut self) {
        if !self.anim_active() {
            if self.enh.anim.on {
                for t in self.things.iter_mut().flatten() {
                    t.actor.anim = None;
                }
                self.enh.anim = Presenter::default();
            }
            return;
        }
        let pr = &mut self.enh.anim;
        pr.on = true;
        let g = pr.clock;
        for t in self.things.iter_mut().flatten() {
            match t.actor.anim.as_deref_mut() {
                Some(tr) => tr.begin_frame(g),
                None => {
                    pr.serial += 1;
                    let mut tr = trace::AnimTrace::new(pr.serial, g);
                    // the pose now (a segment start only if no action is running)
                    tr.corner(g, &t.actor.parts, false);
                    t.actor.anim = Some(Box::new(tr));
                }
            }
        }
    }

    /// End of a GameFrame: advance the animation clock and snapshot the drawn things.
    pub(crate) fn anim_end_frame(&mut self) {
        if !self.enh.anim.on {
            return;
        }
        self.enh.anim.clock += self.dt as f64;
        self.anim_capture(false);
    }

    /// Snapshot the drawn things. `external` = not at the end of a GameFrame (a `render` from
    /// outside the tick loop): the newest state is shown without blending.
    pub(crate) fn anim_capture(&mut self, external: bool) {
        let order = self.draw_order();
        let spline = self.enhance.spline_interpolation > 0;
        let snap_all = external || self.dt == 0 || self.cuts != self.enh.anim.last_cuts || self.front.active();
        let old = std::mem::take(&mut self.enh.anim.cur);
        let mut new = Vec::with_capacity(order.len());
        let clock = self.enh.anim.clock;
        let mut st = self.enh.anim.stats;
        st.captures += 1;
        if snap_all {
            st.snapped_frames += 1;
        }
        for &i in &order {
            let static_ = self.draw_class(i) == Some(true);
            let Some(t) = self.things[i].as_ref() else { continue };
            let a = &t.actor;
            let (serial, jumped, g) = a.anim.as_deref().map_or((0, true, clock), |tr| (tr.serial, tr.jumped, tr.now_g));
            let held_pose = match t.held_by {
                Some((_, 1)) => (t.held_left.offset, t.held_left.rotate),
                _ => (t.held_right.offset, t.held_right.rotate),
            };
            let out_mask = limb_out_mask(&a.skel, &a.parts);
            let mut s = Snap {
                idx: i,
                serial,
                pos: a.pos,
                ang: a.ang,
                held_by: t.held_by.filter(|&(h, _)| h != i),
                held_m: a.held_m.map(|m| crate::actor::fm(&m)),
                held_pose,
                ref_m: a.run.ref_m,
                ref_pos: a.run.ref_pos,
                skel: a.skel.clone(),
                parts: a.parts.clone(),
                scene: t.scene,
                rep_idx: t.rep_idx,
                static_,
                snap: false,
                g,
                knots: None,
                out_mask,
                corr: None,
            };
            if spline && !static_ {
                s.knots = knots_of(a).filter(|k| knots_consistent(k, &s.parts, &s.out_mask, g));
                if s.knots.is_some() {
                    st.spline_things += 1;
                } else {
                    st.spline_fallbacks += 1;
                }
            }
            s.snap = jumped || static_ || old.iter().find(|p| p.idx == i).is_none_or(|p| !blendable(p, &s));
            if spline && !s.snap && !snap_all {
                if let Some(p) = old.iter().find(|p| p.idx == i) {
                    let g0 = self.enh.anim.g_cur;
                    s.corr = continuity(p, &s, g0, clock - g0);
                }
            }
            st.thing_frames += 1;
            if s.snap {
                st.snapped_things += 1;
            }
            new.push(s);
        }
        let pr = &mut self.enh.anim;
        pr.stats = st;
        pr.last_cuts = self.cuts;
        pr.snap_all = snap_all;
        if external {
            pr.prev = new.clone();
            pr.g_prev = clock;
        } else {
            pr.prev = old;
            pr.g_prev = pr.g_cur;
        }
        pr.g_cur = clock;
        pr.cur = new;
    }

    /// After `render` solved the logic poses: give the newest snaps the solved transforms
    /// (used for FIXED parts, which keep their last placement).
    pub(crate) fn anim_refresh_solved(&mut self) {
        let Game { enh, things, .. } = self;
        for s in enh.anim.cur.iter_mut() {
            if let Some(t) = things.get(s.idx).and_then(|t| t.as_ref()) {
                for (d, p) in s.parts.iter_mut().zip(t.actor.parts.iter()) {
                    d.pos = p.pos;
                    d.m = p.m;
                    d.centre = p.centre;
                }
            }
        }
    }

    /// α for the presented frame (1 = newest logic pose; see the module docs).
    pub fn anim_alpha(&self) -> f32 {
        if self.enhance.smooth_animation == 0 || self.front.active() || self.enh.anim.snap_all {
            1.0
        } else {
            self.clock.frame_phase() as f32
        }
    }

    /// Compute the presented poses at `alpha` into `self.enh.anim.poses` (draw order).
    pub fn anim_pose_at(&mut self, alpha: f32) {
        let spline = self.enhance.spline_interpolation > 0;
        let pr = &mut self.enh.anim;
        let alpha = alpha.clamp(0.0, 1.0);
        pr.alpha = alpha;
        let t_p = pr.g_prev + (pr.g_cur - pr.g_prev) * alpha as f64;
        let mut poses = std::mem::take(&mut pr.poses);
        poses.resize_with(pr.cur.len(), Pose::default);
        for (k, s) in pr.cur.iter().enumerate() {
            let p = if pr.snap_all || s.snap { None } else { pr.prev.iter().find(|p| p.idx == s.idx) };
            let out = &mut poses[k];
            out.idx = s.idx;
            out.parts.clear();
            out.parts.extend(s.parts.iter().map(|q| PP { cur: q.cur, pos: q.pos, m: q.m, centre: q.centre }));
            let (pos, ang) = match p {
                Some(p) => {
                    for (o, q) in out.parts.iter_mut().zip(p.parts.iter()) {
                        let c = &mut o.cur;
                        c.rotate = lerp_ang3(q.cur.rotate, c.rotate, alpha);
                        c.offset = lerp3(q.cur.offset, c.offset, alpha);
                        c.position = lerp3(q.cur.position, c.position, alpha);
                        c.v1 = lerp3(q.cur.v1, c.v1, alpha);
                        c.v2 = lerp3(q.cur.v2, c.v2, alpha);
                        if c.flags & FLAG_FIXED != 0 {
                            o.pos = lerp3(q.pos, o.pos, alpha);
                            o.centre = lerp3(q.centre, o.centre, alpha);
                        }
                    }
                    (lerp3(p.pos, s.pos, alpha), lerp_ang3(p.ang, s.ang, alpha))
                }
                None => (s.pos, s.ang),
            };
            if let Some(kn) = s.knots.as_ref().filter(|_| spline) {
                let t = if p.is_some() { t_p } else { s.g };
                if t >= kn.ts[0] {
                    let seg = spline::locate(&kn.ts, t);
                    // continuity term (only while blending inside the frame)
                    let span = pr.g_cur - pr.g_prev;
                    let corr = s.corr.as_ref().filter(|_| p.is_some() && span > 1e-9);
                    let u = ((t - pr.g_prev) / span.max(1e-9)).clamp(0.0, 1.0);
                    let (h00, h10) = (2.0 * u * u * u - 3.0 * u * u + 1.0, u * u * u - 2.0 * u * u + u);
                    for (i, o) in out.parts.iter_mut().enumerate().take(kn.parts) {
                        let mut c = trace::chans(&o.cur);
                        let m = s.out_mask.get(i).copied().unwrap_or(0);
                        for (ch, cv) in c.iter_mut().enumerate() {
                            if m & (1 << ch) == 0 {
                                *cv = spline::eval(&seg, |n| kn.pts[n].vals[i][ch]);
                                if let Some((dv, dd)) = corr.and_then(|k| k.get(i)).map(|k| k[ch]) {
                                    *cv += (h00 * dv as f64 + h10 * span * dd as f64) as f32;
                                }
                            }
                        }
                        trace::set_chans(&mut o.cur, &c);
                    }
                }
            }
            out.frame = Some(ThingFrame { pos, m: s.held_m.unwrap_or_else(|| rot_yxz(ang)), ref_m: s.ref_m, ref_pos: s.ref_pos });
            if s.held_by.is_none() {
                solve::solve(&s.skel, &mut out.parts, out.frame.as_ref().expect("set"));
            }
        }
        // held things follow the holder's presented hand (PlaceHeld in floating point)
        for k in 0..pr.cur.len() {
            let s = &pr.cur[k];
            let Some((h, part)) = s.held_by else { continue };
            let hand = pr.cur.iter().position(|x| x.idx == h).and_then(|hk| {
                let pi = *pr.cur[hk].skel.by_id.get(&part)?;
                poses[hk].parts.get(pi).map(|q| (q.m, q.centre))
            });
            let mut f = poses[k].frame.expect("set");
            if let Some((hm, hc)) = hand {
                let (off, rot) = s.held_pose;
                f.m = solve::rot_yxz_m(&hm, rot);
                f.pos = add(hc, xf(&f.m, off));
            }
            poses[k].frame = Some(f);
            solve::solve(&s.skel, &mut poses[k].parts, &f);
        }
        pr.poses = poses;
        pr.stats.presents += 1;
    }

    /// Fill `self.enh.list` with the presented poses at `alpha` (detail pass `pass`).
    pub(crate) fn anim_build_list(&mut self, alpha: f32, pass: u8) {
        self.anim_pose_at(alpha);
        let st = &mut self.enh;
        st.list.clear();
        for (s, p) in st.anim.cur.iter().zip(st.anim.poses.iter()) {
            push_pose(&mut st.list, &s.skel, &p.parts, pass);
        }
    }

    /// Draw the presented frame at `alpha`, with or without the spline, from the current
    /// snapshots (no game logic; for comparison tools — the spline needs knots, i.e. the
    /// snapshots must have been taken with SplineInterpolation on).
    pub fn present_variant(&mut self, alpha: f32, spline: bool) {
        let keep = self.enhance.spline_interpolation;
        self.enhance.spline_interpolation = spline as i32;
        let pass = if self.enhance.max_detail > 0 { 2 } else { self.options.detail.min(2) };
        self.anim_build_list(alpha, pass);
        self.enhance.spline_interpolation = keep;
        self.present_enhanced();
    }

    /// Draw a display-rate frame between logic frames: re-pose at the current α and redraw
    /// (no game logic). Falls back to a full `render` when the presentation state is stale.
    pub fn present_frame(&mut self) {
        let stale = self.enh.rendered != Some(self.enhance) || self.cuts != self.enh.anim.last_cuts || self.front.active();
        if stale || !self.anim_active() {
            self.render();
            return;
        }
        let pass = if self.enhance.max_detail > 0 { 2 } else { self.options.detail.min(2) };
        let a = self.anim_alpha();
        self.anim_build_list(a, pass);
        self.present_enhanced();
    }
}

#[cfg(test)]
mod tests;
