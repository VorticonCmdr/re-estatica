//! The running game: things, scenes, scripts, camera, rendering, audio and debug aids.
//!
//! Frame order follows GameFrame (docs/re/08): every thing advances its running action or runs
//! its behaviour; then the camera is updated from the hero (or the hero's scene), the code of the
//! hero's section runs (docs/re/05), scene `during` codes run, and everything visible is drawn.
use crate::actor::{ActionData, Actor};
use crate::assets::Assets;
use crate::audio::{soft_clip, Mixer};
use crate::camera::View;
use crate::math::*;
use crate::music::Music;
use crate::raster::{draw_part, draw_triangle, Frame, IView, PartIn, Tables};
use crate::scene::{SceneData, SceneState};
use crate::script::{Compiled, Vm};
use crate::text::Overlay;
use crate::thing::{mode, Thing};
use crate::timestep::{Clock, TICK_HZ};
use crate::world::{self, find_section, find_section_idx, floor_y, CodeBlocks};
use crate::{debug, key, Input, PIXELS, WIDTH};
use ecstatica_formats::fant::{ev, NameKind};
use ecstatica_formats::ChunkKind;
use std::collections::BTreeMap;
use std::rc::Rc;

/// Repertoire slots (docs/re/09-ai-combat.md "Repertoire slot meaning").
pub mod slot {
    /// KP7: hit left.
    pub const HIT_LEFT: i32 = 0;
    pub const FORWARD: i32 = 1;
    /// KP9: hit right swing.
    pub const HIT_RIGHT: i32 = 2;
    pub const TURN_LEFT: i32 = 3;
    /// KP5: dodge.
    pub const DODGE: i32 = 4;
    pub const TURN_RIGHT: i32 = 5;
    pub const BACK: i32 = 7;
    /// Creature attacks (fight mode).
    pub const ATTACK_FIRST: i32 = 9;
    pub const IDLE: i32 = 1000;
    /// Idle picks a random slot in this range (24..=29 while "space" is held).
    pub const IDLE_FIRST: i32 = 18;
    pub const IDLE_FIGHT_FIRST: i32 = 24;
    /// Deaths: face / belly / back (31/32 chosen when hp < 0).
    pub const DEATH: i32 = 30;
    pub const DEATH_BELLY: i32 = 31;
    pub const DEATH_BACK: i32 = 32;
    /// Get hit: face / belly / back (34/35 chosen when struck).
    pub const GET_HIT_FIRST: i32 = 33;
    pub const GET_HIT_BELLY: i32 = 34;
    pub const GET_HIT_BACK: i32 = 35;
    /// Left hand: pick up low / medium / high / nothing / put down (36…40).
    pub const LEFT_HAND: i32 = 36;
    /// Right hand: the same (41…45).
    pub const RIGHT_HAND: i32 = 41;
}

/// The hero's actor slot: `fdinhe` (male) or `dinette` (female, its ADD_THING id is 0 too).
/// The hero *pointer* is [`Game::hero_idx`]: PlayEndScene makes the first script's thing the hero.
pub const HERO: usize = 0;
/// "No thing" context for ExecCode (end / during codes run with thing 0 = none).
pub const NO_THING: usize = usize::MAX;
/// Scene 0, the fixed first scene (docs/re/06 "Startup and scene flow").
pub const START_SCENE: usize = 0;
/// Scene the intro chain ends with (its hero script leaves the hero where player control
/// begins; all `during…` codes of the intro jump here on a key press).
pub const AFTER_INTRO_SCENE: &str = "start";
/// Ticks run by [`Game::new_instant`] after jumping to the end of the intro.
const INSTANT_TICKS: u32 = 120;
/// Game ticks per GameFrame: dt = 3 × elapsed BIOS ticks (docs/re/04 "Time base"); the engine runs
/// one frame per BIOS tick, i.e. always dt = 3 (dt = 0 after a view / scene load).
pub const FRAME_DT: u32 = 3;
/// The dummy camera used when no view is loaded (docs/re/01).
pub(crate) const DUMMY_CAMERA: ecstatica_formats::fant::Camera = ecstatica_formats::fant::Camera {
    x: 0,
    y: -400,
    z: 0x800,
    ax: 0,
    ay: -32768,
    az: 0,
    f: 0x400,
};

/// The hero's movement mode (sneak / walk / run, the F1–F4 / F5–F8 / F9–F12 groups).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveMode {
    Sneak,
    Walk,
    Run,
}

/// Debug overlay pages (Esc+F1 cycles).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Off,
    Info,
    Keywords,
    Scenes,
}

/// Per-tick timing for the performance report.
#[derive(Clone, Copy, Debug, Default)]
pub struct Perf {
    pub things_updated: u32,
    pub things_drawn: u32,
    /// Pixels written by things in the last frame.
    pub pixels_drawn: u32,
    /// Parts of the drawn things (ActivatedBelow).
    pub parts_active: u32,
}

pub struct Game {
    /// Optional enhancements (all off = bit-exact original). See [`crate::enhance`].
    pub enhance: crate::enhance::Enhancements,
    pub(crate) frame: Vec<u32>,
    /// Enhanced renderer state (used only when a graphics enhancement is on).
    pub enh: crate::enhanced::EnhState,
    pub fb: Frame,
    pub assets: Assets,
    /// Things by actor slot (`None` = empty slot / no parts).
    pub things: Vec<Option<Thing>>,
    pub(crate) actions: BTreeMap<i32, Option<Rc<ActionData>>>,
    pub(crate) reps: BTreeMap<i32, Rc<Vec<i32>>>,
    pub(crate) scenes: Vec<Option<Rc<SceneData>>>,
    pub scene_state: Vec<SceneState>,
    pub(crate) codes: Rc<Vec<Compiled>>,
    pub(crate) code_blocks: Vec<CodeBlocks>,
    /// Code slots that exist in the archive (codes[i] != 0 in the original).
    pub(crate) code_present: Vec<bool>,
    pub vm: Vm,
    /// Working section heights (+7), rewritten by MapAreaHeight.
    pub(crate) heights: Vec<u8>,
    /// Section visibility bits of the current view (view trailer, docs/re/01).
    pub(crate) vis: Vec<u16>,
    /// Per camera: BIOS tick when it was last active (+0x16).
    pub(crate) cam_stamp: Vec<i64>,
    pub cam: usize,
    pub view: View,
    /// Integer camera used by the rasterisers.
    pub iview: IView,
    pub(crate) clock: Clock,
    pub(crate) keys: u32,
    pub(crate) prev_keys: u32,
    pub page: Page,
    pub depth_view: bool,
    pub(crate) mixer: Mixer,
    pub music: Music,
    pub(crate) rng: u32,
    cam_list: Vec<usize>,
    fps: f32,
    pub last_sounds: Vec<i32>,
    pub cuts: u32,
    /// The next GameFrame runs with dt = 0 ([0x454ee]: set by view loads, scene loads, menus).
    pub(crate) zero_dt: bool,
    /// dt of the GameFrame being run (game ticks).
    pub(crate) dt: u32,
    /// Keyboard chord fallbacks for shells without a keypad (off by default, see
    /// [`Game::set_key_chords`]).
    pub(crate) chords: bool,
    /// Keys seen since the last GameFrame.
    pub(crate) key_latch: u32,
    /// The current view was selected without a view load (after loading an original saved
    /// game): the next UpdateCameraFromHero performs the load (swap out / in).
    pub(crate) view_pending: bool,
    pub overlay: Overlay,
    pub(crate) font: crate::text::Font,
    /// Graphics decoded from GRAPHICS/*.RAW (by lower-case name).
    pub(crate) graphics: BTreeMap<String, Option<crate::text::Graphic>>,
    /// Event types met in actions/scenes without a handler (type → count).
    pub unhandled_events: BTreeMap<i16, u64>,
    /// INTERACT kinds without an implementation (kind → count).
    pub unhandled_interacts: BTreeMap<i32, u64>,
    /// The hero pointer [0x452a4] (thing index).
    pub hero_idx: usize,
    /// Female hero chosen ([0x45304]).
    pub female: bool,
    /// World list [0xb86ec] in list order (AddToWorld inserts at the head).
    pub(crate) world_list: Vec<usize>,
    /// `now / 100` at the last regeneration.
    pub(crate) regen_epoch: u64,
    /// SPACE held ([0x44d79]: fight stands for every thing's idle).
    pub(crate) space_held: bool,
    /// The rest of the frame is aborted ([0x45291], PlayEndScene).
    pub(crate) aborted: bool,
    /// ForceEscapeKey ran: open the main menu at the end of the frame.
    pub(crate) menu_requested: bool,
    /// QuitToDos ran / no ending scene: go to the title screen.
    pub(crate) title_requested: bool,
    /// Combat / object counters.
    pub stats: crate::combat::Stats,
    /// Things that targeted the hero within the approach range (name → frames).
    pub encountered: BTreeMap<String, u64>,
    /// User options (music, effects, subtitles, language, detail).
    pub(crate) options: crate::menu::Options,
    /// Front end: main menu / requesters / title screen.
    pub(crate) front: crate::menu::Front,
    /// Saved-game slots (provided by the shell; in-memory by default).
    pub(crate) store: Box<dyn crate::save::SaveStore>,
    /// Tune the scripts asked for last (restarted when music is switched back on).
    pub(crate) wanted_tune: Option<i32>,
    /// Palette indices of the last game frame (thumbnail for saved games).
    pub(crate) snapshot: Vec<u8>,
    /// Save-slot descriptions and thumbnails shown by the requesters.
    pub(crate) slot_cache: Vec<Option<(String, Vec<u8>)>>,
    /// Subtitle language: None = English (script text), Some(lines by code name).
    pub(crate) translation: Option<BTreeMap<String, Vec<String>>>,
    pub perf: Perf,
    /// Ending scene playing (PlayEndScene / hero death): its camera is used.
    pub(crate) end_scene: Option<usize>,
    /// Recent scene starts by scripts: (tick, scene, code) — debug.
    pub scene_log: Vec<(u64, usize, usize)>,
    /// Codes with a parse table: index → name.
    pub(crate) code_names: Vec<String>,
    /// ModernMovement: the latched screen-direction mapping (see [`crate::behave::modern`]).
    pub modern: crate::behave::Modern,
}

impl Game {
    /// Boot like the original: world reset, scene 0 "Start_scene", hero in player mode once the
    /// intro's scripts end. Any key (Esc/Enter…) skips the intro (the scenes' own `during…` codes).
    pub fn new(iso: Vec<u8>) -> Result<Self, String> {
        let mut g = Game::load(iso)?;
        g.new_game(START_SCENE);
        g.render();
        Ok(g)
    }

    /// Debug start: boot, jump straight to the end of the intro (as a key press would) and run
    /// until player control — the state milestone 1 started in.
    pub fn new_instant(iso: Vec<u8>) -> Result<Self, String> {
        let mut g = Game::load(iso)?;
        g.new_game(START_SCENE);
        g.skip_intro();
        g.render();
        Ok(g)
    }

    fn load(iso: Vec<u8>) -> Result<Self, String> {
        if iso.len() < 17 * 2048
            || iso.get(16 * 2048 + 1..16 * 2048 + 6) != Some(b"CD001".as_slice())
        {
            return Err("not an ISO-9660 image".into());
        }
        let assets = Assets::new(iso)?;
        let n_actors = assets.disc.names(NameKind::Actor).len().max(ChunkKind::Actor.slots().1);
        let mut things: Vec<Option<Thing>> = Vec::with_capacity(n_actors);
        for i in 0..n_actors {
            let events = assets.disc.actor_events(i);
            let t = if events.is_empty() {
                None
            } else {
                let name = assets.disc.name(NameKind::Actor, i as i32);
                Thing::from_events(i, &name, &events)
            };
            things.push(t);
        }
        if things.first().is_none_or(|t| t.is_none()) {
            return Err("hero actor (slot 0) missing from the archive".into());
        }
        // codes by name index
        let n_codes = assets
            .disc
            .main
            .codes
            .iter()
            .map(|c| c.name_idx.max(0) as usize + 1)
            .max()
            .unwrap_or(0)
            .max(assets.disc.names(NameKind::Code).len());
        let mut codes = vec![Compiled::default(); n_codes];
        let mut code_blocks = vec![CodeBlocks::default(); n_codes];
        let mut code_present = vec![false; n_codes];
        for c in &assets.disc.main.codes {
            if let Ok(i) = usize::try_from(c.name_idx) {
                if i < n_codes {
                    code_present[i] = true;
                    codes[i] = Compiled::from_code(c);
                    code_blocks[i] = CodeBlocks::scan(&c.tokens);
                }
            }
        }
        let code_names = (0..n_codes)
            .map(|i| assets.disc.name(NameKind::Code, i as i32))
            .collect();
        let n_scenes = ChunkKind::Scene
            .slots()
            .1
            .max(assets.disc.names(NameKind::Scene).len());
        let w = assets.world();
        let heights = (0..w.section_count)
            .map(|i| w.section(i).map_or(0, |r| r.height()))
            .collect();
        let n_cams = w.cameras.len();
        let mut cam_list: Vec<usize> = (1..w.cameras.len())
            .filter(|&c| {
                c < 256 && assets.has_view(c) && !world::camera_sectors(w, c as u8).is_empty()
            })
            .collect();
        cam_list.sort_unstable();
        // the 6×8 text font lives in the game executable on the disc (never shipped with the engine)
        let font = ["ECST8MEG.EXE", "ECST4MEG.EXE"]
            .iter()
            .find_map(|n| assets.disc.iso.file(n).and_then(crate::text::Font::from_exe))
            .unwrap_or_default();
        Ok(Game {
            enhance: Default::default(),
            frame: vec![0xff00_0000; PIXELS],
            enh: Default::default(),
            fb: Frame::new(),
            assets,
            things,
            actions: BTreeMap::new(),
            reps: BTreeMap::new(),
            scenes: vec![None; n_scenes],
            scene_state: vec![SceneState::default(); n_scenes],
            codes: Rc::new(codes),
            code_blocks,
            code_present,
            vm: Vm::default(),
            heights,
            vis: Vec::new(),
            cam_stamp: vec![0; n_cams],
            cam: 0,
            view: View::from_camera(&DUMMY_CAMERA),
            iview: IView::from_camera(&DUMMY_CAMERA),
            clock: Clock::default(),
            keys: 0,
            prev_keys: 0,
            page: Page::Off,
            depth_view: false,
            mixer: Mixer::new(),
            music: Music::default(),
            // Watcom rand state 1 at program start, never reseeded (docs/re/09 rev 6)
            rng: 1,
            cam_list,
            fps: 0.0,
            last_sounds: Vec::new(),
            cuts: 0,
            zero_dt: false,
            dt: FRAME_DT,
            chords: false,
            key_latch: 0,
            view_pending: false,
            overlay: Overlay::default(),
            font,
            graphics: BTreeMap::new(),
            unhandled_events: BTreeMap::new(),
            unhandled_interacts: BTreeMap::new(),
            hero_idx: HERO,
            female: false,
            world_list: Vec::new(),
            regen_epoch: 0,
            space_held: false,
            aborted: false,
            menu_requested: false,
            title_requested: false,
            stats: crate::combat::Stats::default(),
            encountered: BTreeMap::new(),
            options: crate::menu::Options::default(),
            front: crate::menu::Front::default(),
            store: Box::new(crate::save::MemoryStore::default()),
            wanted_tune: None,
            snapshot: vec![0; PIXELS],
            slot_cache: Vec::new(),
            translation: None,
            perf: Perf::default(),
            end_scene: None,
            scene_log: Vec::new(),
            code_names,
            modern: Default::default(),
        })
    }

    /// NewGame(scene) 0x23581: load the hero actor (`fdinhe`, or `dinette` for the female game,
    /// both thing 0), reset the world, mark the hero, start `scene`, hero → player mode.
    pub fn new_game(&mut self, scene: usize) {
        self.load_hero_actor();
        self.hero_idx = HERO;
        self.reset_world();
        if let Some(h) = self.hero_thing_mut() {
            h.known = true;
        }
        self.add_to_world(HERO);
        self.start_scene(scene, crate::scene::Start::Play);
        if let Some(h) = self.hero_thing_mut() {
            h.mode = mode::PLAYER;
        }
        self.update_camera();
    }

    /// Start a new game as the female (`true`) or male hero: NewGame(0) with the intro.
    pub fn start_new_game(&mut self, female: bool) {
        self.female = female;
        self.front = crate::menu::Front::default();
        self.new_game(START_SCENE);
    }

    /// NewGame: unload the old hero actor and load `actors\fdinhe.fan` / `actors\dinette.fan`
    /// (archive actor chunk 0 / 1; both carry ADD_THING id 0).
    fn load_hero_actor(&mut self) {
        let chunk = usize::from(self.female);
        let events = self.assets.disc.actor_events(chunk);
        let name = self.assets.disc.name(NameKind::Actor, chunk as i32);
        if let Some(t) = Thing::from_events(HERO, &name, &events) {
            if let Some(slot) = self.things.get_mut(HERO) {
                *slot = Some(t);
            }
        }
    }

    /// ResetWorld 0x234a1: world list emptied, scene states cleared, per-thing known/dead bits
    /// cleared, InitThing (with its start code) for every loaded thing, subtitles cleared, cameras'
    /// lastActive = now − 1000000, working heights restored. Engine simplification: every thing
    /// but the hero becomes "not loaded" again (as at program start) and sits at (0,0,0), so a new
    /// game does not depend on the previous one (the original keeps stale actors loaded; scenes
    /// re-place them at their first key either way).
    pub(crate) fn reset_world(&mut self) {
        let w = self.assets.world();
        self.heights = (0..w.section_count)
            .map(|i| w.section(i).map_or(0, |r| r.height()))
            .collect();
        self.scene_state.iter_mut().for_each(|s| *s = SceneState::default());
        self.overlay = Overlay::default();
        self.music.stop();
        self.wanted_tune = None;
        self.mixer = Mixer::new();
        self.end_scene = None;
        self.world_list.clear();
        let now = self.bios_ticks() as i64;
        self.cam_stamp.iter_mut().for_each(|s| *s = now - 1_000_000);
        for i in 0..self.things.len() {
            let hero = i == self.hero_idx;
            if let Some(t) = self.things[i].as_mut() {
                t.reset_pose();
                // only the hero is loaded at NewGame; scenes load everything else (docs/re/07 rev 5)
                t.loaded = hero;
                t.known = false;
                t.dead_bit = false;
                t.left_world = None;
                t.pose_source = 0;
                let r = t.rep_idx;
                let table = self.rep_table(r);
                if let Some(t) = self.things[i].as_mut() {
                    t.rep = table;
                }
            }
        }
        // InitThing (with its start code) for every loaded thing
        for i in 0..self.things.len() {
            let code = self.things[i].as_ref().filter(|t| t.loaded).map_or(-1, |t| t.codes[2]);
            if code >= 0 {
                self.vm.new_frame();
                self.exec_code(code as usize, i);
            }
        }
        // (codes 0–4 "Backgrounds…" are editor-only background renders: never run, docs/re/06)
        self.vm.new_frame();
    }

    /// AddToWorld 0x1b5f6: flags |= 9 (in world, active); the world list grows at the head
    /// (inferred from the list order in the live dumps: the hero, added first by NewGame, is last).
    /// A thing entering the world loses its running action and "bumped" timer (0x1b5f6 zeroes ai,
    /// repPtr and +0x132); one already in the list keeps them.
    pub(crate) fn add_to_world(&mut self, i: usize) {
        let fresh = !self.world_list.contains(&i);
        if let Some(t) = self.things.get_mut(i).and_then(|t| t.as_mut()) {
            t.flags |= crate::thing::tflag::IN_WORLD | crate::thing::tflag::DRAWN;
            if fresh {
                if t.scene.is_none() {
                    t.actor.run.action = None;
                    t.forced = false;
                }
                t.bump = 0;
                self.world_list.insert(0, i);
            }
        }
    }

    /// RemoveFromWorld 0x1b64c (+0x114 = now − 1); releases what its parts hold.
    pub(crate) fn remove_from_world(&mut self, i: usize) {
        let now = self.bios_ticks();
        for t in self.things.iter_mut().flatten() {
            if t.held_by.is_some_and(|(h, _)| h == i) {
                t.release();
            }
        }
        if let Some(t) = self.things.get_mut(i).and_then(|t| t.as_mut()) {
            t.flags &= !(crate::thing::tflag::IN_WORLD | crate::thing::tflag::DRAWN);
            t.left_world = Some(now.saturating_sub(1));
        }
        self.world_list.retain(|&w| w != i);
    }

    /// Things in the world in world-list order (things flagged in-world but missing from the
    /// list — debug placement — follow in index order).
    pub fn world_order(&self) -> Vec<usize> {
        let mut out: Vec<usize> = self
            .world_list
            .iter()
            .copied()
            .filter(|&i| self.things.get(i).and_then(|t| t.as_ref()).is_some_and(|t| t.in_world()))
            .collect();
        for (i, t) in self.things.iter().enumerate() {
            if t.as_ref().is_some_and(|t| t.in_world()) && !out.contains(&i) {
                out.push(i);
            }
        }
        out
    }

    /// SwapOut / SwapIn at a view load (0x2ed43 loops, docs/re/07 rev 4/5, 09 rev 6), only for
    /// "known" things. SwapOut 0x2f460: not held, not the hero, no flag-2 script and its section
    /// not visible in the new view → detach what it holds, clear flag 8; live wanderers (flag 2)
    /// and dying things (mode 5) stay in the world, everyone else leaves it. SwapIn 0x2f55d: a
    /// loaded thing that is not held and is the hero, plays a flag-2 script or stands in a
    /// visible section gets flag 8 and is (re)added to the world. A thing keeps its pose while out
    /// of the world, so the original's pose replay is not needed.
    fn swap_things(&mut self) {
        use crate::thing::tflag;
        let scripted = |t: &Thing| t.actor.run.action.as_ref().is_some_and(|a| a.flags & crate::actor::ACT_TICKS != 0);
        // SwapOut
        for i in 0..self.things.len() {
            let Some(t) = self.things[i].as_ref() else {
                continue;
            };
            if !t.known || i == self.hero_idx || !t.in_world() || t.held_by.is_some() || scripted(t) {
                continue;
            }
            if self.position_visible(t.actor.pos) {
                continue;
            }
            let keep = (t.flags & tflag::FLAG2 != 0 && t.mode != mode::DEAD) || t.mode == mode::DYING;
            for o in self.things.iter_mut().flatten() {
                if o.held_by.is_some_and(|(h, _)| h == i) {
                    o.release();
                }
            }
            if let Some(t) = self.things[i].as_mut() {
                t.flags &= !tflag::DRAWN;
            }
            if !keep {
                self.remove_from_world(i);
            }
        }
        // SwapIn
        for i in 0..self.things.len() {
            let Some(t) = self.things[i].as_ref() else {
                continue;
            };
            if !t.known || !t.loaded || t.held_by.is_some() {
                continue;
            }
            if i == self.hero_idx || scripted(t) || self.position_visible(t.actor.pos) {
                self.add_to_world(i);
            }
        }
    }

    /// ForgetDistant 0x2fbdf (every frame before the thing loop): wanderers (flag 2) and flag-0x4000
    /// things that are not drawn (flag 8), not dying / dead, not in a scene script and more than
    /// 5120 units from the hero leave the world and are forgotten (known bit cleared).
    pub(crate) fn forget_distant(&mut self) {
        use crate::thing::tflag;
        let Some(hp) = self.hero_thing().map(|h| h.actor.pos) else {
            return;
        };
        for i in self.world_order() {
            if i == self.hero_idx {
                continue;
            }
            let Some(t) = self.things[i].as_ref() else { continue };
            if t.flags & (tflag::FLAG2 | tflag::FORGETTABLE) == 0
                || t.flags & tflag::DRAWN != 0
                || matches!(t.mode, mode::DEAD | mode::DYING)
                || t.actor.run.action.as_ref().is_some_and(|a| a.flags & crate::actor::ACT_TICKS != 0)
            {
                continue;
            }
            let (dx, dz) = (t.actor.pos[0] - hp[0], t.actor.pos[2] - hp[2]);
            if (dx * dx + dz * dz).sqrt() <= 5120.0 {
                continue;
            }
            self.remove_from_world(i);
            if let Some(t) = self.things[i].as_mut() {
                t.known = false;
            }
        }
    }

    /// Is the floor section under `p` flagged in the current view's visibility trailer?
    pub fn position_visible(&self, p: V3) -> bool {
        find_section_idx(self.assets.world(), p[0], p[1] - 64.0, p[2]).is_some_and(|s| self.section_visible(s))
    }

    /// Jump to the end of the intro (what a key press during the intro does) and run until the
    /// hero has control.
    pub fn skip_intro(&mut self) {
        if let Some(s) = self.scene_by_name(AFTER_INTRO_SCENE) {
            self.start_scene(s, crate::scene::Start::Repeat);
        }
        for _ in 0..INSTANT_TICKS {
            self.step(0);
            if self.hero_has_control() && !self.zero_dt && self.clock.ticks.is_multiple_of(FRAME_DT as u64) {
                break;
            }
        }
    }

    /// Is the intro chain playing (the hero in a scene before scene `start` was reached)?
    pub fn intro_playing(&self) -> bool {
        let Some(start) = self.scene_by_name(AFTER_INTRO_SCENE) else {
            return false;
        };
        self.hero_idx == HERO
            && self.hero_thing().is_some_and(|h| h.in_scene())
            && !self.scene_state.get(start).is_some_and(|s| s.started)
    }

    /// Esc / Enter while the intro plays: jump to its last scene, as the intro scenes' own
    /// `during…` codes do on a keypad / space press. Engine convenience: in the original Esc
    /// opens the menu here too (docs/re/08); during play Esc opens the menu (`menu.rs`).
    fn escape_intro(&mut self) {
        let Some(start) = self.scene_by_name(AFTER_INTRO_SCENE) else {
            return;
        };
        if self.intro_playing() {
            self.start_scene(start, crate::scene::Start::Repeat);
        }
    }

    pub fn hero_thing(&self) -> Option<&Thing> {
        self.things.get(self.hero_idx).and_then(|t| t.as_ref())
    }

    pub fn hero_thing_mut(&mut self) -> Option<&mut Thing> {
        let h = self.hero_idx;
        self.things.get_mut(h).and_then(|t| t.as_mut())
    }

    /// The hero's actor (position, angles, running action).
    pub fn hero(&self) -> &Actor {
        match self.hero_thing() {
            Some(t) => &t.actor,
            // slot 0 is checked in `load`; hero_idx is only ever set to existing things
            None => &self.things[HERO].as_ref().expect("hero").actor,
        }
    }

    pub fn hero_mut(&mut self) -> &mut Actor {
        if self.hero_thing().is_none() {
            self.hero_idx = HERO;
        }
        let h = self.hero_idx;
        &mut self.things[h].as_mut().expect("hero").actor
    }

    /// Is the player steering the hero (not in a scene, not in a forced action)?
    pub fn hero_has_control(&self) -> bool {
        self.hero_thing()
            .is_some_and(|h| h.mode == mode::PLAYER && !h.in_scene() && !h.forced)
    }

    pub(crate) fn action(&mut self, idx: i32) -> Option<Rc<ActionData>> {
        load_action(&self.assets, &mut self.actions, idx)
    }

    pub(crate) fn rep_table(&mut self, idx: i32) -> Rc<Vec<i32>> {
        if idx < 0 {
            return Rc::new(Vec::new());
        }
        if let Some(r) = self.reps.get(&idx) {
            return r.clone();
        }
        let r = Rc::new(load_rep(&self.assets, idx as usize));
        self.reps.insert(idx, r.clone());
        r
    }

    /// BIOS ticks since boot (global time [0x47b60]).
    pub fn bios_ticks(&self) -> u64 {
        self.clock.ticks / 3
    }

    /// One game tick of time; every [`FRAME_DT`]-th tick (one BIOS tick) runs a GameFrame.
    /// Keys held at any tick since the last frame count for the next frame, so a tap shorter
    /// than a BIOS tick is not lost (the original's ISR flags stay set until the key's break code).
    pub(crate) fn step(&mut self, keys: u32) {
        self.clock.ticks += 1;
        self.key_latch |= keys;
        if self.clock.ticks.is_multiple_of(FRAME_DT as u64) {
            let k = std::mem::take(&mut self.key_latch) | keys;
            self.game_frame(k);
        }
    }

    /// GameFrame 0x1cf59 with dt = 3, or dt = 0 for the frame after a view / scene load (the
    /// original runs that frame too, with dt = 0: docs/re/04 "Time base", 05 "View cut").
    pub(crate) fn game_frame(&mut self, keys: u32) {
        self.keys = keys;
        self.dt = if std::mem::take(&mut self.zero_dt) { 0 } else { FRAME_DT };
        // presentation only (SmoothAnimation / SplineInterpolation knot recorders)
        self.anim_begin_frame();
        self.aborted = false;
        // SPACE switches every thing's idle set to the fight stands ([0x44d79])
        self.space_held = keys & key::ACTION1 != 0;
        self.vm.new_frame();
        self.regenerate();
        self.forget_distant();
        self.update_things(keys);
        if !self.aborted {
            self.after_things();
        }
        self.end_of_frame();
        self.anim_end_frame();
    }

    /// The rest of GameFrame after the thing loop: held things, camera, section code, scene
    /// `during` codes, subtitle expiry, camera stamps, game-over check.
    fn after_things(&mut self) {
        for i in 0..self.things.len() {
            if self.things[i].as_ref().is_some_and(|t| t.held_by.is_some()) {
                self.place_held_thing(i);
            }
        }
        let prev_cam = self.cam;
        // 0x16a34 (docs/re/07 rev 5): while the hero's running action has flag 2 (a scene
        // script, also on the frame it finished) only the scene camera is set — no
        // UpdateCameraFromHero and no section code; the section code is also skipped for a dead
        // hero (0x2edb9)
        let scripted = self
            .hero_thing()
            .is_some_and(|h| h.actor.run.action.as_ref().is_some_and(|a| a.flags & crate::actor::ACT_TICKS != 0));
        self.update_camera();
        let hp = self.hero().pos;
        let sec = find_section(self.assets.world(), hp[0], hp[1], hp[2]);
        let dead = self.hero_thing().is_some_and(|h| h.mode == mode::DEAD);
        if let Some(c) = sec.as_ref().and_then(world::section_code).filter(|_| !scripted && !dead) {
            let h = self.hero_idx;
            self.exec_code(c, h);
        }
        if self.aborted {
            return;
        }
        self.run_during_codes();
        if self.aborted {
            return;
        }
        self.overlay.expire(self.bios_ticks());
        // camera "last active" stamp (0x16ac3) after the section code (CameraWasOff reads it)
        let now = self.bios_ticks() as i64;
        if let Some(s) = self.cam_stamp.get_mut(self.cam) {
            *s = now;
        }
        if prev_cam != self.cam {
            if let Some(s) = self.cam_stamp.get_mut(prev_cam) {
                *s = now;
            }
        }
        self.check_hero_death();
    }

    /// Requests raised during the frame: ForceEscapeKey opens the main menu, QuitToDos goes to
    /// the title screen.
    fn end_of_frame(&mut self) {
        if self.title_requested {
            self.title_requested = false;
            self.menu_requested = false;
            self.go_to_title();
        } else if self.menu_requested {
            self.menu_requested = false;
            self.open_menu();
        }
    }

    /// UpdateCameraFromHero (0x2ee1d), or the scene camera while the hero runs a scene script
    /// (0x2eb8f / 0x16aa9).
    pub(crate) fn update_camera(&mut self) {
        let scene_cam = self
            .hero_thing()
            .and_then(|h| h.scene)
            .and_then(|s| self.scenes.get(s).cloned().flatten())
            .map(|s| s.camera);
        if let Some(c) = scene_cam {
            let c = usize::try_from(c).unwrap_or(0);
            if c == 0 || !self.assets.has_view(c) {
                if self.cam != 0 {
                    self.set_camera(0);
                }
            } else if c != self.cam {
                self.set_camera(c);
            }
            return;
        }
        let p = self.hero().pos;
        let Some(r) = find_section(self.assets.world(), p[0], p[1], p[2]) else {
            return;
        };
        let c = r.camera() as usize;
        if c > 0 && (c != self.cam || self.view_pending) && self.assets.has_view(c) {
            self.set_camera(c);
        }
    }

    pub fn set_camera(&mut self, c: usize) {
        let cam = if c == 0 {
            Some(DUMMY_CAMERA)
        } else {
            self.assets.world().cameras.get(c).copied()
        };
        if let Some(cam) = cam {
            self.view = View::from_camera(&cam);
            self.iview = IView::from_camera(&cam);
            let pending = std::mem::take(&mut self.view_pending);
            if self.cam != c || pending {
                self.cuts += 1;
                self.zero_dt = true;
                // PutGraphic pixels live only in the background page, which every LoadView
                // rebuilds from the view picture (docs/re/07 rev 6): they vanish (the slot stays
                // allocated in the original; a later ClearGraphic of it is harmless here too)
                self.overlay.graphics.clear();
                // subtitles are erased when a view is loaded (docs/re/10)
                self.overlay.clear_subtitles();
            }
            let changed = self.cam != c || pending;
            self.cam = c;
            self.vis = self.assets.view(c).map(|v| v.vis.clone()).unwrap_or_default();
            if changed {
                self.swap_things();
            }
        }
    }

    /// Put the hero into the area covered by camera `c` and cut to it (debug).
    pub fn teleport_to_camera(&mut self, c: usize) {
        let w = self.assets.world();
        let secs = world::camera_sectors(w, c as u8);
        if secs.is_empty() {
            return;
        }
        let (mut sx, mut sz) = (0.0, 0.0);
        for (col, row, _) in &secs {
            sx += *col as f32;
            sz += *row as f32;
        }
        sx /= secs.len() as f32;
        sz /= secs.len() as f32;
        let mut order: Vec<&(usize, usize, ecstatica_formats::fant::SectionRecord)> =
            secs.iter().collect();
        order.sort_by(|a, b| {
            let da = (a.0 as f32 - sx).powi(2) + (a.1 as f32 - sz).powi(2);
            let db = (b.0 as f32 - sx).powi(2) + (b.1 as f32 - sz).powi(2);
            da.total_cmp(&db)
        });
        // Prefer a spot where FindSection itself resolves to this camera, so the cut sticks.
        let best = order
            .iter()
            .find(|(col, row, rec)| {
                let (x, z) = world::sector_centre(*col, *row);
                find_section(w, x, floor_y(rec), z)
                    .is_some_and(|r| r.camera() as usize == c && !world::is_blocking(&r))
            })
            .or(order.first())
            .map(|r| **r);
        let Some((col, row, rec)) = best else { return };
        let (x, z) = world::sector_centre(col, row);
        let yaw = w.cameras.get(c).map(|cam| {
            // Face across the camera's view so the walk is seen in profile.
            let f = View::from_camera(cam).forward_xz();
            atan2_16(f[0], f[1]) + 16384.0
        });
        self.release_hero();
        let h = self.hero_mut();
        h.pos = [x, floor_y(&rec), z];
        if let Some(yaw) = yaw {
            h.ang = [0.0, yaw, 0.0];
        }
        self.set_camera(c);
    }

    /// Take the hero out of any scene / forced action (debug placement).
    fn release_hero(&mut self) {
        let scene = self.hero_thing().and_then(|h| h.scene);
        if let Some(s) = scene {
            let h = self.hero_idx;
            self.leave_scene(h, s, false);
        }
        if let Some(h) = self.hero_thing_mut() {
            h.forced = false;
            h.release();
            h.mode = mode::PLAYER;
        }
    }

    /// Debug / reference comparison: put the hero at `pos` with yaw `yaw` (16-bit), cut to view `cam`,
    /// and optionally run repertoire action `action` (absolute action index) up to fraction `t`.
    pub fn place_hero(&mut self, cam: usize, pos: V3, yaw: f32, action: Option<i32>, t: u32) {
        self.release_hero();
        {
            let h = self.hero_mut();
            h.pos = pos;
            h.ang = [0.0, yaw, 0.0];
        }
        self.set_camera(cam);
        if let Some(a) = action.and_then(|a| self.action(a)) {
            // run one full cycle first so the pose does not blend from the rest pose, then go to t
            let dur = a.duration;
            let h = self.hero_mut();
            h.start_action(a.clone());
            let mut fx = crate::actor::Effects::default();
            let mut look = |_: i32| None;
            h.advance(dur.saturating_sub(1), &mut look, &mut fx);
            h.start_action(a);
            h.advance(((t as u64 * dur as u64) >> 16) as u32, &mut look, &mut fx);
            h.pos = pos;
            h.ang = [0.0, yaw, 0.0];
        }
        self.render();
    }

    /// (slot, action index, duration) of the hero's current then the `f_run` (8) repertoire.
    pub fn repertoire(&mut self) -> Vec<(usize, i32, u32)> {
        let walk = self.hero_thing().map(|h| h.rep.clone()).unwrap_or_default();
        let run = self.rep_table(8);
        let mut rep: Vec<i32> = walk.to_vec();
        rep.extend(run.iter().copied());
        let n = walk.len();
        rep.iter()
            .enumerate()
            .filter_map(|(s, &a)| {
                self.action(a)
                    .map(|d| (if s >= n { s - n } else { s }, a, d.duration))
            })
            .collect()
    }

    fn cycle_camera(&mut self, dir: i32) {
        if self.cam_list.is_empty() {
            return;
        }
        let i = self
            .cam_list
            .iter()
            .position(|&c| c >= self.cam)
            .unwrap_or(0) as i32;
        let i = if self.cam_list.get(i as usize) == Some(&self.cam) {
            i + dir
        } else if dir > 0 {
            i
        } else {
            i - 1
        };
        let n = self.cam_list.len() as i32;
        let c = self.cam_list[i.rem_euclid(n) as usize];
        self.teleport_to_camera(c);
    }

    /// Play sound `idx` at `gain` (0..1), panned by the screen position of `at`.
    /// `emitter` (thing, part, full-audibility gain) is used only by positional audio.
    pub(crate) fn play_sound_at(&mut self, idx: i32, gain: f32, at: V3, emitter: Option<crate::audio::Emitter>) {
        self.last_sounds.push(idx);
        if self.last_sounds.len() > 8 {
            self.last_sounds.remove(0);
        }
        if idx < 0 || gain <= 0.0 {
            return;
        }
        let pan = self
            .view
            .project(at)
            .map_or(0.0, |p| ((p[0] - 160.0) / 200.0).clamp(-1.0, 1.0));
        if let Some(s) = self.assets.sound(idx as usize) {
            self.mixer.play_from(s, gain, pan, emitter);
        }
    }

    // ── platform API ──

    pub fn tick(&mut self, input: Input, dt_ms: u32) {
        let keys = input.keys;
        let pressed = keys & !self.prev_keys;
        self.prev_keys = keys;
        if dt_ms > 0 {
            let inst = 1000.0 / dt_ms.min(1000) as f32;
            self.fps = if self.fps == 0.0 {
                inst
            } else {
                self.fps * 0.95 + inst * 0.05
            };
        }
        // Debug functions are on Esc + F-key chords (the plain F-keys are the game's).
        let fkeys = (keys >> 12) & 0xfff;
        let fpressed = (pressed >> 12) & 0xfff;
        let chord = keys & key::ESCAPE != 0;
        // something changed the picture outside GameFrames (debug chords, intro skip, F-key codes)
        let mut acted = true;
        if chord && fpressed != 0 {
            self.debug_chord(fpressed);
        } else if self.front.active() {
            // menu / title: the game is paused (dt = 0 in the original)
            self.front_keys(keys, pressed);
            self.render();
            return;
        } else if pressed & key::ESCAPE != 0 && fkeys == 0 {
            if self.intro_playing() {
                self.escape_intro();
            } else {
                // Esc (one-shot [0xb86a3]) opens requester 40, the main menu (docs/re/10)
                self.open_menu();
                self.render();
                return;
            }
        } else if pressed & key::ENTER != 0 && fkeys == 0 {
            self.escape_intro();
        } else if fpressed != 0 && self.hero_has_control() {
            // F1–F4 / F5–F8 / F9–F12 run codes Key_F1_4 / Key_F5_8 / Key_F9_12 with the hero (0x1247f)
            let code = if fpressed & 0x00f != 0 {
                5
            } else if fpressed & 0x0f0 != 0 {
                6
            } else {
                7
            };
            self.vm.new_frame();
            let h = self.hero_idx;
            self.exec_code(code, h);
        } else {
            acted = false;
        }
        let frame0 = self.clock.ticks / FRAME_DT as u64;
        let n = self.clock.advance(dt_ms);
        // game keys without the F-keys (those are edge-triggered above)
        let game_keys = keys & !(0xfff << 12);
        for _ in 0..n {
            self.step(game_keys);
            if self.front.active() {
                // the rest of the elapsed time is dropped (the menu pauses the game)
                break;
            }
        }
        // Draw only when the picture can have changed: after GameFrames (or other state
        // changes), or every call while SmoothAnimation interpolates between GameFrames.
        let ran = self.clock.ticks / FRAME_DT as u64 != frame0;
        if ran || acted || dt_ms == 0 || self.enh.rendered != Some(self.enhance) || self.enh.rendered_cuts != self.cuts {
            self.enh.anim.in_tick = ran && !acted;
            self.render();
            self.enh.anim.in_tick = false;
        } else if self.enhance.smooth_animation > 0 {
            self.present_frame();
        }
    }

    /// The hero's movement mode as the F-key groups set it (`Key_F1_4` / `Key_F5_8` /
    /// `Key_F9_12` set scene flag `mode_stealth` / `mode_walk` / `mode_run`; `fdinhe_rep` picks
    /// the repertoire from them, run when none is set — docs/re/09 "Player").
    pub fn movement_mode(&self) -> MoveMode {
        let flagged = |n: &str| self.scene_by_name(n).and_then(|s| self.scene_state.get(s)).is_some_and(|s| s.flag);
        if flagged("mode_stealth") {
            MoveMode::Sneak
        } else if flagged("mode_walk") {
            MoveMode::Walk
        } else {
            MoveMode::Run
        }
    }

    /// The subtitle lines on screen, top to bottom.
    pub fn subtitles(&self) -> Vec<String> {
        let mut lines: Vec<_> = self.overlay.lines.iter().collect();
        lines.sort_by_key(|l| l.row);
        lines.iter().map(|l| l.text.clone()).collect()
    }

    /// Enable the keyboard chord fallbacks for shells without a numeric keypad (engine
    /// convenience, not in the original; **off by default**): SPACE + LEFT / RIGHT / DOWN act as
    /// KP7 / KP9 / KP5 and ACTION2 / ACTION3 as KP1 / KP3. With them off, SPACE + arrows keep
    /// turning in the fight stance as in the original.
    pub fn set_key_chords(&mut self, on: bool) {
        self.chords = on;
    }

    /// Are the keyboard chord fallbacks enabled?
    pub fn key_chords(&self) -> bool {
        self.chords
    }

    fn debug_chord(&mut self, fpressed: u32) {
        if fpressed & 1 != 0 {
            self.page = match self.page {
                Page::Off => Page::Info,
                Page::Info => Page::Keywords,
                Page::Keywords => Page::Scenes,
                Page::Scenes => Page::Off,
            };
        }
        if fpressed & 2 != 0 {
            self.cycle_camera(-1);
        }
        if fpressed & 4 != 0 {
            self.cycle_camera(1);
        }
        if fpressed & 8 != 0 {
            self.depth_view = !self.depth_view;
        }
        if fpressed & 16 != 0 {
            self.skip_intro();
        }
    }

    pub fn framebuffer(&self) -> &[u32] {
        &self.frame
    }

    /// Size of [`Self::framebuffer`] in pixels. 320×200 unless an enhancement raises the render
    /// scale; shells must query this every frame and must not assume a fixed size.
    pub fn frame_size(&self) -> (usize, usize) {
        if self.frame.len() == crate::WIDTH * crate::HEIGHT { (crate::WIDTH, crate::HEIGHT) } else { self.enhanced_frame_size() }
    }

    /// Size of an enhanced frame: (320·s)×(200·s) for the scale s the frame was rendered at.
    fn enhanced_frame_size(&self) -> (usize, usize) {
        let s = (1..=4).find(|s| self.frame.len() == crate::PIXELS * s * s).unwrap_or(1);
        (crate::WIDTH * s, crate::HEIGHT * s)
    }

    /// Read an enhancement by its stable id (`enhance::Setting as u32`); unknown ids read 0.
    pub fn enhancement(&self, id: u32) -> i32 {
        crate::enhance::Setting::from_id(id).map_or(0, |s| self.enhance.get(s))
    }

    /// Set an enhancement by id (value clamped to its range; unknown ids ignored).
    pub fn set_enhancement(&mut self, id: u32, value: i32) {
        if let Some(s) = crate::enhance::Setting::from_id(id) {
            self.enhance.set(s, value);
        }
    }

    pub fn mix_audio(&mut self, out: &mut [f32], sample_rate: u32) {
        self.update_audio();
        self.mixer.mix_unclipped(out, sample_rate);
        self.music.render_add(out, sample_rate);
        for s in out.iter_mut() {
            *s = soft_clip(*s);
        }
    }

    /// Names of the things drawn in the last frame (debug).
    pub fn drawn_things(&self) -> Vec<String> {
        self.draw_order()
            .into_iter()
            .filter_map(|i| self.things[i].as_ref().map(|t| t.name.clone()))
            .collect()
    }

    /// Recent scene starts as "tick scene<-code" strings (debug).
    pub fn scene_log_text(&self) -> Vec<String> {
        self.scene_log
            .iter()
            .map(|&(t, s, c)| {
                format!(
                    "{t} {}<-{}",
                    self.assets.disc.name(NameKind::Scene, s as i32),
                    self.code_names.get(c).cloned().unwrap_or_default()
                )
            })
            .collect()
    }

    /// Names of the scenes with running scripts (debug).
    pub fn playing_scenes(&self) -> Vec<String> {
        self.scene_state
            .iter()
            .enumerate()
            .filter(|(_, s)| s.playing())
            .map(|(i, _)| self.assets.disc.name(NameKind::Scene, i as i32))
            .collect()
    }

    /// Debug / benchmark: every thing with a repertoire idles (mode 0) and is put into the world,
    /// so all of them run actions every tick.
    pub fn stress_all_things(&mut self) {
        for t in self.things.iter_mut().flatten() {
            if t.id != HERO && !t.rep.is_empty() && t.scene.is_none() {
                self.world_list.retain(|&w| w != t.id);
                self.world_list.insert(0, t.id);
                t.mode = mode::IDLE;
                t.flags |= crate::thing::tflag::IN_WORLD;
            }
        }
    }

    /// Number of code slots.
    pub fn codes_len(&self) -> usize {
        self.codes.len()
    }

    /// Hash of the simulation state (things, scenes, camera) — determinism checks.
    pub fn state_hash(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut mix = |v: u64| {
            h ^= v;
            h = h.wrapping_mul(0x100_0000_01b3);
        };
        for t in self.things.iter().flatten() {
            for v in t.actor.pos.iter().chain(t.actor.ang.iter()) {
                mix(v.to_bits() as u64);
            }
            mix(t.actor.run.t as u64);
            mix(t.flags as u64 | (t.mode as u64) << 16 | (t.rep_idx as u64) << 32);
        }
        for s in &self.scene_state {
            mix(s.started as u64 | (s.finished as u64) << 1 | (s.flag as u64) << 2 | (s.running as u64) << 8);
        }
        mix(self.cam as u64);
        mix(self.clock.ticks);
        h
    }

    /// State of the game's `rand()` (Watcom LCG; starts at 1, never reseeded).
    pub fn rng_state(&self) -> u32 {
        self.rng
    }

    /// Simulated game ticks so far.
    pub fn ticks(&self) -> u64 {
        self.clock.ticks
    }

    /// Name of the hero's running action.
    pub fn action_name(&self) -> String {
        self.hero()
            .run
            .action
            .as_ref()
            .map(|a| a.name.clone())
            .unwrap_or_default()
    }

    /// Subtitle language: "en" (script text, default), "de" (GERMAN.TXT), "fr" (FRENCH.TXT).
    pub fn set_language(&mut self, lang: &str) {
        let file = match lang {
            "de" => "GERMAN.TXT",
            "fr" => "FRENCH.TXT",
            _ => {
                self.translation = None;
                return;
            }
        };
        let mut map = BTreeMap::new();
        for s in self.assets.disc.subtitles(file) {
            map.insert(
                s.key.to_ascii_lowercase(),
                s.text.split('\n').map(|l| l.trim().to_string()).collect(),
            );
        }
        self.translation = Some(map);
    }

    // ── rendering ──

    /// Is thing `i` drawn this frame? (docs/re/07 rev 6 "The display list"): every world-list
    /// thing with flag 8 (drawn / active) — held things take it from their holder — and every
    /// static one (0x0400, no running action), which the original bakes once into the background
    /// layer (flag 0x0800) instead of drawing it each frame. No frustum or distance test. Nothing
    /// is drawn without a view (camera 0: the intro title cards).
    pub fn thing_visible(&self, i: usize) -> bool {
        self.cam != 0 && self.draw_class(i).is_some()
    }

    /// `Some(true)` = static (background pass), `Some(false)` = drawn by DrawThings, `None` = not
    /// drawn.
    pub(crate) fn draw_class(&self, i: usize) -> Option<bool> {
        use crate::thing::tflag;
        let t = self.things.get(i).and_then(|t| t.as_ref())?;
        if !t.in_world() {
            return None;
        }
        let (flags, static_) = match t.held_by {
            // PrepareThing: a held thing gets flag 8 from its holder and loses 0x0400 when the
            // holder is not static
            Some((h, _)) if h != i => {
                let ho = self.things.get(h).and_then(|x| x.as_ref())?;
                (ho.flags, t.flags & tflag::BACKGROUND != 0 && ho.flags & tflag::BACKGROUND != 0)
            }
            _ => (t.flags, t.flags & tflag::BACKGROUND != 0),
        };
        if static_ {
            Some(true)
        } else if flags & tflag::DRAWN != 0 {
            Some(false)
        } else {
            None
        }
    }

    /// The things drawn this frame in drawing order: the background pass (statics, world-list
    /// order), then DrawThings (world-list order). Equivalent to the original's baking: a static
    /// thing does not change its pose while static, so drawing it into the frame first every
    /// frame gives the picture the baked background + dirty-rectangle restore gives.
    pub fn draw_order(&self) -> Vec<usize> {
        if self.cam == 0 {
            return Vec::new();
        }
        let world = self.world_order();
        let mut v: Vec<usize> = world.iter().copied().filter(|&i| self.draw_class(i) == Some(true)).collect();
        v.extend(world.iter().copied().filter(|&i| self.draw_class(i) == Some(false)));
        v
    }

    /// Section-visibility bit of the current view.
    pub fn section_visible(&self, s: usize) -> bool {
        self.vis.get(s / 16).is_some_and(|w| w >> (s % 16) & 1 != 0)
    }

    pub fn render(&mut self) {
        self.enh.rendered = Some(self.enhance);
        self.enh.rendered_cuts = self.cuts;
        if (crate::enhanced::active(&self.enhance) || self.anim_active()) && self.page == Page::Off && !self.depth_view {
            return self.render_enhanced();
        }
        if self.frame.len() != PIXELS {
            self.frame.clear();
            self.frame.resize(PIXELS, 0xff00_0000);
        }
        if self.front.shows_title() {
            self.draw_title();
            self.draw_front();
            self.blit_palette();
            return;
        }
        match self.assets.view(self.cam) {
            Some(v) if self.cam != 0 => self.fb.load(&v.colour, &v.depth),
            _ => self.fb.clear(0),
        }
        let drawn = self.draw_order();
        // holders first so held things can follow their hands
        for &i in &drawn {
            if let Some(t) = self.things[i].as_mut() {
                t.actor.solve();
            }
        }
        for &i in &drawn {
            self.place_held_thing(i);
        }
        let t = Tables {
            shade: &self.assets.shade,
            mappal: &self.assets.mappal,
            light: &self.assets.light,
            atan: &self.assets.atan,
        };
        let mut parts = 0;
        let pass = self.options.detail.min(2);
        for &i in &drawn {
            if let Some(th) = self.things[i].as_ref() {
                parts += draw_actor_pass(&mut self.fb, &t, &self.iview, &th.actor, pass);
            }
        }
        self.perf.things_drawn = drawn.len() as u32;
        self.perf.parts_active = drawn
            .iter()
            .filter_map(|&i| self.things[i].as_ref())
            .map(|t| t.actor.parts.len() as u32)
            .sum();

        self.perf.pixels_drawn = parts as u32;
        self.overlay.draw(&mut self.fb.colour, &self.font);
        if self.front.active() {
            self.draw_front();
        } else {
            self.snapshot.copy_from_slice(&self.fb.colour);
        }
        if self.depth_view {
            // near = bright: inverse depth relative to the nearest pixel
            let mut lo = i16::MAX;
            for &d in &self.fb.depth {
                if (0..0x6000).contains(&d) {
                    lo = lo.min(d);
                }
            }
            for (o, &d) in self.frame.iter_mut().zip(self.fb.depth.iter()) {
                let g = if !(0..0x6000).contains(&d) {
                    0
                } else {
                    30 + 225 * (lo as u32 + 64) / (d as u32 + 64)
                };
                *o = 0xff00_0000 | g << 16 | g << 8 | g;
            }
        } else {
            self.blit_palette();
        }
        match self.page {
            Page::Off => {}
            Page::Info => self.draw_info(),
            Page::Keywords => self.draw_keywords(),
            Page::Scenes => self.draw_scenes(),
        }
    }

    /// Palette indices → RGBA framebuffer.
    pub(crate) fn blit_palette(&mut self) {
        let pal = &self.assets.pal32;
        for (o, &c) in self.frame.iter_mut().zip(self.fb.colour.iter()) {
            *o = pal[c as usize];
        }
    }

    /// PlaceHeld 0x16789 (from PrepareThing, every frame): a carried thing follows the holder's
    /// part — also while it runs a scene script (the hero riding the horse in the intro).
    pub(crate) fn place_held_thing(&mut self, i: usize) {
        let Some((h, part)) = self.things[i].as_ref().and_then(|t| t.held_by) else {
            return;
        };
        if h == i {
            return;
        }
        // PrepareThing of the holder first
        match self.things.get_mut(h).and_then(|t| t.as_mut()) {
            Some(holder) => holder.actor.solve(),
            None => return,
        }
        let Some(holder) = self.things.get(h).and_then(|t| t.as_ref()) else {
            return;
        };
        let Some(&pi) = holder.actor.skel.by_id.get(&part) else {
            return;
        };
        let (m, c) = (holder.actor.parts[pi].mf, holder.actor.parts[pi].centre);
        if let Some(t) = self.things[i].as_mut() {
            t.place_held(&m, c, part);
            t.actor.solve();
        }
    }

    /// Debug: (hero pixels visible over the backdrop, hero pixels without the backdrop depth).
    pub fn hero_visibility(&mut self) -> (usize, usize) {
        let t = Tables {
            shade: &self.assets.shade,
            mappal: &self.assets.mappal,
            light: &self.assets.light,
            atan: &self.assets.atan,
        };
        let hero = self.hero();
        let mut free = Frame::new();
        let total = draw_actor(&mut free, &t, &self.iview, hero);
        let mut fb = Frame::new();
        if let Some(v) = self.assets.view(self.cam).filter(|_| self.cam != 0) {
            fb.load(&v.colour, &v.depth);
        }
        let t = Tables {
            shade: &self.assets.shade,
            mappal: &self.assets.mappal,
            light: &self.assets.light,
            atan: &self.assets.atan,
        };
        let hero = self.hero();
        (draw_actor(&mut fb, &t, &self.iview, hero), total)
    }

    fn draw_info(&mut self) {
        let h = self.hero_thing().expect("hero");
        let p = h.actor.pos;
        let sec = world::sector_at(p[0], p[2]);
        let rec = find_section(self.assets.world(), p[0], p[1], p[2]);
        let code = rec.as_ref().and_then(world::section_code);
        let scenes: Vec<String> = self
            .scene_state
            .iter()
            .enumerate()
            .filter(|(_, s)| s.playing())
            .map(|(i, _)| self.assets.disc.name(NameKind::Scene, i as i32))
            .take(4)
            .collect();
        let mut lines = vec![
            format!(
                "POS {:.0} {:.0} {:.0}  ANG {:.0}  MODE {} HP {}",
                p[0],
                p[1],
                p[2],
                wrap16(h.actor.ang[1]),
                h.mode,
                h.hp
            ),
            match sec {
                Some((c, r)) => format!(
                    "SECTOR {c},{r}  CODE {}",
                    code.map_or("-".into(), |c| self.code_names.get(c).cloned().unwrap_or_default())
                ),
                None => "SECTOR -".into(),
            },
            format!("CAM {}  CUTS {}  F {}", self.cam, self.cuts, self.view.f),
            format!(
                "ACT {} SLOT {} T {} REP {}",
                self.action_name(),
                h.actor.slot,
                h.actor.run.t,
                self.assets.disc.name(NameKind::Rep, h.rep_idx)
            ),
            format!("SCENES {}", scenes.join(" ")),
            format!(
                "FPS {:.0}  TICK {}  {:.1} HZ  THINGS {}  TUNE {:?}",
                self.fps, self.clock.ticks, TICK_HZ, self.perf.things_drawn, self.music.current
            ),
        ];
        if !self.last_sounds.is_empty() {
            lines.push(format!("SND {:?}", self.last_sounds));
        }
        lines.push("ESC+ F1 PAGE F2/F3 CAM F4 DEPTH F5 SKIP".into());
        debug::panel(&mut self.frame, 2, 2, &lines, 0xff80_ffff);
    }

    fn draw_keywords(&mut self) {
        let mut lines = Vec::new();
        for k in crate::script::KEYWORDS {
            let st = match k.status {
                crate::script::Status::Done => ' ',
                crate::script::Status::Provisional => 'P',
                crate::script::Status::NoOp => 'N',
            };
            let name: String = k.name.chars().take(14).collect();
            lines.push(format!("{st}{name:<14}{:>6}", self.vm.hits[k.tok as usize]));
        }
        let per = 33;
        for (col, chunk) in lines.chunks(per).enumerate() {
            debug::panel(
                &mut self.frame,
                2 + col as i32 * 106,
                2,
                chunk,
                0xff80_ffff,
            );
        }
    }

    fn draw_scenes(&mut self) {
        let mut lines = vec![format!(
            "CODES RUN {}  BAD {}  DEPTH {}  BUDGET {}",
            self.vm.codes_run, self.vm.bad_tokens, self.vm.depth_exceeded, self.vm.budget_exceeded
        )];
        for (i, s) in self.scene_state.iter().enumerate() {
            if s.started && lines.len() < 30 {
                lines.push(format!(
                    "{:<12} {}{} RUN {} X{}",
                    self.assets.disc.name(NameKind::Scene, i as i32),
                    if s.finished { 'F' } else { '-' },
                    if s.playing() { 'P' } else { '-' },
                    s.running,
                    s.plays
                ));
            }
        }
        debug::panel(&mut self.frame, 2, 2, &lines, 0xff80_ffff);
    }
}

/// f32 → 16-bit world value.
fn w16(x: f32) -> i64 {
    if x.is_finite() {
        (x.round() as i64).clamp(-32768, 32767)
    } else {
        0
    }
}

/// The rasteriser's view of a solved part.
pub fn part_in(p: &crate::actor::PartState) -> PartIn {
    let mut m = [0i64; 9];
    for i in 0..3 {
        for j in 0..3 {
            let v = p.m[i][j] * 16384.0;
            m[3 * i + j] = if v.is_finite() { (v.round() as i64).clamp(-32768, 32767) } else { 0 };
        }
    }
    PartIn {
        m,
        centre: [w16(p.centre[0]), w16(p.centre[1]), w16(p.centre[2])],
        v1: [w16(p.cur.v1[0]), w16(p.cur.v1[1]), w16(p.cur.v1[2])],
        colour: p.cur.colour,
        flags: p.cur.flags,
    }
}

/// Draw an actor: DrawParts over the flat part list (ADD_PART order), then DrawTriangles
/// (docs/re/02 draw order; pass 2 = every detail level). Returns pixels written.
pub fn draw_actor(fb: &mut Frame, t: &Tables, iv: &IView, a: &Actor) -> usize {
    draw_actor_pass(fb, t, iv, a, 2)
}

/// [`draw_actor`] at detail level `pass` ([0x45279], docs/re/02): pass 0 skips parts with flags
/// 0x1800 and triangles with flags 6, pass 1 parts with 0x1000 and triangles with 4, pass 2 draws
/// everything.
pub fn draw_actor_pass(fb: &mut Frame, t: &Tables, iv: &IView, a: &Actor, pass: u8) -> usize {
    let (part_skip, tri_skip) = match pass {
        0 => (0x1800u16, 6u16),
        1 => (0x1000, 4),
        _ => (0, 0),
    };
    let mut n = 0;
    for i in a.skel.flat_order() {
        let Some(p) = a.parts.get(i) else { continue };
        if a.skel.parts.get(i).is_none_or(|d| d.cut) || p.cur.flags & part_skip != 0 {
            continue;
        }
        n += draw_part(fb, t, iv, &part_in(p));
    }
    for tri in a.skel.tris.iter().filter(|tr| tr.flags & tri_skip == 0) {
        let mut v = [[0i64; 3]; 3];
        for k in 0..3 {
            v[k] = a
                .point_world(tri.points[k])
                .and_then(|w| iv.world_to_screen([w16(w[0]), w16(w[1]), w16(w[2])]))
                .unwrap_or([0, 0, 0]);
        }
        n += draw_triangle(fb, t, v[0], v[1], v[2], tri.flags, tri.front, tri.back);
    }
    n
}

pub(crate) fn load_rep(assets: &Assets, idx: usize) -> Vec<i32> {
    let mut rep = Vec::new();
    for e in assets.disc.rep_events(idx) {
        if e.t == ev::REP_ENTRY && (0..256).contains(&e.a) {
            let s = e.a as usize;
            if rep.len() <= s {
                rep.resize(s + 1, -1);
            }
            rep[s] = e.b as i32;
        }
    }
    rep
}

pub(crate) fn load_action(
    assets: &Assets,
    cache: &mut BTreeMap<i32, Option<Rc<ActionData>>>,
    idx: i32,
) -> Option<Rc<ActionData>> {
    if idx < 0 {
        return None;
    }
    cache
        .entry(idx)
        .or_insert_with(|| {
            let evs = assets
                .disc
                .chunk(ChunkKind::Action, idx as usize)
                .ok()
                .flatten()?
                .action;
            if evs.is_empty() {
                return None;
            }
            let name = assets.disc.name(NameKind::Action, idx);
            Some(Rc::new(ActionData::from_events(idx, &name, &evs)))
        })
        .clone()
}

/// Width helper for callers that index the framebuffer.
pub const STRIDE: usize = WIDTH;
