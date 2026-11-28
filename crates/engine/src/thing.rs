//! "Things": every actor of the world as a live object (docs/re/03, 04, 07, 08).
//!
//! A thing wraps an [`Actor`] (skeleton, part state, running action) with the thing-level state
//! of the original thing record: flags (+2), behaviour mode (+0x7c), repertoire, hit points
//! (+0xe2), the three THING_CODE hooks (+0x12c/+0x12e/+0x130), held-item poses (+0xf0…+0x102)
//! and what holds it (INTERACT 3).
use crate::actor::{Actor, Skeleton};
use crate::math::*;
use ecstatica_formats::fant::{ev, Event};
use std::rc::Rc;

/// Thing flag bits (docs/re/07, 05).
pub mod tflag {
    /// In the world (docs/re/06 rev 3, CheckActor).
    pub const IN_WORLD: u16 = 0x0001;
    /// "Wanderer": blocked by BlockWanderers (0x41).
    pub const FLAG2: u16 = 0x0002;
    /// "Drawn" (run-time, see `Game::thing_visible`).
    pub const DRAWN: u16 = 0x0008;
    /// Stuck (MoveThing could not move).
    pub const STUCK: u16 = 0x0004;
    /// Pickable object (weapons / objects: flags 0x0361).
    pub const PICKABLE: u16 = 0x0020;
    /// Action finished / interruptible now.
    pub const INTERRUPTIBLE: u16 = 0x0040;
    /// Hero only: not targeted by enemies (MakeHidden / MakeVisible).
    pub const UNTARGETABLE: u16 = 0x0080;
    /// BACKGROUND a = 0: drawn into the static background layer.
    pub const BACKGROUND: u16 = 0x0400;
    /// Already baked into the background layer (rev 5 correction: not "hidden"). The engine
    /// redraws every thing each frame, so it has no effect here.
    pub const BAKED: u16 = 0x0800;
    /// Forgettable when far away (ForgetDistant 0x2fbdf, like wanderers).
    pub const FORGETTABLE: u16 = 0x4000;
    /// Solid for MoveThing.
    pub const SOLID: u16 = 0x1000;
    /// Can't be hit (CantBeHit / CauseGetHit).
    pub const CANT_BE_HIT: u16 = 0x2000;
}

/// Behaviour modes (thing +0x7c, docs/re/09-ai-combat.md "Behaviour modes — complete").
pub mod mode {
    /// Idle (slot 1000); decides to fight / approach / wander.
    pub const IDLE: i32 = 0;
    /// Turn and walk towards the target.
    pub const APPROACH: i32 = 1;
    /// Turn away and walk (non-aggressive things near the target).
    pub const EVADE: i32 = 2;
    /// Wander with obstacle probes.
    pub const WANDER: i32 = 3;
    /// Keyboard control (the hero).
    pub const PLAYER: i32 = 4;
    /// Death action playing; MakeDead when it ends.
    pub const DYING: i32 = 5;
    /// Waits until active (flag 8).
    pub const DORMANT: i32 = 6;
    /// Fight: turn to the target, random attacks.
    pub const FIGHT: i32 = 7;
    /// Struck (set by the hit code / CauseGetHit): picks the get-hit or death action.
    pub const GOT_HIT: i32 = 8;
    /// Get-hit reaction playing; back to idle when it ends.
    pub const HIT_REACTION: i32 = 9;
    /// Chase (as approach with a longer range).
    pub const CHASE: i32 = 10;
    /// Dead (MakeDead).
    pub const DEAD: i32 = 11;
    /// Turn in place (demo idles).
    pub const TURN_LEFT: i32 = 12;
    pub const TURN_RIGHT: i32 = 13;
}

/// Collision / reach radius (thing +0x94). Read from live memory: 200 for every thing in all five
/// dumps (re/work/live/*.pkl — hero, dragon2, dragon1, bats, rampant knight, werewolf, horse,
/// bridge, hanging hero…). Where the loader takes it from is not documented; 200 is used for
/// every thing (also the hit cylinder radius, docs/re/09).
pub const DEFAULT_RADIUS: f32 = 200.0;

/// Pose of an item while held in a hand (HELD_OFFSET/ROTATE, HELD_OFF_LEFT/ROT_LEFT).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HeldPose {
    pub offset: V3,
    pub rotate: V3,
}

#[derive(Clone, Debug)]
pub struct Thing {
    /// Actor slot = index of the 0x2NNN name references in scripts.
    pub id: usize,
    pub name: String,
    pub actor: Actor,
    /// Thing flags (+2), starting from THING_FLAGS a.
    pub flags: u16,
    /// THING_FLAGS a as stored in the actor.
    pub data_flags: u16,
    /// Behaviour mode (+0x7c).
    pub mode: i32,
    /// Subtitle colour (+0x136) = THING_FLAGS c.
    pub sub_colour: i32,
    /// Repertoire index (+0x11c, ACTOR_REP / MakeRep), −1 none.
    pub rep_idx: i32,
    /// Default repertoire (+0x11e) = ACTOR_REP of the actor file.
    pub default_rep: i32,
    pub rep: Rc<Vec<i32>>,
    /// Hit points (+0xe6) and maximum (+0xe8).
    pub hp: i32,
    pub full_hp: i32,
    /// BIOS tick when the thing left the world (+0x114), for CheckActor.
    pub left_world: Option<u64>,
    /// THING_CODE a, b, c as 0-based code indices (−1 none): a = +0x12c "gethit" (run with the
    /// thing when its hit points change), b = +0x12e "hit" (run when its strike lands, ctx =
    /// victim), c = +0x130 start code (docs/re/07 rev 4, 09).
    pub codes: [i32; 3],
    pub held_right: HeldPose,
    pub held_left: HeldPose,
    /// (holder thing, holder part id) — INTERACT 3.
    pub held_by: Option<(usize, i32)>,
    /// Scene whose script this thing is running (action flag 2).
    pub scene: Option<usize>,
    /// The running action has ai flag 0x40 (forced actions, hand slots 36–45, started by the
    /// behaviour code): it plays to its end before another slot may start.
    pub forced: bool,
    /// Pending ForceAction (+0x120), started by the next Behaviour.
    pub pending_action: Option<i32>,
    /// Per-thing state 0xc7e64: bit 2 "known" (loaded and initialised in this game), bit 4 dead.
    pub known: bool,
    pub dead_bit: bool,
    /// Aggression (+0xe4), init 0x7fff; attacks / approaches only if > 0x3000.
    pub aggression: i32,
    /// Mode timer (+0xe2): idle / wander duration; the hero's death timer.
    pub timer: i32,
    /// Decision timer (+0x134).
    pub decide: i32,
    /// Wander turn direction (+0x92): 0 straight, > 0 turning right (slot 5), < 0 left (slot 3).
    pub wander_turn: i32,
    /// Pickup candidate (+0x124).
    pub pickup: Option<usize>,
    pub radius: f32,
    pub start_pos: V3,
    /// "Bumped" timer (+0x132).
    pub bump: i32,
    /// Hero hand state (+0xea): pick up 0/1/2 → 3/4/5, drop back (bookkeeping, saved games).
    pub hand_state: i32,
    /// Pose source word 0xcba28[id]: action id + 1, or (scene id + 1) | 0x8000; 0 none.
    pub pose_source: u16,
    /// ADD_THING b/c of the actor file (written back into saved games).
    pub add_bc: (i16, i16),
    /// Loaded (things[id] != 0 in the original): the hero after NewGame, every thing a scene's
    /// LoadSceneActors loaded since. Script statements on unloaded things are no-ops.
    pub loaded: bool,
}

impl Thing {
    /// Build a thing from its actor chunk. `None` when the actor has no drawable parts.
    pub fn from_events(id: usize, name: &str, events: &[Event]) -> Option<Thing> {
        let skel = Skeleton::from_events(name, events);
        if skel.parts.is_empty() {
            return None;
        }
        let mut t = Thing {
            id,
            name: name.to_string(),
            actor: Actor::new(Rc::new(skel)),
            flags: 0,
            data_flags: 0,
            mode: mode::IDLE,
            sub_colour: 6,
            rep_idx: -1,
            default_rep: -1,
            rep: Rc::new(Vec::new()),
            hp: 0,
            full_hp: 0,
            left_world: None,
            codes: [-1; 3],
            held_right: HeldPose::default(),
            held_left: HeldPose::default(),
            held_by: None,
            scene: None,
            forced: false,
            pending_action: None,
            known: false,
            dead_bit: false,
            aggression: 0x7fff,
            timer: 0,
            decide: 0,
            wander_turn: 0,
            pickup: None,
            radius: DEFAULT_RADIUS,
            start_pos: [0.0; 3],
            bump: 0,
            hand_state: 0,
            pose_source: 0,
            add_bc: (0, 0),
            loaded: false,
        };
        let v = |e: &Event| [e.a as f32, e.b as f32, e.c as f32];
        for e in events {
            match e.t {
                ev::START_POSITION => t.start_pos = v(e),
                ev::ADD_THING => t.add_bc = (e.b, e.c),
                ev::THING_FLAGS => {
                    t.flags = e.a as u16;
                    t.data_flags = e.a as u16;
                    t.sub_colour = e.c as i32;
                }
                ev::ACTOR_REP => {
                    t.rep_idx = e.a as i32;
                    t.default_rep = e.a as i32;
                }
                // stored 1-based, 0 = none (docs/re/06 "stored −1-based")
                ev::THING_CODE => t.codes = [e.a as i32 - 1, e.b as i32 - 1, e.c as i32 - 1],
                ev::HELD_OFFSET => t.held_right.offset = v(e),
                ev::HELD_ROTATE => t.held_right.rotate = v(e),
                ev::HELD_OFF_LEFT => t.held_left.offset = v(e),
                ev::HELD_ROT_LEFT => t.held_left.rotate = v(e),
                _ => {}
            }
        }
        t.reset_pose();
        Some(t)
    }

    /// Back to the actor file's state (used once at load and by NewGame): pose, position, flags.
    pub fn reset_pose(&mut self) {
        let skel = self.actor.skel.clone();
        self.actor = Actor::new(skel);
        // START_POSITION is editor-only (docs/re/07 rev 5): a fresh thing sits at (0,0,0) until the
        // first key of the scene that loads it places it
        self.actor.pos = [0.0; 3];
        self.actor.ang = [0.0; 3];
        self.flags = self.data_flags & !(tflag::IN_WORLD | tflag::DRAWN);
        self.scene = None;
        self.held_by = None;
        self.init_thing();
    }

    /// InitThing 0x166c5 (minus the start code, which the game runs): flags &= 0xf3f6, mode 0,
    /// aggression 0x7fff, slot −1, hand state 0, rep = default, hp = max = 100, not held, no scene
    /// / action.
    pub fn init_thing(&mut self) {
        self.flags &= 0xf3f6;
        self.mode = mode::IDLE;
        self.aggression = 0x7fff;
        self.actor.slot = -1;
        self.rep_idx = self.default_rep;
        self.hp = 100;
        self.full_hp = 100;
        self.held_by = None;
        self.actor.held_m = None;
        self.scene = None;
        self.actor.run.action = None;
        self.forced = false;
        self.pending_action = None;
        self.timer = 0;
        self.decide = 0;
        self.wander_turn = 0;
        self.bump = 0;
        self.pickup = None;
        self.hand_state = 0;
    }

    pub fn in_world(&self) -> bool {
        self.flags & tflag::IN_WORLD != 0
    }

    /// Collides in MoveThing: flag 0x1000, in the world, not dead (state 11).
    pub fn solid(&self) -> bool {
        self.flags & tflag::SOLID != 0 && self.mode != mode::DEAD && self.in_world()
    }

    pub fn in_scene(&self) -> bool {
        self.scene.is_some()
    }

    /// Action index of repertoire slot `s` (−1 = none).
    pub fn rep_action(&self, s: i32) -> i32 {
        usize::try_from(s)
            .ok()
            .and_then(|s| self.rep.get(s))
            .copied()
            .unwrap_or(-1)
    }

    /// PlaceHeld 0x16789 (docs/re/07): T.M = P.M·Ry·Rx·Rz(held rotate), T.pos = P.centreW +
    /// T.M·held offset, in fixed point; part id 1 (left hand) uses HELD_OFF_LEFT / HELD_ROT_LEFT,
    /// any other part the right-hand pose. The thing's angles are not touched (they are taken
    /// from the matrix when it is dropped, [`Thing::release`]).
    pub fn place_held(&mut self, part_m: &crate::fixed::M9, part_centre: V3, part_id: i32) {
        use crate::fixed;
        let hp = if part_id == 1 { self.held_left } else { self.held_right };
        let r = hp.rotate.map(|x| (x.round() as i64) & 0xffff);
        let m = crate::actor::rot_yxz_fixed(part_m, r);
        let off = hp.offset.map(|x| fixed::s16(x.round() as i64));
        let d = fixed::matvec(&m, off);
        for k in 0..3 {
            self.actor.pos[k] = fixed::s16(part_centre[k].round() as i64 + d[k]) as f32;
        }
        self.actor.held_m = Some(m);
    }

    /// No longer carried: keep the world pose it had in the hand (angles from the matrix).
    pub fn release(&mut self) {
        if let Some(m) = self.actor.held_m.take() {
            self.actor.ang = angles_yxz(&crate::actor::fm(&m));
        }
        self.held_by = None;
    }
}

/// Angles (x, y, z) with `rot_yxz(angles) ≈ m` (16-bit units).
pub fn angles_yxz(m: &M3) -> V3 {
    // m = Ry(y)·Rx(x)·Rz(z):  m[1][2] = −sin x; m[0][2] = sin y cos x; m[2][2] = cos y cos x;
    // m[1][0] = cos x sin z; m[1][1] = cos x cos z.
    let sx = (-m[1][2]).clamp(-1.0, 1.0);
    let cx = (1.0 - sx * sx).max(0.0).sqrt();
    let x = atan2_16(sx, cx);
    let (y, z) = if cx > 1e-4 {
        (atan2_16(m[0][2], m[2][2]), atan2_16(m[1][0], m[1][1]))
    } else {
        (atan2_16(-m[2][0], m[0][0]), 0.0)
    };
    [x, y, z]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn angle_roundtrip() {
        for a in [[0.0, 0.0, 0.0], [1000.0, -5000.0, 3000.0], [-8000.0, 20000.0, -100.0]] {
            let m = rot_yxz(a);
            let b = angles_yxz(&m);
            let m2 = rot_yxz(b);
            for i in 0..3 {
                for j in 0..3 {
                    assert!((m[i][j] - m2[i][j]).abs() < 1e-3, "{a:?} {b:?}");
                }
            }
        }
    }
}
