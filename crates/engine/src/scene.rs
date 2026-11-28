//! Scenes (docs/re/07-scenes.md): several things' key-framed scripts played together.
//!
//! Every PSEUDO_SCRIPT track becomes a running action of its thing with action flag 2 (times in
//! game ticks, SCRIPT_MOVE / SCRIPT_TURN absolute). Header: PSEUDO_SCENE (i = id, a = camera,
//! b = linked scene (−1 in every scene on the disc), c = end code), PSEUDO_SCENE_2 a = code run
//! every frame while the scene plays (all such codes are named `during…`). NEXT_SCENE carries 999
//! and empty names in all 732 scenes, so chaining is done by the end codes (`RepeatScene …`).
use crate::actor::{ActEvent, ActionData, Key, ACT_TICKS};

/// PSEUDO_SCRIPT b bit 0x20: disabled track (not loaded, not driven, not waited for).
pub const SCRIPT_DISABLED: u16 = 0x20;
use ecstatica_formats::fant::{ev, Event};
use std::collections::BTreeMap;
use std::rc::Rc;

#[derive(Clone, Debug)]
pub struct Track {
    /// Thing (actor slot).
    pub thing: i32,
    pub action: Rc<ActionData>,
}

#[derive(Clone, Debug)]
pub struct SceneData {
    pub index: usize,
    pub name: String,
    /// Scene camera (PSEUDO_SCENE a). Used while the hero runs one of its scripts; 0 = the dummy
    /// camera (no backdrop).
    pub camera: i32,
    pub linked: i32,
    /// Code run when the scene's scripts have finished (−1 none).
    pub end_code: i32,
    /// Code run every frame while the scene plays (−1 none).
    pub during_code: i32,
    pub tracks: Vec<Track>,
}

impl SceneData {
    pub fn from_events(index: usize, name: &str, events: &[Event]) -> SceneData {
        let mut s = SceneData {
            index,
            name: name.to_string(),
            camera: 0,
            linked: -1,
            end_code: -1,
            during_code: -1,
            tracks: Vec::new(),
        };
        // (thing, length, flags, events)
        let mut cur: Option<(i32, i32, u16, Vec<&Event>)> = None;
        let flush = |s: &mut SceneData, c: Option<(i32, i32, u16, Vec<&Event>)>| {
            if let Some((thing, len, flags, evs)) = c {
                let name = format!("{}:{}", s.name, s.tracks.len());
                s.tracks.push(Track {
                    thing,
                    action: Rc::new(script_action(&name, len, flags, &evs)),
                });
            }
        };
        for e in events {
            match e.t {
                ev::PSEUDO_SCENE => {
                    s.camera = e.a as i32;
                    s.linked = e.b as i32;
                    s.end_code = e.c as i32;
                }
                ev::PSEUDO_SCENE_2 => s.during_code = e.a as i32,
                ev::NEXT_SCENE => {}
                ev::PSEUDO_SCRIPT => {
                    flush(&mut s, cur.take());
                    cur = Some((e.c as i32, (e.a as i32).max(0), e.b as u16, Vec::new()));
                }
                _ => {
                    if let Some(c) = cur.as_mut() {
                        c.3.push(e);
                    }
                }
            }
        }
        flush(&mut s, cur.take());
        s
    }
}

/// A scene script as a flag-2 action: duration = PSEUDO_SCRIPT a (ticks), keys at PSEUDO_KEY a.
pub fn script_action(name: &str, length: i32, flags: u16, events: &[&Event]) -> ActionData {
    let mut a = ActionData {
        index: -1,
        name: name.to_string(),
        duration: length.max(0) as u32,
        flags: flags | ACT_TICKS,
        next: -1,
        keys: Vec::new(),
        touched: BTreeMap::new(),
    };
    for e in events {
        if e.t == ev::PSEUDO_KEY {
            a.keys.push(Key {
                time: e.a as u16 as u32,
                events: Vec::new(),
            });
            continue;
        }
        if a.keys.is_empty() {
            a.keys.push(Key {
                time: 0,
                events: Vec::new(),
            });
        }
        if let Some(k) = a.keys.last_mut() {
            k.events.push(ActEvent {
                t: e.t,
                id: e.i as i32,
                v: [e.a as f32, e.b as f32, e.c as f32],
            });
        }
    }
    // stable: keys with equal times keep their file order (0x1b52c inserts sorted by time)
    a.keys.sort_by_key(|k| k.time);
    crate::actor::sort_key_events(&mut a.keys);
    // a key later than the duration raises it (flag-2 actions)
    if let Some(last) = a.keys.last() {
        a.duration = a.duration.max(last.time);
    }
    a
}

/// Run-time state of one scene (array 0xc8a1c: bit 2 started, bit 4 finished).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SceneState {
    pub started: bool,
    pub finished: bool,
    /// Scripts still running (things whose action belongs to this scene).
    pub running: u16,
    /// Times started (debug).
    pub plays: u16,
    /// Bit 8 of the state word: SetSceneFlag / SceneFlagged (scenes double as booleans).
    pub flag: bool,
}

impl SceneState {
    pub fn playing(&self) -> bool {
        self.running > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn e(t: i16, i: i16, a: i16, b: i16, c: i16) -> Event {
        Event { t, i, a, b, c, s: None }
    }
    #[test]
    fn parses_header_and_tracks() {
        let evs = vec![
            e(ev::PSEUDO_SCENE, 7, 45, -1, 681),
            e(ev::PSEUDO_SCENE_2, 0, 14, 0, 0),
            e(ev::NEXT_SCENE, 0, 999, 0, 0),
            e(ev::PSEUDO_SCRIPT, -1, 0, 2, 3),
            e(ev::PSEUDO_KEY, 0, 0, 0, 0),
            e(ev::SCRIPT_MOVE, 0, 100, 0, 200),
            e(ev::PSEUDO_SCRIPT, -1, 77, 2, 0),
            e(ev::PSEUDO_KEY, 0, 0, 0, 0),
            e(ev::SCRIPT_MOVE, 0, 1, 2, 3),
            e(ev::PSEUDO_KEY, 0, 66, 0, 0),
            e(ev::SCRIPT_MOVE, 0, 10, 20, 30),
            e(ev::INTERACT, 3, 5, 22, 0),
        ];
        let s = SceneData::from_events(7, "start", &evs);
        assert_eq!((s.camera, s.end_code, s.during_code), (45, 681, 14));
        assert_eq!(s.tracks.len(), 2);
        assert_eq!(s.tracks[0].thing, 3);
        assert_eq!(s.tracks[0].action.duration, 0);
        assert_eq!(s.tracks[1].action.duration, 77);
        assert_eq!(s.tracks[1].action.keys.len(), 2);
        assert_eq!(s.tracks[1].action.keys[1].time, 66);
        assert!(s.tracks[1].action.flags & ACT_TICKS != 0);
    }
}

// ───────────────────────────── scene control (impl Game) ─────────────────────────────

use crate::actor::Effects;
use crate::game::{Game, NO_THING};
use ecstatica_formats::fant::NameKind;

/// How a scene is started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// `PlayScene`: ignored once the scene has been started (state bit 2).
    Play,
    /// `RepeatScene`: start unless (once-bit and started and not finished).
    Repeat,
}

impl Game {
    /// Scene data (parsed on first use).
    pub fn scene(&mut self, s: usize) -> Option<Rc<SceneData>> {
        if s >= self.scenes.len() {
            return None;
        }
        if self.scenes[s].is_none() {
            let evs = self.assets.disc.scene_events(s);
            if evs.is_empty() {
                return None;
            }
            let name = self.assets.disc.name(NameKind::Scene, s as i32);
            self.scenes[s] = Some(Rc::new(SceneData::from_events(s, &name, &evs)));
        }
        self.scenes[s].clone()
    }

    pub fn scene_by_name(&self, name: &str) -> Option<usize> {
        self.assets
            .disc
            .names(NameKind::Scene)
            .iter()
            .position(|n| n.eq_ignore_ascii_case(name))
    }

    /// PlayScene / RepeatScene (0x307f3 / 0x3086a): checks, LoadSceneActors 0x320a6 and
    /// StartScene 0x323c6 (docs/re/07 rev 4). Returns whether the scene started.
    pub fn start_scene(&mut self, s: usize, how: Start) -> bool {
        let Some(st) = self.scene_state.get(s).copied() else {
            return false;
        };
        match how {
            Start::Play if st.started => return false,
            Start::Repeat if st.started && !st.finished && st.playing() => return false,
            _ => {}
        }
        let Some(data) = self.scene(s) else {
            return false;
        };
        let enabled: Vec<(usize, Rc<ActionData>)> = data
            .tracks
            .iter()
            .filter(|tr| tr.action.flags & SCRIPT_DISABLED == 0)
            .filter_map(|tr| {
                usize::try_from(tr.thing)
                    .ok()
                    .filter(|&t| self.things.get(t).is_some_and(|x| x.is_some()))
                    .map(|t| (t, tr.action.clone()))
            })
            .collect();
        // ScriptActorsAlive 0x3237f: no enabled script's thing may carry the dead bit
        if enabled
            .iter()
            .any(|(t, _)| self.things[*t].as_ref().is_some_and(|x| x.dead_bit))
        {
            return false;
        }
        // LoadSceneActors 0x320a6: an actor not loaded yet is loaded and InitThing'ed (start
        // code); AddToWorld; the first time it becomes known hp = maxHp = 100 and the start code
        // runs again (docs/re/07 rev 5: twice for a brand-new thing)
        for (t, _) in &enabled {
            let fresh = self.things[*t].as_ref().is_some_and(|x| !x.loaded);
            if fresh {
                let mut code = -1;
                if let Some(x) = self.things[*t].as_mut() {
                    x.loaded = true;
                    x.reset_pose();
                    code = x.codes[2];
                }
                self.sync_rep(*t);
                if code >= 0 {
                    self.exec_code(code as usize, *t);
                }
            }
            self.add_to_world(*t);
            let first = self.things[*t].as_ref().is_some_and(|x| !x.known);
            if first {
                let mut code = -1;
                if let Some(x) = self.things[*t].as_mut() {
                    x.known = true;
                    x.hp = 100;
                    x.full_hp = 100;
                    code = x.codes[2];
                }
                if code >= 0 {
                    self.exec_code(code as usize, *t);
                }
            }
        }
        // StartScene 0x323c6
        {
            let st = &mut self.scene_state[s];
            st.started = true;
            st.finished = false;
            st.running = 0;
            st.plays = st.plays.saturating_add(1);
        }
        let mut started = Vec::new();
        for (t, action) in &enabled {
            let t = *t;
            if let Some(old) = self.things[t].as_ref().and_then(|th| th.scene) {
                if old != s {
                    self.leave_scene(t, old, false);
                }
            }
            let rep = self.things[t].as_ref().map(|x| (x.rep_idx, x.rep.clone()));
            let th = self.things[t].as_mut().expect("checked");
            if action.keys.first().is_some_and(|k| k.time == 0) {
                // "absolute start": ResetActorPose (rep kept), angles 0
                let skel = th.actor.skel.clone();
                let pos = th.actor.pos;
                th.actor = crate::actor::Actor::new(skel);
                th.actor.pos = pos;
                th.actor.ang = [0.0; 3];
                if let Some((r, table)) = rep {
                    th.rep_idx = r;
                    th.rep = table;
                }
            }
            th.actor.start_action(action.clone());
            th.scene = Some(s);
            th.forced = false;
            th.flags |= crate::thing::tflag::DRAWN;
            self.scene_state[s].running += 1;
            started.push(t);
        }
        // AdvanceScript(…, 0): the t = 0 key applies in the same frame
        for &t in &started {
            let mut fx = Effects::default();
            if let Some(th) = self.things[t].as_mut() {
                th.actor.apply_start(&mut fx);
            }
            self.apply_effects(t, fx);
        }
        if self.scene_state[s].running == 0 {
            self.finish_scene(s);
        }
        true
    }

    /// Thing `t` stops running scene `s`'s script; `ended` = the script reached its end.
    pub(crate) fn leave_scene(&mut self, t: usize, s: usize, ended: bool) {
        if let Some(th) = self.things.get_mut(t).and_then(|x| x.as_mut()) {
            if th.scene != Some(s) {
                return;
            }
            th.scene = None;
            if !ended {
                th.actor.run.action = None;
            }
        }
        let Some(st) = self.scene_state.get_mut(s) else {
            return;
        };
        st.running = st.running.saturating_sub(1);
        let last = st.running == 0;
        if ended {
            // free for behaviour; static pose (flags 0x40 | 0x400) — before the end code, which
            // may start a new script on this very thing
            if let Some(th) = self.things.get_mut(t).and_then(|x| x.as_mut()) {
                th.actor.run.action = None;
                th.flags |= crate::thing::tflag::INTERRUPTIBLE | crate::thing::tflag::BACKGROUND;
            }
            if last {
                self.finish_scene(s);
            }
        }
    }

    /// No enabled script still runs (GameFrame 0x1d06e…): state bit 4, end code with no
    /// context thing.
    fn finish_scene(&mut self, s: usize) {
        if let Some(st) = self.scene_state.get_mut(s) {
            st.finished = true;
        }
        if self.end_scene == Some(s) {
            self.end_scene = None;
        }
        let end = self.scene(s).map_or(-1, |d| d.end_code);
        if end >= 0 {
            self.exec_code(end as usize, NO_THING);
        }
    }

    /// `during` codes (PSEUDO_SCENE_2 a) of every scene that is playing, with the hero.
    pub(crate) fn run_during_codes(&mut self) {
        let playing: Vec<usize> = self
            .scene_state
            .iter()
            .enumerate()
            .filter(|(_, s)| s.playing())
            .map(|(i, _)| i)
            .collect();
        for s in playing {
            // every frame while the scene plays, no context thing (docs/re/07 rev 4)
            let c = self.scenes.get(s).cloned().flatten().map_or(-1, |d| d.during_code);
            if c >= 0 && self.scene_state[s].playing() {
                self.exec_code(c as usize, NO_THING);
            }
        }
    }
}
