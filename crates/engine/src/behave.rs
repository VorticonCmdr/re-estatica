//! Per-frame thing update (GameFrame's thing loop, docs/re/07 rev 4 "Per-frame scene update")
//! and Behaviour 0x1bb1a with every behaviour mode, targeting, decision timer, wander / avoid
//! probes, fight slots, the player's keypad table and slot starting (docs/re/09-ai-combat.md).
//! Also the effects of action / scene keys (root motion through MoveThing, INTERACT cues,
//! repertoire changes); the INTERACT handlers themselves are in `combat.rs`.
use crate::actor::{Cue, Effects};
use crate::game::{load_action, slot, Game};
use crate::key;
use crate::math::*;
use crate::thing::{mode, tflag};
use crate::world::{self, Ground, Mover};

/// Distance thresholds of the decision rules (docs/re/09).
pub mod dist {
    pub const FIGHT: i32 = 900;
    pub const FIGHT_CHASE: i32 = 700;
    pub const APPROACH_IDLE: i32 = 4000;
    pub const APPROACH: i32 = 8000;
    pub const EVADE: i32 = 2000;
    pub const EVADE_END: i32 = 1800;
    /// Aggression (+0xe4) above which a thing attacks / approaches.
    pub const AGGRESSIVE: i32 = 0x3000;
    /// |dy| above which the target is on another level (ignored).
    pub const LEVEL: i32 = 0x300;
    /// "no target" distance.
    pub const NONE: i32 = 0x7fff;
}

/// The original's keypad / space flags (0xb8690…0xb8699) from the shell's key bits.
/// Arrows = keypad 8/2/4/6, ACTION1 = space and the explicit keypad bits
/// `key::KP7/KP9/KP5/KP1/KP3`. Optional chords for shells without a numeric keypad (engine
/// convenience, not in the original, off by default — [`Game::set_key_chords`]): space + left =
/// KP7 (hit left), space + right = KP9 (hit right swing), space + down = KP5 (dodge), ACTION2 /
/// ACTION3 = KP1 / KP3.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keypad {
    /// `k[n]` = keypad n held (index 0 unused).
    pub k: [bool; 10],
    pub space: bool,
}

impl Keypad {
    /// The keypad without chords (the default).
    pub fn from_keys(keys: u32) -> Keypad {
        Keypad::from_keys_chords(keys, false)
    }

    /// The keypad, with the chord fallbacks when `chords` is set.
    pub fn from_keys_chords(keys: u32, chords: bool) -> Keypad {
        let has = |b: u32| keys & b != 0;
        let space = has(key::ACTION1);
        let chord_l = chords && space && has(key::LEFT);
        let chord_r = chords && space && has(key::RIGHT);
        let chord_d = chords && space && has(key::DOWN);
        let mut k = [false; 10];
        k[8] = has(key::UP);
        k[2] = has(key::DOWN) && !chord_d;
        k[4] = has(key::LEFT) && !chord_l;
        k[6] = has(key::RIGHT) && !chord_r;
        k[7] = has(key::KP7) || chord_l;
        k[9] = has(key::KP9) || chord_r;
        k[5] = has(key::KP5) || chord_d;
        k[1] = has(key::KP1) || (chords && has(key::ACTION2));
        k[3] = has(key::KP3) || (chords && has(key::ACTION3));
        Keypad { k, space }
    }

    /// AnyKeyPressed: any keypad key or space.
    pub fn any(&self) -> bool {
        self.space || self.k.iter().any(|&b| b)
    }
}

/// Camera-relative movement (enhancement `ModernMovement`, off by default — not in the original).
///
/// The arrows (keypad 8/2/4/6) name *screen* directions in the current view. The held
/// combination is mapped once to a world x/z direction (through the projection's Jacobian at
/// the hero's feet, so the hero's screen position moves the way the key points) and that mapping
/// is kept while the same combination stays held — also across view cuts, so the hero does not
/// reverse when the fixed camera changes. Releasing or changing the keys maps afresh with the
/// view of that moment. The hero reaches the direction only through the repertoire's own turn
/// and walk slots (root motion through MoveThing, collision, walk / run / sneak sets unchanged).
pub mod modern {
    /// Start walking once the hero faces the target within this angle (≈ 8.4°).
    pub const WALK_ALIGN: f32 = 0x600 as f32;
    /// Keep walking while within this angle (≈ 33.8°) — hysteresis so small re-mappings do not
    /// interrupt the walk cycle.
    pub const WALK_KEEP: f32 = 0x1800 as f32;
    /// Keep the current turn direction while the target is roughly behind (|Δ| > ≈ 157°), so the
    /// wobble of a turn's ROTATE_THING keys cannot flip between left and right turns.
    pub const TURN_KEEP: f32 = 0x7000 as f32;
    /// ROTATE_THING root rotation of the hero's turn slots is scaled by up to this factor in
    /// this mode (the original walk turn needs ≈ 1.5 s for 169°, the sneak turn 3.3 s for 112°),
    /// and never past the target: the applied rotation is `sign(d)·min(|d|·k, |remaining|)`
    /// for the animation's own step `d`, so the turn stays animation-driven and bounded.
    pub const TURN_SCALE: f32 = 2.0;
}

/// Latched mapping of the held screen direction (see [`modern`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Modern {
    /// Direction keys (`key::UP | DOWN | LEFT | RIGHT`) the mapping was made for; 0 = none.
    pub keys: u32,
    /// Unit world x/z direction the held keys mean.
    pub dir: [f32; 2],
    /// Yaw of `dir` (16-bit units, behaviour convention: forward = (sin yaw, cos yaw)).
    pub target: f32,
    /// Camera the mapping was taken from.
    pub cam: usize,
    /// Game tick of the last GameFrame that used the mapping (stale mappings are redone).
    pub used: u64,
}

/// World x/z unit direction in which a point at `at` moves on screen along `(sx, sy)` (pixels,
/// y down): the inverse of the projection's Jacobian in the map plane. Falls back to the camera
/// yaw (forward = `View::forward_xz`, right = camera x axis) when `at` is not in front.
pub fn screen_dir_to_world(view: &crate::camera::View, at: V3, sx: f32, sy: f32) -> [f32; 2] {
    const L: f32 = 64.0;
    let p = (view.project(at), view.project(add(at, [L, 0.0, 0.0])), view.project(add(at, [0.0, 0.0, L])));
    let norm = |w: [f32; 2]| {
        let l = (w[0] * w[0] + w[1] * w[1]).sqrt();
        (l > 1e-6).then(|| [w[0] / l, w[1] / l])
    };
    if let (Some(p0), Some(px), Some(pz)) = p {
        let (a, b) = (px[0] - p0[0], pz[0] - p0[0]);
        let (c, d) = (px[1] - p0[1], pz[1] - p0[1]);
        let det = a * d - b * c;
        if det.abs() > 1e-3 {
            if let Some(w) = norm([(d * sx - b * sy) / det, (a * sy - c * sx) / det]) {
                return w;
            }
        }
    }
    let f = view.forward_xz();
    let r = view.dir_to_world([1.0, 0.0, 0.0]);
    norm([sx * r[0] - sy * f[0], sx * r[2] - sy * f[1]]).unwrap_or(f)
}

/// Target as seen by Behaviour step 3: octagonal distance and turn (docs/re/09).
#[derive(Clone, Copy, Debug)]
struct Seen {
    /// Target exists (hero, not dying/dead, not hidden).
    target: bool,
    target_hp: i32,
    dist: i32,
    /// (int16)(T.yaw − angle to target): > 0 → turn left (slot 3, yaw decreases).
    dturn: i32,
}

/// Watcom `rand()` 0x36a37: `state = state·0x41c64e6d + 0x3039`, result `(state >> 16) & 0x7fff`.
pub fn watcom_rand(state: &mut u32) -> u32 {
    *state = state.wrapping_mul(0x41c6_4e6d).wrapping_add(0x3039);
    (*state >> 16) & 0x7fff
}

impl Game {
    /// Watcom `rand()` 0x36a37 exactly (docs/re/09 rev 6): `state = state·0x41c64e6d + 0x3039`,
    /// result `(state >> 16) & 0x7fff`; the state starts at 1 when the program starts and is
    /// never reseeded (not by NewGame, not by Load). The game always uses `r16 = (u16)(rand()·2)`.
    pub(crate) fn rand16(&mut self) -> u32 {
        (watcom_rand(&mut self.rng) << 1) & 0xffff
    }

    /// `rand(n)` of docs/re/09: `(r16·n) >> 16`, 0 ≤ result < n.
    pub(crate) fn rand_n(&mut self, n: i32) -> i32 {
        ((self.rand16() as i64 * n.max(0) as i64) >> 16) as i32
    }

    /// GameFrame's thing loop: things running a scene script advance it; every other thing in
    /// the world runs Behaviour (which also advances its action). World-list order.
    pub(crate) fn update_things(&mut self, keys: u32) {
        let mut updated = 0;
        for i in self.world_order() {
            if self.things.get(i).and_then(|t| t.as_ref()).is_none_or(|t| !t.in_world()) {
                continue;
            }
            if self.aborted {
                break;
            }
            updated += 1;
            if self.things[i].as_ref().is_some_and(|t| t.in_scene()) {
                self.advance_script(i);
            } else {
                self.behaviour(i, keys);
            }
        }
        self.perf.things_updated = updated;
    }

    /// AdvanceScript (flag-2 action) for a thing in a scene. A script that finished on the
    /// previous frame hands the thing back to its behaviour now and may complete the scene (its
    /// end code runs here, inside the thing loop, docs/re/07 rev 4/5).
    fn advance_script(&mut self, i: usize) {
        if let Some(s) = self.things[i].as_ref().filter(|t| t.actor.run.finished).and_then(|t| t.scene) {
            self.leave_scene(i, s, true);
            return;
        }
        let Some(mut th) = self.things[i].take() else {
            return;
        };
        let mut fx = Effects::default();
        let dt = self.dt;
        {
            let Game { assets, actions, .. } = self;
            let mut look = |a: i32| load_action(assets, actions, a);
            th.actor.advance(dt, &mut look, &mut fx);
        }
        // the thing runs an action: not static
        th.flags &= !tflag::BACKGROUND;
        self.things[i] = Some(th);
        self.apply_effects(i, fx);
    }

    /// Target, distance and turn (Behaviour step 3).
    fn seen(&mut self, i: usize) -> Seen {
        let none = Seen { target: false, target_hp: 0, dist: dist::NONE, dturn: 0 };
        let hero = self.hero_idx;
        if i == hero {
            // the player is in control: no target; mode 4 unless dying / hit / dead
            if let Some(t) = self.things[i].as_mut() {
                if !matches!(t.mode, mode::DYING | mode::GOT_HIT | mode::HIT_REACTION | mode::DEAD) {
                    t.mode = mode::PLAYER;
                }
            }
            return none;
        }
        let (Some(t), Some(h)) = (
            self.things[i].as_ref(),
            self.things.get(hero).and_then(|h| h.as_ref()),
        ) else {
            return none;
        };
        if matches!(h.mode, mode::DYING | mode::DEAD) || h.flags & tflag::UNTARGETABLE != 0 {
            return none;
        }
        let d = sub(h.actor.pos, t.actor.pos);
        let (dx, dy, dz) = (d[0] as i32, d[1] as i32, d[2] as i32);
        let ang = atan2_16(dx as f32, dz as f32);
        let (ax, az) = (dx.abs(), dz.abs());
        let mut dist = ax.max(az) + ax.min(az) / 2;
        let mut dturn = wrap16(t.actor.ang[1] - ang) as i32;
        if dy.abs() > dist::LEVEL {
            dist = dist::NONE;
            dturn = 0;
        }
        Seen { target: true, target_hp: h.hp, dist, dturn }
    }

    /// Behaviour(T, dt) 0x1bb1a for a thing that is not running a scene script (docs/re/09, with
    /// the rev-6 correction: the mode transition *and* the per-mode slot rule run only on decision
    /// frames; otherwise the current slot is requested again).
    fn behaviour(&mut self, i: usize, keys: u32) {
        let hero = self.hero_idx;
        let dt = self.dt as i32;
        let Some(t) = self.things[i].as_mut() else {
            return;
        };
        // MakeHidden's flag is cleared every frame (section codes set it again)
        t.flags &= !tflag::UNTARGETABLE;
        // 1. repertoire cache
        self.sync_rep(i);
        // 2. forced action (+0x120)
        self.start_pending_action(i);
        // 3. target
        let seen = self.seen(i);
        if seen.target && seen.dist < dist::APPROACH {
            if let Some(t) = self.things[i].as_ref().filter(|t| t.rep_idx >= 0) {
                let name = t.name.clone();
                *self.encountered.entry(name).or_default() += 1;
            }
        }
        // 4. timers
        let Some(t) = self.things[i].as_mut() else {
            return;
        };
        t.bump = (t.bump - dt).max(0);
        let m = t.mode;
        let chasing_bumped = matches!(m, mode::APPROACH | mode::CHASE) && t.bump != 0;
        if i != hero && !matches!(m, mode::DYING | mode::GOT_HIT | mode::HIT_REACTION | mode::DEAD) && !chasing_bumped {
            if t.decide >= 0 {
                t.decide -= dt;
            }
        } else {
            t.decide = -1;
        }
        if m != mode::WANDER && !chasing_bumped {
            t.wander_turn = 0;
        }
        // 5./6. decision frame: decision timer = rand(20), mode transition, per-mode slot rule;
        // otherwise the current slot (a finished turn / attack / idle is replayed)
        let s = if t.decide < 0 {
            let r = self.rand_n(20);
            if let Some(t) = self.things[i].as_mut() {
                t.decide = r;
            }
            self.decide_mode(i, &seen);
            self.mode_slot(i, &seen, keys)
        } else {
            t.actor.slot
        };
        // 7. start it and advance the action
        self.run_slot(i, s);
    }

    /// Keep the cached repertoire table in step with the repertoire index (+0x118 / +0x11c).
    pub(crate) fn sync_rep(&mut self, i: usize) {
        let Some(r) = self.things[i].as_ref().map(|t| t.rep_idx) else {
            return;
        };
        let stale = match self.reps.get(&r) {
            Some(tab) => self.things[i].as_ref().is_some_and(|t| !std::rc::Rc::ptr_eq(&t.rep, tab)),
            None => true,
        };
        if stale {
            let tab = self.rep_table(r);
            if let Some(t) = self.things[i].as_mut() {
                t.rep = tab;
            }
        }
    }

    /// Behaviour step 2 (0x1bbc2, docs/re/04 rev 6): a pending ForceAction (+0x120) starts unless
    /// the thing is in mode 5/11, has hp ≤ 0 or a must-finish action (ai flag 0x40) is still
    /// running; otherwise it stays pending and is retried every frame. Started with ai flags
    /// `(flags & ~1) | 0x40`.
    fn start_pending_action(&mut self, i: usize) {
        let Some(t) = self.things[i].as_ref() else {
            return;
        };
        let Some(a) = t.pending_action else {
            return;
        };
        if matches!(t.mode, mode::DYING | mode::DEAD) || t.hp <= 0 {
            return;
        }
        let busy = t.actor.run.action.is_some() && t.forced && t.flags & tflag::INTERRUPTIBLE == 0;
        if busy {
            return;
        }
        let act = self.action(a);
        let Some(t) = self.things[i].as_mut() else {
            return;
        };
        t.pending_action = None;
        if let Some(act) = act {
            let has_events = act.keys.first().is_some_and(|k| !k.events.is_empty());
            t.actor.start_action_forced(act);
            t.forced = true;
            if has_events {
                t.pose_source = (a + 1) as u16;
            }
        }
        if !matches!(t.mode, mode::GOT_HIT | mode::HIT_REACTION) {
            t.flags &= !tflag::CANT_BE_HIT;
        }
        t.actor.slot = -1;
        t.flags &= !tflag::INTERRUPTIBLE;
    }

    fn aggressive_target(&self, i: usize, s: &Seen) -> bool {
        s.target
            && s.target_hp >= 0
            && self.things[i].as_ref().is_some_and(|t| t.aggression > dist::AGGRESSIVE)
    }

    /// `e2 −= dt` (only while ≥ 0) inside the decision branch; true when it ran out.
    fn mode_timer_expired(&mut self, i: usize) -> bool {
        let dt = self.dt as i32;
        self.things[i].as_mut().is_some_and(|t| {
            if t.timer >= 0 {
                t.timer -= dt;
            }
            t.timer < 0
        })
    }

    /// → mode 0 with e2 = rand(600) + 60 (the hero: rand(60) + 60), 0x1c104 / 0x1c127.
    fn enter_idle(&mut self, i: usize) {
        let e2 = if i == self.hero_idx { self.rand_n(60) + 60 } else { self.rand_n(600) + 60 };
        if let Some(t) = self.things[i].as_mut() {
            t.mode = mode::IDLE;
            t.timer = e2;
        }
    }

    /// Mode transitions ("decision" column of the mode table, docs/re/09 rev 4/6).
    fn decide_mode(&mut self, i: usize, s: &Seen) {
        let hero = self.hero_idx;
        let aggressive = self.aggressive_target(i, s);
        let alive_target = s.target && s.target_hp >= 0;
        let Some(m) = self.things[i].as_ref().map(|t| t.mode) else {
            return;
        };
        let d = s.dist;
        let set = |g: &mut Game, m: i32| {
            if let Some(t) = g.things[i].as_mut() {
                t.mode = m;
            }
        };
        match m {
            mode::IDLE | mode::TURN_LEFT | mode::TURN_RIGHT => {
                if aggressive && d < dist::FIGHT {
                    set(self, mode::FIGHT);
                } else if aggressive && d < dist::APPROACH_IDLE {
                    set(self, mode::APPROACH);
                } else if self.mode_timer_expired(i) {
                    // idle period over → wander for rand(1200) + 60 (0x1c05b)
                    let e2 = self.rand_n(1200) + 60;
                    if let Some(t) = self.things[i].as_mut() {
                        t.mode = mode::WANDER;
                        t.timer = e2;
                    }
                }
            }
            mode::APPROACH | mode::FIGHT => {
                // 0x1c137: no aggression test
                if alive_target {
                    set(self, if d < dist::FIGHT { mode::FIGHT } else if d < dist::APPROACH { mode::CHASE } else { mode::WANDER });
                } else {
                    self.enter_idle(i);
                }
            }
            mode::CHASE => {
                // 0x1c173. PROVISIONAL: without a live target treated like mode 1 (→ 0)
                if alive_target {
                    set(self, if d < dist::FIGHT_CHASE { mode::FIGHT } else if d < dist::APPROACH { mode::CHASE } else { mode::WANDER });
                } else {
                    self.enter_idle(i);
                }
            }
            mode::EVADE => {
                // 0x1c19a, one chain: aggressive → 7 / 1 (done); otherwise (or 2000 ≤ dist)
                // dist > 1800 → 3
                let mut changed = false;
                if aggressive {
                    if d < dist::FIGHT {
                        set(self, mode::FIGHT);
                        changed = true;
                    } else if d < dist::EVADE {
                        set(self, mode::APPROACH);
                        changed = true;
                    }
                }
                if !changed && d > dist::EVADE_END {
                    set(self, mode::WANDER);
                }
            }
            mode::WANDER => {
                if aggressive && d < dist::FIGHT {
                    set(self, mode::FIGHT);
                } else if aggressive && d < dist::APPROACH {
                    set(self, mode::APPROACH);
                } else if d < dist::FIGHT {
                    // non-aggressive things evade
                    set(self, mode::EVADE);
                } else if self.mode_timer_expired(i) {
                    self.enter_idle(i);
                }
            }
            mode::PLAYER => {
                if i != hero {
                    set(self, mode::WANDER);
                }
            }
            mode::DYING => {
                let done = self.things[i].as_ref().is_some_and(|t| t.flags & tflag::INTERRUPTIBLE != 0);
                if done {
                    self.make_dead(i);
                }
            }
            mode::DORMANT => {
                if self.things[i].as_ref().is_some_and(|t| t.flags & tflag::DRAWN != 0) {
                    set(self, mode::WANDER);
                }
            }
            mode::GOT_HIT => {
                if let Some(t) = self.things[i].as_mut() {
                    t.aggression = 0x7fff;
                }
            }
            mode::HIT_REACTION => {
                if let Some(t) = self.things[i].as_mut() {
                    if t.flags & tflag::INTERRUPTIBLE != 0 {
                        t.mode = mode::IDLE;
                        t.timer = -1;
                    }
                }
            }
            mode::DEAD => {
                if i == hero {
                    let dt = self.dt as i32;
                    if let Some(t) = self.things[i].as_mut() {
                        t.timer = (t.timer - dt).max(0);
                    }
                }
            }
            _ => {
                // the original stops with "unknown behaviour mode"; here: idle
                set(self, mode::IDLE);
            }
        }
    }

    /// The per-mode slot rule (decision frames only; −1 = no slot request).
    fn mode_slot(&mut self, i: usize, s: &Seen, keys: u32) -> i32 {
        let hero = self.hero_idx;
        let Some(t) = self.things[i].as_ref() else {
            return -1;
        };
        match t.mode {
            mode::IDLE | mode::DORMANT => slot::IDLE,
            mode::APPROACH | mode::CHASE => {
                if t.bump != 0 {
                    self.wander_probe(i, true)
                } else if s.dturn.abs() < 0x1000 {
                    slot::FORWARD
                } else if s.dturn > 0 {
                    slot::TURN_LEFT
                } else {
                    slot::TURN_RIGHT
                }
            }
            mode::EVADE => {
                if s.dturn.abs() > 0x6000 {
                    slot::FORWARD
                } else if s.dturn < 0 {
                    slot::TURN_LEFT
                } else {
                    slot::TURN_RIGHT
                }
            }
            mode::WANDER => {
                if i == hero || t.flags & 0x4002 != 0 {
                    self.wander_probe(i, false)
                } else {
                    slot::IDLE
                }
            }
            mode::PLAYER if i == hero => self.player_slot(i, keys),
            mode::PLAYER => slot::IDLE,
            mode::FIGHT => self.fight_slot(i, s),
            mode::GOT_HIT => {
                // 0x1c5df / 0x1c606: r16 <= 0xaaaa → 35 / 32, else 34 / 31
                let r = self.rand16();
                let alive = self.things[i].as_ref().is_some_and(|t| t.hp >= 0);
                let low = r <= 0xaaaa;
                if let Some(t) = self.things[i].as_mut() {
                    if alive {
                        t.mode = mode::HIT_REACTION;
                    } else {
                        t.mode = mode::DYING;
                        t.dead_bit = true;
                    }
                }
                self.stats.hits_reacted += 1;
                match (alive, low) {
                    (true, true) => slot::GET_HIT_BACK,
                    (true, false) => slot::GET_HIT_BELLY,
                    (false, true) => slot::DEATH_BACK,
                    (false, false) => slot::DEATH_BELLY,
                }
            }
            mode::TURN_LEFT => slot::TURN_LEFT,
            mode::TURN_RIGHT => slot::TURN_RIGHT,
            // 5 dying / 9 reaction: keep the current slot; 11 dead: none
            mode::DYING | mode::HIT_REACTION => t.actor.slot,
            _ => -1,
        }
    }

    /// Fight (mode 7) slot rule.
    fn fight_slot(&mut self, i: usize, s: &Seen) -> i32 {
        let hero = self.hero_idx;
        if s.dturn.abs() >= 0x800 {
            return if s.dturn > 0 { slot::TURN_LEFT } else { slot::TURN_RIGHT };
        }
        let Some(t) = self.things[i].as_ref() else {
            return -1;
        };
        let cur = t.actor.slot;
        if i != hero && cur >= 9 && cur != slot::IDLE && t.flags & tflag::INTERRUPTIBLE == 0 {
            return cur; // attack still playing
        }
        let attacks = if i == hero { [0, 4, 2] } else { [9, 10, 11] };
        let r = self.rand16();
        let mut sl = if s.dist < dist::FIGHT_CHASE {
            if r > 0xc000 {
                attacks[0]
            } else if r > 0x8000 {
                attacks[1]
            } else if r > 0x4000 {
                attacks[2]
            } else {
                slot::IDLE
            }
        } else if r > 0xc000 {
            if let Some(t) = self.things[i].as_mut() {
                t.mode = mode::CHASE;
            }
            slot::FORWARD
        } else if r > 0x9000 {
            attacks[0]
        } else if r > 0x6000 {
            attacks[1]
        } else if r > 0x3000 {
            attacks[2]
        } else {
            slot::IDLE
        };
        if (9..=11).contains(&sl) && self.things[i].as_ref().is_some_and(|t| t.rep_action(sl) < 0) {
            // creatures without attack actions use the right-hand slots
            sl = slot::RIGHT_HAND + self.pickup_candidate(i, 0);
        }
        if (9..=11).contains(&sl) || (i == hero && matches!(sl, 0 | 2 | 4)) {
            self.stats.npc_attacks += 1;
        }
        sl
    }

    /// Player (mode 4) keyboard → slot (0x1c4d0), first match wins.
    fn player_slot(&mut self, i: usize, keys: u32) -> i32 {
        let kp = Keypad::from_keys_chords(keys, self.chords);
        let k = kp.k;
        let (cur, running) = self.things[i]
            .as_ref()
            .map_or((-1, false), |t| (t.actor.slot, t.flags & tflag::INTERRUPTIBLE == 0));
        // ModernMovement: the arrows are screen directions (not while SPACE holds the fight
        // stance, where they keep turning the hero as in the original); attacks / dodge first,
        // then the direction, then the hand actions
        if self.enhance.modern_movement != 0 && !kp.space {
            if k[7] {
                return 0;
            }
            if k[9] {
                return 2;
            }
            if k[5] {
                return 4;
            }
            if let Some(s) = self.modern_slot(i, &kp) {
                return s;
            }
            return if k[1] {
                if (slot::LEFT_HAND..slot::LEFT_HAND + 5).contains(&cur) && running {
                    cur
                } else {
                    slot::LEFT_HAND + self.pickup_candidate(i, 1)
                }
            } else if k[3] {
                if (slot::RIGHT_HAND..slot::RIGHT_HAND + 5).contains(&cur) && running {
                    cur
                } else {
                    slot::RIGHT_HAND + self.pickup_candidate(i, 0)
                }
            } else {
                slot::IDLE
            };
        }
        if (k[4] || k[6]) && k[8] {
            slot::FORWARD
        } else if k[7] {
            0
        } else if k[8] {
            slot::FORWARD
        } else if k[9] {
            2
        } else if k[4] {
            slot::TURN_LEFT
        } else if k[5] {
            4
        } else if k[6] {
            slot::TURN_RIGHT
        } else if k[1] {
            if (slot::LEFT_HAND..slot::LEFT_HAND + 5).contains(&cur) && running {
                cur
            } else {
                slot::LEFT_HAND + self.pickup_candidate(i, 1)
            }
        } else if k[2] {
            slot::BACK
        } else if k[3] {
            if (slot::RIGHT_HAND..slot::RIGHT_HAND + 5).contains(&cur) && running {
                cur
            } else {
                slot::RIGHT_HAND + self.pickup_candidate(i, 0)
            }
        } else {
            slot::IDLE
        }
    }

    /// ModernMovement slot for the held arrows (`None` = no direction held): turn towards the
    /// latched world direction with the turn slots, walk (slot 1 of the current walk / run /
    /// sneak repertoire) once facing it.
    fn modern_slot(&mut self, i: usize, kp: &Keypad) -> Option<i32> {
        let k = kp.k;
        let sx = k[6] as i32 - k[4] as i32;
        let sy = k[2] as i32 - k[8] as i32;
        if sx == 0 && sy == 0 {
            self.modern = Modern::default();
            return None;
        }
        let bits = [(k[8], key::UP), (k[2], key::DOWN), (k[4], key::LEFT), (k[6], key::RIGHT)]
            .iter()
            .filter(|b| b.0)
            .fold(0, |a, b| a | b.1);
        let now = self.clock.ticks;
        let (pos, yaw, cur) = self.things[i].as_ref().map(|t| (t.actor.pos, t.actor.ang[1], t.actor.slot))?;
        // a mapping is kept while the same keys stay held (also across a cut); it is redone when
        // they change or after frames without player control
        let stale = self.modern.keys != bits || now.saturating_sub(self.modern.used) > 2 * crate::game::FRAME_DT as u64;
        if stale {
            let dir = screen_dir_to_world(&self.view, pos, sx as f32, sy as f32);
            self.modern = Modern { keys: bits, dir, target: atan2_16(dir[0], dir[1]), cam: self.cam, used: now };
        }
        self.modern.used = now;
        let d = wrap16(yaw - self.modern.target);
        let turning = cur == slot::TURN_LEFT || cur == slot::TURN_RIGHT;
        Some(if d.abs() < modern::WALK_ALIGN || (cur == slot::FORWARD && d.abs() < modern::WALK_KEEP) {
            slot::FORWARD
        } else if turning && d.abs() > modern::TURN_KEEP {
            cur
        } else if d > 0.0 {
            slot::TURN_LEFT
        } else {
            slot::TURN_RIGHT
        })
    }

    /// ModernMovement: the hero's turn-slot rotation of this frame (`yaw0` → current yaw, the
    /// animation's own ROTATE_THING step) scaled by up to [`modern::TURN_SCALE`] and clamped at
    /// the latched target, see [`modern`].
    fn modern_turn_scale(&mut self, i: usize, yaw0: f32) {
        if self.enhance.modern_movement == 0 || i != self.hero_idx || self.modern.keys == 0 {
            return;
        }
        let target = self.modern.target;
        let Some(t) = self.things[i].as_mut() else {
            return;
        };
        if !matches!(t.actor.slot, slot::TURN_LEFT | slot::TURN_RIGHT) || t.mode != mode::PLAYER || t.in_scene() {
            return;
        }
        let d = t.actor.ang[1] - yaw0;
        let r = wrap16(target - yaw0);
        if d != 0.0 && (d > 0.0) == (r > 0.0) {
            t.actor.ang[1] = yaw0 + d.signum() * (d.abs() * modern::TURN_SCALE).min(r.abs());
        }
    }

    /// Wander 0x1c946 (`half` = Avoid 0x1cc32: same probes at half the distance). Each probe is
    /// FloorYForThing(p, T): a probe in a section whose code blocks the thing sets "bumped" to 150.
    fn wander_probe(&mut self, i: usize, half: bool) -> i32 {
        let Some(t) = self.things[i].as_ref() else {
            return -1;
        };
        let r = t.radius;
        let (sy, cy) = sin_cos16f(t.actor.ang[1]);
        let k = if half { 0.5 } else { 1.0 };
        let (s, c) = ((sy * r * k).trunc(), (cy * r * k).trunc());
        let pos = t.actor.pos;
        let turning = t.wander_turn;
        let p0 = (pos[0] + 2.0 * s, pos[2] + 2.0 * c);
        let (p1, p2) = if turning == 0 {
            ((p0.0 - c, p0.1 + s), (p0.0 + c, p0.1 - s))
        } else {
            let (c4, s4) = ((c / 4.0).trunc(), (s / 4.0).trunc());
            ((p0.0 - c - c4, p0.1 + s + s4), (p0.0 + c + c4, p0.1 - s - s4))
        };
        let mover = Mover { thing: i, is_hero: i == self.hero_idx, flag2: t.flags & tflag::FLAG2 != 0 };
        let g = Ground { w: self.assets.world(), heights: &self.heights, blocks: &self.code_blocks };
        let mut code_hit = false;
        let mut blocked = |p: (f32, f32)| {
            let (fy, code) = g.floor_y_for(p.0, pos[1], p.1, Some(&mover));
            code_hit |= code;
            (fy - pos[1]).abs() > world::MAX_STEP
        };
        let mask = blocked(p0) as u32 | (blocked(p1) as u32) << 1 | (blocked(p2) as u32) << 2;
        if code_hit {
            if let Some(t) = self.things[i].as_mut() {
                t.bump = 150;
            }
        }
        if turning == 0 {
            match mask {
                0 | 6 => slot::FORWARD,
                1 | 7 => {
                    let r = self.rand16() as u16 as i16 as i32;
                    if let Some(t) = self.things[i].as_mut() {
                        t.wander_turn = r;
                    }
                    slot::IDLE
                }
                2 | 3 => {
                    if let Some(t) = self.things[i].as_mut() {
                        t.wander_turn = 1;
                    }
                    slot::TURN_RIGHT
                }
                _ => {
                    if let Some(t) = self.things[i].as_mut() {
                        t.wander_turn = -1;
                    }
                    slot::TURN_LEFT
                }
            }
        } else if mask == 0 {
            if let Some(t) = self.things[i].as_mut() {
                t.wander_turn = 0;
            }
            slot::FORWARD
        } else if turning > 0 {
            slot::TURN_RIGHT
        } else {
            slot::TURN_LEFT
        }
    }

    /// Starting a slot (0x1c657…0x1c865), then Advance by dt and the "action finished"
    /// bookkeeping (thing flag 0x40, ai = 0 at the end of a non-looping action; static 0x0400).
    fn run_slot(&mut self, i: usize, req: i32) {
        if req >= 0 {
            self.start_slot(i, req);
        }
        let Some(mut th) = self.things[i].take() else {
            return;
        };
        th.flags &= !(tflag::INTERRUPTIBLE | tflag::STUCK);
        let yaw0 = th.actor.ang[1];
        let mut fx = Effects::default();
        let dt = self.dt;
        {
            let Game { assets, actions, .. } = self;
            let mut look = |a: i32| load_action(assets, actions, a);
            th.actor.advance(dt, &mut look, &mut fx);
        }
        if std::mem::take(&mut th.actor.run.chained) {
            // the follow-on runs with its own flags: no must-finish bit any more
            th.forced = false;
        }
        if th.actor.run.action.is_none() {
            th.flags |= tflag::INTERRUPTIBLE | tflag::BACKGROUND;
        } else {
            th.flags &= !tflag::BACKGROUND;
            if th.actor.run.finished {
                th.flags |= tflag::INTERRUPTIBLE;
                th.actor.run.action = None;
                th.forced = false;
            }
        }
        self.things[i] = Some(th);
        self.modern_turn_scale(i, yaw0);
        self.apply_effects(i, fx);
    }

    /// Start repertoire slot `s` if the running action may be replaced (canSwitch); T.slot = s.
    pub(crate) fn start_slot(&mut self, i: usize, req: i32) {
        let Some(t) = self.things[i].as_ref() else {
            return;
        };
        let mut s = req;
        if s != slot::IDLE && t.rep_action(s) < 0 {
            s = slot::IDLE;
        }
        let can_switch = t.flags & tflag::INTERRUPTIBLE != 0
            || (s != t.actor.slot && (t.actor.run.action.is_none() || !t.forced));
        let started = if !can_switch {
            None
        } else if s == slot::IDLE {
            // idle: one of the stands 18–23 (fight stands 24–29 while SPACE is held — a global
            // flag in the original, affecting every thing)
            let first = if self.space_held { slot::IDLE_FIGHT_FIRST } else { slot::IDLE_FIRST };
            let k = self.rand_n(6);
            let a = self.things[i].as_ref().map_or(-1, |t| t.rep_action(first + k));
            Some((a, true))
        } else {
            let a = self.things[i].as_ref().map_or(-1, |t| t.rep_action(s));
            Some((a, false))
        };
        if let Some((a, idle)) = started {
            let act = self.action(a);
            let Some(t) = self.things[i].as_mut() else {
                return;
            };
            match act {
                Some(act) => {
                    let has_events = act.keys.first().is_some_and(|k| !k.events.is_empty());
                    if idle {
                        // idle animations play once, then a new one is picked
                        t.actor.start_action_once(act);
                        t.forced = false;
                    } else {
                        // pick-up / put-down slots must finish (ai flag 0x40)
                        t.forced = (slot::LEFT_HAND..slot::RIGHT_HAND + 5).contains(&s);
                        t.actor.start_action(act);
                    }
                    if has_events {
                        t.pose_source = (a + 1) as u16;
                    }
                }
                None => {
                    t.actor.run.action = None;
                    t.forced = false;
                    t.actor.reset_action_frame();
                }
            }
            if !matches!(t.mode, mode::GOT_HIT | mode::HIT_REACTION) {
                t.flags &= !tflag::CANT_BE_HIT;
            }
            // T.slot = slot when the slot is (re)started (also for 1000). PROVISIONAL (inferred):
            // set only on a switch — a request that cannot replace a must-finish action leaves
            // T.slot alone, so a KP3 released during `pickuplow r` still lets the idle replace
            // the follow-on `putdownlow r` (the rev-5 live pick-up keeps the sword)
            if let Some(t) = self.things[i].as_mut() {
                t.actor.slot = s;
            }
        }
    }

    /// Apply what an action / scene key produced for thing `i`.
    pub(crate) fn apply_effects(&mut self, i: usize, fx: Effects) {
        if fx.moved != [0.0; 3] {
            self.move_thing(i, fx.moved);
            self.update_thing_sector(i);
        }
        for c in fx.cues {
            match c {
                Cue::Interact { part, kind, value } => self.interact(i, part, kind, value),
                Cue::Rep(r) => {
                    let table = self.rep_table(r);
                    if let Some(t) = self.things[i].as_mut() {
                        t.rep_idx = r;
                        t.rep = table;
                    }
                }
                Cue::Background(a) => {
                    if let Some(t) = self.things[i].as_mut() {
                        if a == 0 {
                            t.flags |= tflag::BACKGROUND;
                        } else if a == 1 {
                            t.flags &= !tflag::BACKGROUND;
                        }
                    }
                }
                Cue::Unhandled(t) => *self.unhandled_events.entry(t).or_default() += 1,
            }
        }
    }

    /// UpdateThingSector 0x2f3f7 (after every MOVE_THING): a thing playing a scene script gets
    /// flag 8; otherwise flag 8 follows the visible bit of the section under it (docs/re/09 rev 6).
    pub(crate) fn update_thing_sector(&mut self, i: usize) {
        let Some(t) = self.things[i].as_ref() else {
            return;
        };
        let scripted = t.actor.run.action.as_ref().is_some_and(|a| a.flags & crate::actor::ACT_TICKS != 0);
        let on = scripted || self.position_visible(t.actor.pos);
        if let Some(t) = self.things[i].as_mut() {
            if on {
                t.flags |= tflag::DRAWN;
            } else {
                t.flags &= !tflag::DRAWN;
            }
        }
    }

    /// MoveThing (0x2db4e) with the other solid things as blockers.
    fn move_thing(&mut self, i: usize, d: V3) {
        let Some(t) = self.things[i].as_ref() else {
            return;
        };
        let pos = t.actor.pos;
        let radius = t.radius;
        let mover = Mover {
            thing: i,
            is_hero: i == self.hero_idx,
            flag2: t.flags & tflag::FLAG2 != 0,
        };
        // Scene scripts place things themselves; root motion inside them moves freely.
        if t.in_scene() || t.held_by.is_some() {
            if let Some(t) = self.things[i].as_mut() {
                t.actor.pos = add(pos, [d[0], 0.0, d[2]]);
            }
            return;
        }
        let solids: Vec<(V3, f32)> = self
            .world_order()
            .into_iter()
            .filter(|&j| j != i)
            .filter_map(|j| self.things[j].as_ref())
            .filter(|o| o.flags & tflag::SOLID != 0 && o.mode != mode::DEAD)
            .map(|o| (o.actor.pos, o.radius))
            .collect();
        let mut bump = t.bump;
        // BugFixes (BUGFIXES.md fix 2): go straight on in passages the "stuck" rule closes
        let fix = self.enhance.bug_fixes != 0;
        let r = {
            let Game { assets, heights, code_blocks, rng, .. } = self;
            let g = Ground { w: assets.world(), heights, blocks: code_blocks };
            // 0x2e03c: rand(100) from the same generator, in call order
            let mut rand100 = || ((((watcom_rand(rng) << 1) & 0xffff) as i64 * 100) >> 16) as i32;
            world::move_thing_ex(&g, &mover, pos, d, radius, &solids, &mut bump, &mut rand100, fix)
        };
        if let Some(t) = self.things[i].as_mut() {
            t.actor.pos = r.pos;
            t.bump = bump;
            if r.stuck {
                t.flags |= tflag::STUCK;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn watcom_rand_from_state_1() {
        let mut s = 1u32;
        let v: Vec<u32> = (0..5).map(|_| watcom_rand(&mut s)).collect();
        assert_eq!(v, vec![16838, 5758, 10113, 17515, 31051]);
        assert_eq!(s, 0xf94b_df32);
    }
    #[test]
    fn keypad_chords_are_opt_in() {
        let k = Keypad::from_keys(key::SPACE | key::LEFT);
        assert!(k.k[4] && !k.k[7] && k.space, "SPACE + LEFT turns in the fight stance");
        assert!(!Keypad::from_keys(key::ACTION3).k[3]);
        let c = Keypad::from_keys_chords(key::SPACE | key::LEFT, true);
        assert!(c.k[7] && !c.k[4]);
        assert!(Keypad::from_keys_chords(key::ACTION3, true).k[3]);
        assert!(Keypad::from_keys(key::KP3).k[3] && Keypad::from_keys(key::KP7).k[7]);
    }
}
