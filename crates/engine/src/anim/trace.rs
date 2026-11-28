//! Knot recorder (presentation only). While an animation setting is on, every actor carries an
//! [`AnimTrace`] that the action player ([`crate::actor::Actor::advance`]) fills with the
//! *corners* of the original's piecewise-linear trajectories: the full set of animated part
//! values at every key crossing, action start and loop rewind, stamped with the global animation
//! time at which the original reached them. Nothing here is read back by game logic.
use crate::actor::PartVals;
use crate::math::V3;
use std::collections::VecDeque;
use std::rc::Rc;

/// Animated channels per part: rotate xyz, offset xyz, position xyz, VECTOR1 xyz, VECTOR2 xyz.
pub const CH: usize = 15;
pub type Chan = [f32; CH];

/// Channel groups (first index of each xyz triple).
pub const C_ROT: usize = 0;
pub const C_OFF: usize = 3;
pub const C_POS: usize = 6;
pub const C_V1: usize = 9;
pub const C_V2: usize = 12;

pub fn chans(v: &PartVals) -> Chan {
    let mut c = [0.0; CH];
    let groups: [&V3; 5] = [&v.rotate, &v.offset, &v.position, &v.v1, &v.v2];
    for (g, x) in groups.iter().enumerate() {
        c[3 * g..3 * g + 3].copy_from_slice(&x[..]);
    }
    c
}

pub fn set_chans(v: &mut PartVals, c: &Chan) {
    let groups: [&mut V3; 5] = [&mut v.rotate, &mut v.offset, &mut v.position, &mut v.v1, &mut v.v2];
    for (g, x) in groups.into_iter().enumerate() {
        x.copy_from_slice(&c[3 * g..3 * g + 3]);
    }
}

/// Channel group of an action event type (`None` for every other event).
pub fn group_of(t: i16) -> Option<usize> {
    use ecstatica_formats::fant::ev;
    match t {
        ev::ROTATE => Some(C_ROT),
        ev::OFFSET => Some(C_OFF),
        ev::POSITION => Some(C_POS),
        ev::VECTOR1 => Some(C_V1),
        ev::VECTOR2 => Some(C_V2),
        _ => None,
    }
}

/// The animated values of every part at one instant (global animation time in game ticks).
#[derive(Clone, Debug)]
pub struct Corner {
    pub t: f64,
    pub vals: Vec<Chan>,
    /// Some channel jumped here for a reason the corner list cannot express (TWO_PART_LIMB):
    /// curves must not be fitted across it.
    pub brk: bool,
}

/// Per-actor recorder (see the module docs).
#[derive(Clone, Debug, Default)]
pub struct AnimTrace {
    /// Identity of this trace (a new actor gets a new trace → presentation snaps).
    pub serial: u64,
    /// Global animation time of the actor's current pose.
    pub now_g: f64,
    /// Recorded corners, oldest first (pruned to what presentation can still need).
    pub corners: VecDeque<Rc<Corner>>,
    /// A discontinuity happened this logic frame (SCRIPT_MOVE / SCRIPT_TURN jump).
    pub jumped: bool,
    /// The running key segment started during this logic frame.
    pub(crate) fresh: bool,
    /// The next corner is a break (see [`Corner::brk`]).
    pub(crate) pending_brk: bool,
    /// Mapping action time → global time for the running pass: `g = pass_g + (τ − pass_t)·scale`.
    pub(crate) pass_g: f64,
    pub(crate) pass_t: f64,
    pub(crate) scale: f64,
}

/// Corners kept at most (per actor).
const MAX_CORNERS: usize = 24;

impl AnimTrace {
    pub fn new(serial: u64, g: f64) -> AnimTrace {
        AnimTrace { serial, now_g: g, ..Default::default() }
    }

    /// Start of a logic frame at global time `g` (the pose is the one of the previous frame).
    pub fn begin_frame(&mut self, g: f64) {
        self.now_g = g;
        self.jumped = false;
        self.fresh = false;
        // keep the last two corners at or before `g` (segment start + one neighbour for the
        // tangent) and everything after
        while self.corners.len() >= 3 && self.corners[2].t <= g {
            self.corners.pop_front();
        }
    }

    /// Global time of action time `tau` in the running pass.
    pub(crate) fn time_of(&self, tau: f64) -> f64 {
        self.pass_g + (tau - self.pass_t) * self.scale
    }

    /// A new pass of an action starts at global time `g` with action time `t` (`scale` game
    /// ticks per action unit).
    pub(crate) fn set_pass(&mut self, g: f64, t: f64, scale: f64) {
        self.pass_g = g;
        self.pass_t = t;
        self.scale = scale;
    }

    /// Record the pose `parts` as a corner at global time `t`; `seg` = a key segment starts here.
    pub(crate) fn corner(&mut self, t: f64, parts: &[crate::actor::PartState], seg: bool) {
        let brk = std::mem::take(&mut self.pending_brk);
        let vals: Vec<Chan> = parts.iter().map(|p| chans(&p.cur)).collect();
        // corners are in time order; a corner at the same time as the last one with equal
        // values adds nothing
        if let Some(last) = self.corners.back() {
            if !brk && (last.t - t).abs() < 1e-9 && last.vals == vals {
                if seg {
                    self.fresh = true;
                }
                return;
            }
        }
        self.corners.push_back(Rc::new(Corner { t, vals, brk }));
        if self.corners.len() > MAX_CORNERS {
            self.corners.pop_front();
        }
        if seg {
            self.fresh = true;
        }
    }
}
