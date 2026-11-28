//! The game side of the script VM: every keyword's semantics (docs/re/06-script-vm.md).
//! Keywords whose behaviour is inferred carry `// PROVISIONAL:`; their status is also listed in
//! `script::KEYWORDS` (Done / Provisional / NoOp) and shown on the Esc+F1 keyword page.
use crate::behave::Keypad;
use crate::game::Game;
use crate::scene::Start;
use crate::script::{refk, tok, Arg, Flow, Host, Vm};
use crate::text::Graphic;
use crate::thing::{mode, tflag};
use ecstatica_formats::image::decode_mhwanh;

impl Game {
    /// ExecCode (0x3059d): run code `code` with thing `thing` as context (part 0).
    pub fn exec_code(&mut self, code: usize, thing: usize) {
        self.exec_code_part(code, thing, 0);
    }

    /// ExecCode (0x305b1) with a ctx part (INTERACT 4: the part whose key fired).
    pub fn exec_code_part(&mut self, code: usize, thing: usize, part: i32) {
        let codes = self.codes.clone();
        let mut vm = std::mem::take(&mut self.vm);
        vm.run(&codes, code, thing, part, self);
        self.vm = vm;
    }

    /// Run every code once in a sandbox (tests / coverage): returns the VM statistics.
    pub fn exec_all_codes(&mut self) -> Vm {
        for c in 0..self.codes.len() {
            self.vm.new_frame();
            let h = self.hero_idx;
            self.exec_code(c, h);
        }
        self.vm.clone()
    }

    /// A loaded thing (statements on things the original has not loaded are no-ops).
    fn thing_ok(&self, t: usize) -> bool {
        self.things.get(t).is_some_and(|t| t.as_ref().is_some_and(|t| t.loaded))
    }

    fn scene_arg(&self, args: &[Arg]) -> Option<usize> {
        args.iter()
            .find_map(|a| a.reference(refk::SCENE))
            .filter(|&s| s < self.scene_state.len())
    }

    fn thing_arg(&self, args: &[Arg], n: usize) -> Option<usize> {
        args.iter()
            .filter_map(|a| a.reference(refk::THING))
            .nth(n)
            .filter(|&t| self.thing_ok(t))
    }

    fn num_arg(args: &[Arg], n: usize) -> Option<i32> {
        args.iter().filter_map(|a| a.num()).nth(n)
    }

    pub(crate) fn load_graphic(&mut self, name: &str) -> Option<Graphic> {
        let key = name.to_ascii_lowercase();
        if let Some(g) = self.graphics.get(&key) {
            return g.clone();
        }
        let path = format!("GRAPHICS/{}.RAW", name.to_ascii_uppercase());
        let g = self.assets.disc.iso.file(&path).and_then(|b| {
            let im = decode_mhwanh(b).ok()?;
            Some(Graphic {
                name: key.clone(),
                x: 0,
                y: 0,
                w: im.width as usize,
                h: im.height as usize,
                pixels: im.pixels.to_vec(),
            })
        });
        self.graphics.insert(key, g.clone());
        g
    }

    /// Text of the n-th `Subtitle` of code `code` in the chosen language.
    fn subtitle_text(&self, code: usize, args: &[Arg]) -> String {
        let english = args.iter().find_map(|a| a.text()).unwrap_or("").to_string();
        let Some(tr) = &self.translation else {
            return english;
        };
        let Some(name) = self.code_names.get(code) else {
            return english;
        };
        let Some(lines) = tr.get(&name.to_ascii_lowercase()) else {
            return english;
        };
        // which Subtitle of this code is it? match by row order of appearance
        let n = self
            .codes
            .get(code)
            .map(|c| {
                let mut k = 0;
                for (i, op) in c.ops.iter().enumerate() {
                    if *op == crate::script::Op::Kw(tok::SUBTITLE) {
                        let (a, _) = (c.ops.get(i + 1..).unwrap_or(&[]), 0);
                        let txt = a.iter().find_map(|o| match o {
                            crate::script::Op::Arg(Arg::Str(s)) => Some(s.as_str()),
                            _ => None,
                        });
                        if txt == Some(english.as_str()) {
                            return k;
                        }
                        k += 1;
                    }
                }
                0
            })
            .unwrap_or(0);
        lines.get(n).cloned().unwrap_or(english)
    }

}

impl Host for Game {
    fn condition(&mut self, t: u16, args: &[Arg], thing: usize, part: i32) -> bool {
        let st = |g: &Game| g.scene_arg(args).map(|s| g.scene_state[s]);
        let th = self.things.get(thing).and_then(|x| x.as_ref());
        let hero_yaw = (self.hero().ang[1].round() as i64) & 0xffff;
        match t {
            tok::STARTED => st(self).is_some_and(|s| s.started),
            tok::NOT_STARTED => st(self).is_some_and(|s| !s.started),
            tok::FINISHED => st(self).is_some_and(|s| s.finished),
            tok::NOT_FINISHED => st(self).is_some_and(|s| !s.finished),
            tok::NOT_PLAYING => st(self).is_some_and(|s| !s.started || s.finished),
            tok::SCENE_FLAGGED => st(self).is_some_and(|s| s.flag),
            // Keypad / space flags (0xb8690..99) from the shell's keys (behave::Keypad: arrows =
            // keypad 8/2/4/6, ACTION1 = space, KP* bits, chords only when enabled).
            // The demo-mode alternative of AnyKeyPressed ([0x451c4] == 0) does not apply.
            tok::ANY_KEY => Keypad::from_keys_chords(self.keys, self.chords).any(),
            tok::NO_KEY => !Keypad::from_keys_chords(self.keys, self.chords).any(),
            tok::KEY1 => Keypad::from_keys_chords(self.keys, self.chords).k[1],
            tok::KEY3 => Keypad::from_keys_chords(self.keys, self.chords).k[3],
            tok::KEY1OR3 => {
                let k = Keypad::from_keys_chords(self.keys, self.chords).k;
                k[1] || k[3]
            }
            // compass on the hero's yaw (0x2ff08)
            tok::FACING_NORTH => (hero_yaw + 0x4000) & 0x8000 != 0,
            tok::FACING_SOUTH => (hero_yaw + 0x4000) & 0x8000 == 0,
            tok::FACING_EAST => hero_yaw & 0x8000 != 0,
            tok::FACING_WEST => hero_yaw & 0x8000 == 0,
            // the hero's hands (+0x54): part 0 = right, part 1 = left — always the hero
            tok::IN_RIGHT_HAND => self
                .thing_arg(args, 0)
                .is_some_and(|x| self.held_in(self.hero_idx, 0) == Some(x)),
            tok::IN_LEFT_HAND => self
                .thing_arg(args, 0)
                .is_some_and(|x| self.held_in(self.hero_idx, 1) == Some(x)),
            tok::RIGHT_HAND_FREE => self.hero_has_part(0) && self.held_in(self.hero_idx, 0).is_none(),
            tok::LEFT_HAND_FREE => self.hero_has_part(1) && self.held_in(self.hero_idx, 1).is_none(),
            tok::ACTIVATED_BELOW => {
                (self.perf.parts_active as i64) < Self::num_arg(args, 0).unwrap_or(0) as i64
            }
            // true unless t is in the world (flag 1), left it < 360 BIOS ticks ago, or any
            // thing in the world is a wanderer (flag 2)
            tok::CHECK_ACTOR => {
                // (also for actors not loaded yet: that is what it is used for — spawning them)
                let Some(x) = args
                    .iter()
                    .find_map(|a| a.reference(crate::script::refk::THING))
                    .filter(|&t| self.things.get(t).is_some_and(|t| t.is_some()))
                else {
                    return false;
                };
                let o = self.things[x].as_ref().expect("checked");
                let now = self.bios_ticks();
                let recent = o.left_world.is_some_and(|tk| now.saturating_sub(tk) < 360);
                // the display list (0xb86ec) is the world list
                let wanderer = self
                    .things
                    .iter()
                    .flatten()
                    .any(|w| w.in_world() && w.flags & tflag::FLAG2 != 0);
                !(o.flags & tflag::IN_WORLD != 0 || recent || wanderer)
            }
            // camera k not active for more than n/10 s: now − lastActive > n·18/10 (BIOS ticks)
            tok::CAMERA_WAS_OFF => {
                let c = Self::num_arg(args, 0).unwrap_or(-1);
                let n = Self::num_arg(args, 1).unwrap_or(0) as i64;
                usize::try_from(c)
                    .ok()
                    .filter(|&c| c < 250)
                    .and_then(|c| self.cam_stamp.get(c))
                    .is_some_and(|&s| self.bios_ticks() as i64 - s > n * 18 / 10)
            }
            tok::REP_IS => {
                let r = args.iter().find_map(|a| a.reference(refk::REP));
                self.thing_arg(args, 0)
                    .zip(r)
                    .is_some_and(|(x, r)| self.things[x].as_ref().is_some_and(|o| o.rep_idx == r as i32))
            }
            // [0x45304]: the female hero was chosen in the menu
            tok::FEMALE => self.female,
            tok::HIT_POINTS_ABOVE => th.is_some_and(|x| x.hp > Self::num_arg(args, 0).unwrap_or(0)),
            tok::HIT_PTS_ABOVE_X10 => {
                th.is_some_and(|x| x.hp > Self::num_arg(args, 0).unwrap_or(0) * 10)
            }
            tok::PART_IS => args
                .iter()
                .find_map(|a| a.reference(refk::PART))
                .is_some_and(|p| p as i32 == part),
            _ => false,
        }
    }

    fn statement(&mut self, t: u16, args: &[Arg], thing: usize, part: i32, code: usize) -> Flow {
        match t {
            tok::PLAY_SCENE | tok::REPEAT_SCENE => {
                if let Some(s) = self.scene_arg(args) {
                    let how = if t == tok::PLAY_SCENE { Start::Play } else { Start::Repeat };
                    if self.start_scene(s, how) {
                        self.scene_log.push((self.clock.ticks, s, code));
                        if self.scene_log.len() > 64 {
                            self.scene_log.remove(0);
                        }
                    }
                }
            }
            // 0x2374e(s): ResetWorld, hero := the scene's first script thing, StartScene
            tok::PLAY_END_SCENE => {
                if let Some(s) = self.scene_arg(args) {
                    self.play_end_scene(s);
                }
            }
            tok::SET_SCENE_FLAG | tok::CLEAR_SCENE_FLAG => {
                if let Some(s) = self.scene_arg(args) {
                    self.scene_state[s].flag = t == tok::SET_SCENE_FLAG;
                }
            }
            tok::EXECUTE_CODE => {
                if let Some(c) = args.iter().find_map(|a| a.reference(refk::CODE)) {
                    return Flow::Call(c, thing, part);
                }
            }
            tok::EXECUTE_ACTOR_CODE => {
                let c = args.iter().find_map(|a| a.reference(refk::CODE));
                if let (Some(x), Some(c)) = (self.thing_arg(args, 0), c) {
                    return Flow::Call(c, x, 0);
                }
            }
            // load action a (0x31cfa) and store it as thing t's pending forced action +0x120
            // (0x31e7f is just that store, docs/re/04 rev 6); started by the thing's next
            // Behaviour, retried every frame while blocked
            tok::FORCE_ACTION => {
                let a = args.iter().find_map(|a| a.reference(refk::ACTION));
                if let (Some(x), Some(a)) = (self.thing_arg(args, 0), a) {
                    if self.action(a as i32).is_some() {
                        if let Some(o) = self.things[x].as_mut() {
                            o.pending_action = Some(a as i32);
                        }
                    }
                }
            }
            tok::MAKE_REP => {
                let r = args.iter().find_map(|a| a.reference(refk::REP));
                if let (Some(x), Some(r)) = (self.thing_arg(args, 0), r.filter(|&r| r < 150)) {
                    let table = self.rep_table(r as i32);
                    if let Some(o) = self.things[x].as_mut() {
                        o.rep_idx = r as i32;
                        o.rep = table;
                    }
                }
            }
            // shown only if the ctx thing is audible > 64 (hero / no ctx = 127); colour = ctx
            // THING_FLAGS c (6 without a ctx), line layout in text.rs (docs/re/10)
            tok::SUBTITLE => {
                if self.options.subtitles && self.audibility(thing) > 64 {
                    let row = Self::num_arg(args, 0).unwrap_or(18);
                    let text = self.subtitle_text(code, args);
                    let colour = self.things.get(thing).and_then(|x| x.as_ref()).map_or(6, |o| o.sub_colour);
                    let now = self.bios_ticks();
                    self.overlay.subtitle(row, &text, colour, now);
                }
            }
            tok::CLEAR_SUBTITLES => self.overlay.clear_subtitles(),
            tok::PUT_GRAPHIC => {
                let x = Self::num_arg(args, 0).unwrap_or(160);
                let y = Self::num_arg(args, 1).unwrap_or(100);
                if let Some(name) = args.iter().find_map(|a| a.text()).map(str::to_string) {
                    if let Some(mut g) = self.load_graphic(&name) {
                        g.x = x;
                        g.y = y;
                        self.overlay.put_graphic(g);
                    }
                }
            }
            tok::LOAD_GRAPHIC => {
                if let Some(name) = args.iter().find_map(|a| a.text()).map(str::to_string) {
                    self.load_graphic(&name);
                }
            }
            tok::CLEAR_GRAPHIC => {
                if let Some(name) = args.iter().find_map(|a| a.text()) {
                    self.overlay.clear_graphic(name);
                }
            }
            tok::REMOVE_ALL_GRAPHICS => self.overlay.graphics.clear(),
            // section.+7 = section.+0 + n (byte arithmetic) for each section of map area m
            tok::MAP_AREA_HEIGHT => {
                let m = args.iter().find_map(|a| a.reference(refk::MAP_AREA));
                let h = Self::num_arg(args, 0).unwrap_or(0);
                if let Some(m) = m {
                    let w = self.assets.world();
                    let secs: Vec<usize> = w
                        .map_areas
                        .iter()
                        .filter(|a| a.name_idx as usize == m)
                        .flat_map(|a| a.values.iter().filter_map(|&v| usize::try_from(v).ok()))
                        .collect();
                    for s in secs {
                        let base = w.section(s).map_or(0, |r| r.height()) as i32;
                        if let Some(x) = self.heights.get_mut(s) {
                            *x = (base + h) as u8;
                        }
                    }
                }
            }
            // only when music is on ([0x452c8]) and n differs from the current tune
            tok::START_TUNE => {
                if let Some(n) = Self::num_arg(args, 0) {
                    self.wanted_tune = Some(n);
                    if self.options.music && self.music.current != Some(n) {
                        let Game { music, assets, .. } = self;
                        music.start(&assets.disc, n);
                    }
                }
            }
            // fn 7 only: the current-tune number stays (docs/re/08 rev 5), so a later StartTune
            // of the same number is ignored. BugFixes (BUGFIXES.md fix 1): forget it, so that
            // StartTune plays it again.
            tok::STOP_TUNE => {
                if self.enhance.bug_fixes != 0 {
                    self.music.stop();
                } else {
                    self.music.halt();
                }
                self.wanted_tune = None;
            }
            tok::FADE_OUT_TUNE => self.music.fade_out(),
            // hero flag 0x80: enemies do not target the hero (no visible change)
            tok::MAKE_HIDDEN => {
                if let Some(h) = self.hero_thing_mut() {
                    h.flags |= tflag::UNTARGETABLE;
                }
            }
            tok::MAKE_VISIBLE => {
                if let Some(h) = self.hero_thing_mut() {
                    h.flags &= !tflag::UNTARGETABLE;
                }
            }
            tok::CANT_BE_HIT => self.with_thing(thing, |o| o.flags |= tflag::CANT_BE_HIT),
            tok::CAN_BE_HIT => self.with_thing(thing, |o| o.flags &= !tflag::CANT_BE_HIT),
            tok::SET_HIT_POINTS | tok::SET_HIT_PT_X100 => {
                let k = if t == tok::SET_HIT_PT_X100 { 100 } else { 1 };
                let n = Self::num_arg(args, 0).unwrap_or(0) * k;
                let changed = self
                    .things
                    .get(thing)
                    .and_then(|x| x.as_ref())
                    .is_some_and(|o| o.hp != n);
                if changed {
                    self.with_thing(thing, |o| o.hp = n);
                    return self.hit_code_flow(thing, part);
                }
            }
            tok::SET_FULL_HIT_POINTS | tok::SET_FULL_HIT_PT_X100 => {
                let k = if t == tok::SET_FULL_HIT_PT_X100 { 100 } else { 1 };
                let v = Self::num_arg(args, 0).unwrap_or(0) * k;
                self.with_thing(thing, |o| o.full_hp = v);
            }
            tok::ADJUST_HIT_POINTS => {
                let n = Self::num_arg(args, 0).unwrap_or(0);
                self.with_thing(thing, |o| o.hp = o.hp.saturating_add(n));
                return self.hit_code_flow(thing, part);
            }
            // ctx behaviour = 8 (stun / get-hit) and flag 0x2000
            tok::CAUSE_GET_HIT => self.with_thing(thing, |o| {
                o.mode = mode::GOT_HIT;
                o.flags |= tflag::CANT_BE_HIT;
            }),
            tok::MAKE_DEAD => {
                if let Some(x) = self.thing_arg(args, 0) {
                    self.make_dead(x);
                }
            }
            // swap what the hero's hands hold; each held thing's hand part follows
            tok::SWAP_HANDS => {
                let h = self.hero_idx;
                let (r, l) = (self.held_in(h, 0), self.held_in(h, 1));
                if let Some(r) = r.and_then(|r| self.things[r].as_mut()) {
                    r.held_by = Some((h, 1));
                }
                if let Some(l) = l.and_then(|l| self.things[l].as_mut()) {
                    l.held_by = Some((h, 0));
                }
            }
            // sets the Esc flag as if Esc was pressed: opens the main menu (docs/re/10)
            tok::FORCE_ESCAPE => self.menu_requested = true,
            // exit to DOS: the shell has no DOS — back to the title screen
            tok::QUIT_TO_DOS => self.title_requested = true,
            // read by MoveThing from the section code (world::CodeBlocks)
            tok::BLOCK_ACTOR | tok::BLOCK_WANDERERS | tok::BLOCK_ALL => {}
            // DrawScene / DrawRoof / RenderViews: editor-only ("Unexpected DrawScene in code").
            _ => {}
        }
        Flow::Next
    }
}

impl Game {
    fn with_thing(&mut self, t: usize, f: impl FnOnce(&mut crate::thing::Thing)) {
        if let Some(o) = self.things.get_mut(t).and_then(|x| x.as_mut()) {
            f(o);
        }
    }

    /// After a hit-point change: run the ctx thing's hit code (+0x12c) with it.
    fn hit_code_flow(&self, t: usize, part: i32) -> Flow {
        match self.things.get(t).and_then(|x| x.as_ref()).map(|o| o.codes[0]) {
            Some(c) if c >= 0 => Flow::Call(c as usize, t, part),
            _ => Flow::Next,
        }
    }

    fn hero_has_part(&self, id: i32) -> bool {
        self.hero().skel.by_id.contains_key(&id)
    }

    /// Audibility of a thing for the hero (Subtitle / INTERACT 5): hero → 127, else
    /// clamp((0x2000 − dist [−0x400 while running a scene script]) >> 6, 0, 127).
    pub(crate) fn audibility(&self, t: usize) -> i64 {
        if t == self.hero_idx {
            return 127;
        }
        let Some(o) = self.things.get(t).and_then(|x| x.as_ref()) else {
            return 127;
        };
        let (p, h) = (o.actor.pos, self.hero().pos);
        let mut d = ((p[0] - h[0]).abs() + (p[2] - h[2]).abs() + (p[1] - h[1]).abs()) as i64;
        if o.in_scene() {
            d -= 0x400;
        }
        ((0x2000 - d) >> 6).clamp(0, 127)
    }
}

