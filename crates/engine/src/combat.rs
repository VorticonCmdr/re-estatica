//! Combat and objects (docs/re/09-ai-combat.md, docs/re/07 rev 4 "INTERACT"):
//! INTERACT 0 strike (hit cylinder, damage, "hit"/"gethit" codes), 1 pick up, 2 drop, 3 attach,
//! 4 run code, 5 sound; PickupCandidate; hit-point regeneration; MakeDead; the hero's death →
//! ending scene by camera → PlayEndScene.
use crate::game::{Game, NO_THING};
use crate::math::*;
use crate::thing::{mode, tflag};

/// Default damage of a strike without "hit" code or cue code (docs/re/09).
pub const DEFAULT_DAMAGE: i32 = 40;
/// Hurt cylinder around the victim's origin: from 0x200 below to 0xa00 above (y grows down).
pub const HURT_ABOVE: f32 = 0xa00 as f32;
pub const HURT_BELOW: f32 = 0x200 as f32;
/// Regeneration: +5 hit points every 100 BIOS ticks (0x1cee2).
pub const REGEN_HP: i32 = 5;
pub const REGEN_BIOS_TICKS: u64 = 100;
/// MakeDead death timer (+0xe2, game ticks) before the hero's death ends the game.
pub const DEATH_TICKS: i32 = 200;
/// Repertoire slot a thing needs to be strikable (rep+0x46 ≥ 0).
pub const STRIKABLE_SLOT: i32 = 34;

/// Combat / object counters (debug, soak test).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// INTERACT 0 cues applied.
    pub strikes: u64,
    /// Strikes that reached a victim.
    pub hits: u64,
    /// … of which the hero was the victim.
    pub hero_hit: u64,
    /// … dealt by the hero (or a weapon it holds).
    pub hero_landed: u64,
    /// Mode-8 reactions processed (get hit or death).
    pub hits_reacted: u64,
    pub kills: u64,
    pub pickups: u64,
    pub drops: u64,
    pub attaches: u64,
    /// Fight-mode attack slots requested.
    pub npc_attacks: u64,
    pub hero_deaths: u64,
    pub end_scenes: u64,
}

/// Endings by the camera the hero died in (GameFrame 0x1d251): {5, 6, 42} → EndScen2,
/// {44, 85, 103, 111} → EndScen1, otherwise 50/50. Female variants EndScn2F / EndScn1F.
pub fn ending_for_camera(cam: usize, female: bool, coin: bool) -> &'static str {
    let two = match cam {
        5 | 6 | 42 => true,
        44 | 85 | 103 | 111 => false,
        _ => coin,
    };
    match (two, female) {
        (true, false) => "EndScen2",
        (true, true) => "EndScn2F",
        (false, false) => "EndScen1",
        (false, true) => "EndScn1F",
    }
}

impl Game {
    /// INTERACT i=part a=kind b (ApplyEvent 0x1e2d7, jump table 0x1dc4a).
    pub(crate) fn interact(&mut self, i: usize, part: i32, kind: i32, value: i32) {
        match kind {
            0 => self.strike(i, part, value),
            1 => self.pick_up(i, part, value),
            2 => self.drop_held(i, part),
            3 => self.attach(i, part, value),
            4 => {
                // ExecCode(codes[b−1], ctx = the part's thing, part 0)
                if value > 0 {
                    self.exec_code(value as usize - 1, i);
                }
            }
            5 => self.interact_sound(i, part, value),
            k => *self.unhandled_interacts.entry(k).or_default() += 1,
        }
    }

    /// INTERACT 5: sound b at the audibility volume, if sound effects are on.
    fn interact_sound(&mut self, i: usize, part: i32, value: i32) {
        let Some(t) = self.things[i].as_ref() else {
            return;
        };
        let at = t
            .actor
            .skel
            .by_id
            .get(&part)
            .and_then(|&p| t.actor.parts.get(p))
            .map_or(t.actor.pos, |p| p.centre);
        if !self.options.effects {
            self.last_sounds.push(value);
            if self.last_sounds.len() > 8 {
                self.last_sounds.remove(0);
            }
            return;
        }
        // vol = audibility (hero 127, else clamp((0x2000 − dist [−0x400]) >> 6, 0, 127)) ·
        // sound volume / 100; the driver plays it at v = ((vol >> 1) & 63) + 1 of 64 (0 silent)
        let aud = self.audibility(i) as i32;
        let svol = self.assets.sound(value.max(0) as usize).map_or(100, |s| s.volume);
        let vol = aud * svol / 100;
        let mut v = (vol >> 1) & 0x3f;
        if v != 0 {
            v += 1;
        }
        let gain = v as f32 / 64.0;
        // positional audio replaces the hero-distance audibility by camera-relative attenuation
        let mut full = (127 * svol / 100 >> 1) & 0x3f;
        if full != 0 {
            full += 1;
        }
        let emitter = crate::audio::Emitter { thing: i, part, full_gain: full as f32 / 64.0, pos: at };
        self.play_sound_at(value, gain, at, Some(emitter));
    }

    /// The thing held by part `part` of thing `holder`.
    pub(crate) fn held_in(&self, holder: usize, part: i32) -> Option<usize> {
        self.things
            .iter()
            .flatten()
            .find(|t| t.held_by == Some((holder, part)))
            .map(|t| t.id)
    }

    /// Strike 0x1fff3(part P, code b): hit test with P's joint, then with every part of the thing
    /// P holds (a weapon).
    pub(crate) fn strike(&mut self, i: usize, part: i32, code: i32) {
        self.stats.strikes += 1;
        let joint = {
            let Some(t) = self.things[i].as_mut() else {
                return;
            };
            // re-solve the attacker so the part's joint is where this key put it
            t.actor.solve();
            match t.actor.skel.by_id.get(&part).and_then(|&p| t.actor.parts.get(p)) {
                Some(p) => p.pos,
                None => return,
            }
        };
        self.hit_part(i, joint, code);
        if let Some(w) = self.held_in(i, part) {
            self.place_held_thing(w);
            let joints: Vec<V3> = self.things[w].as_ref().map_or(Vec::new(), |wt| {
                wt.actor
                    .parts
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| wt.actor.skel.parts.get(*k).is_some_and(|d| !d.cut))
                    .map(|(_, p)| p.pos)
                    .collect()
            });
            for j in joints {
                self.hit_part(w, j, code);
            }
        }
    }

    /// HitPart 0x1fde8 exactly as docs/re/09 rev 6: every world thing whose hurt cylinder contains
    /// `joint` is struck. `a` = the part's thing (the striker for the hand pass, the weapon thing
    /// for the held weapon's parts — which has no hit code, so the default applies).
    fn hit_part(&mut self, a: usize, joint: V3, code: i32) {
        let carrier = self.things[a].as_ref().and_then(|t| t.held_by).map(|(h, _)| h).filter(|&h| h != a);
        let hero = self.hero_idx;
        for v in self.world_order() {
            let Some(vt) = self.things[v].as_ref() else {
                continue;
            };
            if vt.rep_idx < 0
                || vt.rep_action(STRIKABLE_SLOT) < 0
                || v == a
                || Some(v) == carrier
                || vt.held_by.is_some_and(|(h, _)| h == a)
            {
                continue;
            }
            let (dx, dz) = (joint[0] - vt.actor.pos[0], joint[2] - vt.actor.pos[2]);
            let d = (dx * dx + dz * dz).sqrt();
            let dy = joint[1] - vt.actor.pos[1];
            if d >= vt.radius || dy <= -HURT_ABOVE || dy >= HURT_BELOW {
                continue;
            }
            if matches!(vt.mode, mode::DYING | mode::DEAD)
                || vt.flags & tflag::CANT_BE_HIT != 0
                || vt.pending_action.is_some()
                || vt.scene.is_some()
            {
                continue;
            }
            self.stats.hits += 1;
            if v == hero {
                self.stats.hero_hit += 1;
            }
            if a == hero || carrier == Some(hero) {
                self.stats.hero_landed += 1;
            }
            let hit_code = self.things[a].as_ref().map_or(-1, |t| t.codes[1]);
            if hit_code >= 0 {
                // the striker's "hit" code (ctx = victim) replaces the default; a missing code
                // still costs 40 hit points, without a mode change
                if self.code_present.get(hit_code as usize).copied().unwrap_or(false) {
                    self.exec_code(hit_code as usize, v);
                } else if let Some(vt) = self.things[v].as_mut() {
                    vt.hp = vt.hp.saturating_sub(DEFAULT_DAMAGE);
                }
                self.run_gethit(v);
            } else if code != 0 {
                // the cue's own code, no context, no default damage
                self.exec_code(code as usize - 1, NO_THING);
            } else {
                if let Some(vt) = self.things[v].as_mut() {
                    vt.mode = mode::GOT_HIT;
                    vt.flags |= tflag::CANT_BE_HIT;
                    vt.hp = vt.hp.saturating_sub(DEFAULT_DAMAGE);
                }
                self.run_gethit(v);
            }
        }
    }

    /// Run thing `v`'s "gethit" code (+0x12c) with itself as context.
    pub(crate) fn run_gethit(&mut self, v: usize) {
        let c = self.things.get(v).and_then(|t| t.as_ref()).map_or(-1, |t| t.codes[0]);
        if c >= 0 {
            self.exec_code(c as usize, v);
        }
    }

    /// PickupCandidate(handPart) 0x1faed → 0 low / 1 medium / 2 high pick-up, 3 nothing in
    /// reach, 4 hand full (put down). Sets the candidate (+0x124).
    pub(crate) fn pickup_candidate(&mut self, i: usize, hand: i32) -> i32 {
        let Some(t) = self.things[i].as_ref() else {
            return 4;
        };
        if !t.actor.skel.by_id.contains_key(&hand) || self.held_in(i, hand).is_some() {
            return 4;
        }
        let r = t.radius;
        let (s, c) = sin_cos16f(t.actor.ang[1]);
        let pos = t.actor.pos;
        let front = (pos[0] + 2.0 * r * s, pos[2] + 2.0 * r * c);
        let mut best: Option<(f32, usize)> = None;
        for o in self.world_order() {
            let Some(ot) = self.things[o].as_ref() else {
                continue;
            };
            if o == i || ot.flags & tflag::PICKABLE == 0 || ot.held_by.is_some() || !ot.in_world() {
                continue;
            }
            let (dx, dz) = ((ot.actor.pos[0] - front.0).abs(), (ot.actor.pos[2] - front.1).abs());
            let d = dx.max(dz) + dx.min(dz) / 2.0;
            if dx <= 2.0 * r && dz <= 2.0 * r && d <= 2.0 * r && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, o));
            }
        }
        let cand = best.map(|b| b.1);
        if let Some(t) = self.things[i].as_mut() {
            t.pickup = cand;
        }
        let Some(o) = cand else {
            return 3;
        };
        let oy = self.things[o].as_ref().map_or(0.0, |t| t.actor.pos[1]);
        let dy = (pos[1] - 2.0 * r) - oy;
        if dy < -r {
            0
        } else if dy > r {
            2
        } else {
            1
        }
    }

    /// INTERACT 1 (0x1fc92): take the pick-up candidate into the part, run code b−1.
    fn pick_up(&mut self, i: usize, part: i32, code: i32) {
        let Some(cand) = self.things[i].as_ref().and_then(|t| t.pickup) else {
            return;
        };
        if cand == i || self.things.get(cand).is_none_or(|t| t.is_none()) {
            return;
        }
        // what the part held is released at its current pose
        if let Some(old) = self.held_in(i, part) {
            if old != cand {
                if let Some(o) = self.things[old].as_mut() {
                    o.release();
                }
            }
        }
        if let Some(o) = self.things[cand].as_mut() {
            o.held_by = Some((i, part));
            o.pose_source = 0;
        }
        self.stats.pickups += 1;
        if code > 0 {
            self.exec_code(code as usize - 1, NO_THING);
        }
        if i == self.hero_idx {
            if let Some(t) = self.things[i].as_mut() {
                if (0..=2).contains(&t.hand_state) {
                    t.hand_state += 3;
                }
            }
        }
    }

    /// INTERACT 2 (0x1fa4c): the held thing stays where the hand put it.
    pub(crate) fn drop_held(&mut self, i: usize, part: i32) {
        let Some(w) = self.held_in(i, part) else {
            return;
        };
        self.place_held_thing(w);
        if let Some(o) = self.things[w].as_mut() {
            o.release();
        }
        self.stats.drops += 1;
        if i == self.hero_idx {
            if let Some(t) = self.things[i].as_mut() {
                if (3..=5).contains(&t.hand_state) {
                    t.hand_state -= 3;
                }
            }
        }
    }

    /// INTERACT 3 (0x1e31c): thing b into the part (no distance test); a different previously
    /// held thing is released at its pose.
    fn attach(&mut self, i: usize, part: i32, value: i32) {
        let Some(b) = usize::try_from(value)
            .ok()
            .filter(|&b| b != i && self.things.get(b).is_some_and(|x| x.as_ref().is_some_and(|x| x.loaded)))
        else {
            return;
        };
        if let Some(old) = self.held_in(i, part) {
            if old != b {
                if let Some(o) = self.things[old].as_mut() {
                    o.release();
                }
            }
        }
        if let Some(t) = self.things[b].as_mut() {
            t.held_by = Some((i, part));
            t.pose_source = 0;
        }
        self.stats.attaches += 1;
        self.add_to_world(b);
    }

    /// Regeneration 0x1cee2: every 100 BIOS ticks each world thing below its maximum gets +5
    /// (clamped) and runs its "gethit" code.
    pub(crate) fn regenerate(&mut self) {
        let epoch = self.bios_ticks() / REGEN_BIOS_TICKS;
        if epoch == self.regen_epoch {
            return;
        }
        self.regen_epoch = epoch;
        for v in self.world_order() {
            let up = self.things[v].as_mut().is_some_and(|t| {
                if t.in_world() && t.hp < t.full_hp {
                    t.hp = (t.hp + REGEN_HP).min(t.full_hp);
                    true
                } else {
                    false
                }
            });
            if up {
                self.run_gethit(v);
            }
        }
    }

    /// MakeDead 0x1ba58: mode 11, repertoire released (−1), static (0x400), death timer 200,
    /// dead bit.
    pub(crate) fn make_dead(&mut self, t: usize) {
        if let Some(o) = self.things.get_mut(t).and_then(|x| x.as_mut()) {
            if o.mode != mode::DEAD {
                self.stats.kills += 1;
            }
            o.mode = mode::DEAD;
            o.timer = DEATH_TICKS;
            o.rep_idx = -1;
            o.rep = std::rc::Rc::new(Vec::new());
            o.flags |= tflag::BACKGROUND;
            o.dead_bit = true;
        }
    }

    /// GameFrame's game-over check: the hero is dead and its death timer ran out → ending
    /// scene chosen by the current camera.
    pub(crate) fn check_hero_death(&mut self) {
        let Some(h) = self.hero_thing() else {
            return;
        };
        if h.mode != mode::DEAD || h.timer > 0 {
            return;
        }
        self.stats.hero_deaths += 1;
        // 0x1d2fa: r16 > 0x8000 vs ≤ 0x8000 (PROVISIONAL: which side is EndScen2 is not noted)
        let coin = !matches!(self.cam, 5 | 6 | 42 | 44 | 85 | 103 | 111) && self.rand16() > 0x8000;
        let name = ending_for_camera(self.cam, self.female, coin);
        if let Some(s) = self.scene_by_name(name) {
            self.play_end_scene(s);
        } else {
            self.title_requested = true;
        }
    }

    /// PlayEndScene 0x2374e: dt = 0, abort the rest of the frame, ResetWorld, load the scene and
    /// its actors, hero := the thing of the scene's first script, StartScene.
    pub(crate) fn play_end_scene(&mut self, s: usize) {
        self.stats.end_scenes += 1;
        self.aborted = true;
        self.reset_world();
        let first = self
            .scene(s)
            .and_then(|d| d.tracks.first().map(|t| t.thing))
            .and_then(|t| usize::try_from(t).ok())
            .filter(|&t| self.things.get(t).is_some_and(|x| x.is_some()));
        if let Some(t) = first {
            self.hero_idx = t;
        }
        self.start_scene(s, crate::scene::Start::Repeat);
        self.zero_dt = true;
        self.update_camera();
    }
}
