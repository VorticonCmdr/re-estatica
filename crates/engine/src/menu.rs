//! Front end: title screen, main menu (requester 0x28), settings (requester 0x31), save / load
//! requesters (0x2a / 0x29), drawn into the 320×200 palette plane (docs/re/10-frontend-save.md).
//!
//! The main menu follows the rev-5 requester recipe exactly (0x23ed5 / 0x24424, re-rendered with
//! 0 differing pixels by `re/work/menu-re/render_menu.py`): box (55,25)–(265,175) exclusive filled
//! with 0xc9, light edge 0xcf (left column, top row), dark edge 0xc3 (right column, bottom row),
//! DDA lines without their end point; items (x, y, w, h) relative to the box (negative = from the
//! right / bottom edge), filled 0xc9 with the bevel *outside* the rectangle, text 0xd8 at
//! (l + (w − 6·len)/2, t + (h − 8)/2) in the subtitle font; the 8×8 software cursor (mask at
//! 0x44d91: `#` 0xdd, `.` 0xd1, `-` 0x00) at the pointer once the pointer was used; items react
//! to a press inside `l ≤ x < r, t ≤ y < b`.
//! Settings (requester 0x31, box (60,48)–(260,152): Music / Sound effects / Subtitles toggles and
//! OK, no Cancel) and Load / Save (0x29 / 0x2a, box (25,17)–(295,182): ten sunken slot lines,
//! one or two title lines, Cancel and OK, the 80×50 thumbnail drawn at (35,44)) follow docs/re/10
//! rev 6. Accented letters come from the documented string byte patches (the font is fixed).
//! Engine additions: keyboard navigation (the original is mouse only) shows the selected item's
//! text in 0xdd (the item-flag-0x800 colour) once a navigation key was used — nothing else
//! changes; typing on the save requester starts editing the selected slot.
use crate::game::Game;
use crate::key;
use crate::{HEIGHT, WIDTH};

/// Subtitle / menu language (the original takes it from `e_config`; `french.txt` / `german.txt`
/// replace the subtitle strings).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lang {
    #[default]
    En,
    De,
    Fr,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::De => "de",
            Lang::Fr => "fr",
        }
    }
}

/// User options (the original's settings requester: subtitles [0x452c4], music [0x452c8],
/// sound effects [0x452cc]; plus language and detail level [0x45279] for the web).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub music: bool,
    pub effects: bool,
    pub subtitles: bool,
    pub language: Lang,
    /// Detail level 0 (low) … 2 (all parts, the original's default).
    pub detail: u8,
}

impl Default for Options {
    fn default() -> Self {
        Options { music: true, effects: true, subtitles: true, language: Lang::En, detail: 2 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Main,
    Settings,
    Save,
    Load,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Start(bool),
    Settings,
    SavePage,
    LoadPage,
    Quit,
    Cancel,
    Subtitles,
    Music,
    Effects,
    /// OK of the settings requester (closes it).
    SettingsOk,
    /// OK / Cancel of the load and save requesters.
    SlotOk,
    SlotCancel,
    SaveSlot(usize),
    LoadSlot(usize),
    /// A title line (label, flag 0x8000): no action.
    Label,
}

#[derive(Clone, Debug)]
struct Item {
    /// left, top, right, bottom (right / bottom exclusive)
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    label: String,
    act: Act,
    /// Text left-aligned at l + 4 (item flag 0x4000).
    left: bool,
    /// Sunken bevel (flag 0x100: dark top / left, light bottom / right).
    sunken: bool,
    /// Text colour 0xdd (flag 0x800: the selected slot, title lines).
    hi: bool,
    /// No fill and no frame (flag 0x8000, title lines).
    bare: bool,
}

/// An open requester.
#[derive(Clone, Debug)]
pub struct Menu {
    pub page: Page,
    /// Keyboard selection (item index).
    pub sel: usize,
    /// A navigation key was used: the selection is shown (engine addition).
    pub kbd: bool,
    /// One-line message at the bottom (e.g. a failed load).
    pub message: Option<String>,
    /// Load / save requesters: the selected slot ([0xbf86c], −1 = none; slot 0 preselected).
    pub slot: i32,
    /// Slot whose thumbnail is drawn at (35,44) (None = the black area of a fresh requester).
    pub thumb: Option<usize>,
    /// Save requester: the edit buffers (one per slot) and the slot being edited with its caret.
    pub edit: Vec<String>,
    pub editing: Option<usize>,
    pub caret: usize,
    /// Kept for compatibility: the text typed into the slot being edited.
    pub name: String,
}

/// Front-end state: the title screen and / or an open menu (the game is paused while active).
#[derive(Clone, Debug, Default)]
pub struct Front {
    pub title: bool,
    pub menu: Option<Menu>,
    /// Pointer buttons at the last [`Game::pointer`] call (edge detection).
    pub buttons: u32,
    /// Last pointer position; the cursor is drawn once the pointer was used (mouse x = −1 until
    /// the first event in the original).
    pub pointer_at: Option<(i32, i32)>,
}

impl Front {
    pub fn active(&self) -> bool {
        self.title || self.menu.is_some()
    }
    pub fn shows_title(&self) -> bool {
        self.title
    }
}

/// Requester palette indices (fixed game palette, docs/re/10 rev 5).
const C_DARK: u8 = 0xc3;
const C_BODY: u8 = 0xc9;
const C_LIGHT: u8 = 0xcf;
const C_CURSOR_FILL: u8 = 0xd1;
const C_TEXT: u8 = 0xd8;
const C_TEXT_HI: u8 = 0xdd;

/// Dialog boxes (left, top, width, height), all centred: (320 − w)/2, (200 − h)/2.
const MAIN_BOX: (i32, i32, i32, i32) = (55, 25, 210, 150);
/// Settings requester 0x31 (dialog 0x45444, 200×104).
const SETTINGS_BOX: (i32, i32, i32, i32) = (60, 48, 200, 104);
/// Load / save requesters 0x29 / 0x2a (dialog 0x4539c, 270×165).
const SLOT_BOX: (i32, i32, i32, i32) = (25, 17, 270, 165);
/// OK: x 10, y −20, w 56, h 12.
const OK: (i32, i32, i32, i32) = (10, -20, 56, 12);
/// Requester 0x28 item y offsets (x = 20, w = 170, h = 10).
const MAIN_Y: [i32; 6] = [0x14, 0x23, 0x32, 0x41, 0x50, 0x69];
/// Cancel: x −66, y −20, w 56, h 12 (from the right / bottom edge).
const CANCEL: (i32, i32, i32, i32) = (-66, -20, 56, 12);
/// Thumbnail position in the save / load requesters (drawn 1:1, 80×50).
const THUMB_AT: (i32, i32) = (35, 44);
/// Save description buffer: 26 bytes with the NUL → 25 characters.
const DESC_MAX: usize = 25;
/// Software cursor mask (0x44d91).
const CURSOR: [&[u8; 8]; 8] = [
    b"######  ",
    b"#....-  ",
    b"#...#   ",
    b"#....#  ",
    b"#.-...# ",
    b"#- -...-",
    b"    -.- ",
    b"     -  ",
];

fn strings(l: Lang) -> [&'static str; 7] {
    // executable strings at 0x42821… (English / German / French); the German umlauts are patched
    // into the strings at language setup (docs/re/10 rev 5: `Zuruck` byte 3 → 0xfc; the other
    // patched bytes are inferred)
    match l {
        Lang::En => [
            "Start game (Male)",
            "Start game (Female)",
            "Save game...",
            "Load game...",
            "Settings...",
            "Return to DOS",
            "Cancel",
        ],
        Lang::De => [
            "Spiel starten (m\u{e4}nnlich)", // 0x27c10 [0x10] = 0xe4
            "Spiel starten (weiblich)",
            "Spielstand abspeichern...",
            "Spielstand laden...",
            "Einstellungen...",
            "Zur\u{fc}ck zu DOS", // 0x27b1f [3] = 0xfc
            "Abbrechen",
        ],
        Lang::Fr => [
            "Commencer le jeu (Homme)",
            "Commencer le jeu (Femme)",
            "Sauver le jeu...",
            "Charger le jeu...",
            "Options...",
            "Retourner au DOS",
            "Annuler",
        ],
    }
}

/// Requester 0x31 texts: title, Music, Sound effects, Subtitles (24 characters, padded).
fn settings_strings(o: &Options) -> [String; 4] {
    let l = o.language;
    let pick = |on: bool, en: [&str; 2], de: [&str; 2], fr: [&str; 2]| -> String {
        let t = match l {
            Lang::En => en,
            Lang::De => de,
            Lang::Fr => fr,
        };
        (if on { t[0] } else { t[1] }).to_string()
    };
    [
        match l {
            Lang::En => "Settings",
            Lang::De => "Einstellungen",
            Lang::Fr => "Options",
        }
        .to_string(),
        pick(
            o.music,
            ["Music                 ON", "Music                OFF"],
            ["Musik                 AN", "Musik                AUS"],
            ["Musique              OUI", "Musique              NON"],
        ),
        pick(
            o.effects,
            ["Sound effects         ON", "Sound effects        OFF"],
            ["Soundeffekte          AN", "Soundeffekte         AUS"],
            ["Effets sonores       OUI", "Effets sonores       NON"],
        ),
        pick(
            o.subtitles,
            ["Subtitles             ON", "Subtitles            OFF"],
            ["Untertitel            AN", "Untertitel           AUS"],
            ["Sous-titres          OUI", "Sous-titres          NON"],
        ),
    ]
}

fn requester_title(page: Page, l: Lang) -> Vec<&'static str> {
    match (page, l) {
        (Page::Load, Lang::En) => vec!["Select game to load"],
        // 0x2529a / 0x2531e [1] = 0xe4 (Latin-1 ä)
        (Page::Load, Lang::De) => vec!["W\u{e4}hlen Sie den Spielstand zum Laden"],
        // 0x252b8 [0x14] = 0x85 (CP437 à)
        (Page::Load, Lang::Fr) => vec!["Selectionnez le jeu \u{85} charger"],
        (Page::Save, Lang::En) => vec!["Select slot and type in name to save"],
        (Page::Save, Lang::De) => vec!["W\u{e4}hlen Sie einen Platz", "und geben Sie den Namen ein"],
        // 0x25350 [0x17] = 0x85
        (Page::Save, Lang::Fr) => vec!["Selectionnez une ligne", "et tapez un nom du jeu \u{85} saver"],
        _ => vec![],
    }
}

fn fill(c: &mut [u8], x0: i32, y0: i32, x1: i32, y1: i32, v: u8) {
    for y in y0.max(0)..=y1.min(HEIGHT as i32 - 1) {
        for x in x0.max(0)..=x1.min(WIDTH as i32 - 1) {
            c[y as usize * WIDTH + x as usize] = v;
        }
    }
}

/// Text 0x13ba3 (transparent mode): the 6×8 subtitle font, glyph rows y … y+7, 6 px per char.
fn text(c: &mut [u8], font: &crate::text::Font, x: i32, y: i32, s: &str, v: u8) {
    for (k, ch) in s.chars().enumerate() {
        let g = font.glyph(ch);
        for (r, bits) in g.iter().enumerate() {
            for col in 0..6 {
                if bits & (0x20 >> col) != 0 {
                    let (px, py) = (x + 6 * k as i32 + col, y + r as i32);
                    if (0..WIDTH as i32).contains(&px) && (0..HEIGHT as i32).contains(&py) {
                        c[py as usize * WIDTH + px as usize] = v;
                    }
                }
            }
        }
    }
}

/// Line drawing 0x148b5: 16.16 DDA from the pen, the end point is not plotted; returns the new pen.
fn line(c: &mut [u8], pen: (i32, i32), to: (i32, i32), v: u8) -> (i32, i32) {
    let (x0, y0) = pen;
    let n = (to.0 - x0).abs().max((to.1 - y0).abs());
    if n == 0 {
        return pen;
    }
    let step = |d: i32| -> i64 {
        if d >= 0 {
            ((d as i64) << 16) / n as i64
        } else {
            -(((-d) as i64) << 16) / n as i64
        }
    };
    let (sx, sy) = (step(to.0 - x0), step(to.1 - y0));
    let (mut fx, mut fy) = (((x0 as i64) << 16) + 0x8000, ((y0 as i64) << 16) + 0x8000);
    for _ in 0..n {
        let (px, py) = ((fx >> 16) as i32, (fy >> 16) as i32);
        if (0..WIDTH as i32).contains(&px) && (0..HEIGHT as i32).contains(&py) {
            c[py as usize * WIDTH + px as usize] = v;
        }
        fx += sx;
        fy += sy;
    }
    to
}

/// The dialog frame (0x23ed5 steps 3–5); right / bottom exclusive.
fn dialog(c: &mut [u8], b: (i32, i32, i32, i32)) {
    let (l, t, r, bt) = (b.0, b.1, b.0 + b.2, b.1 + b.3);
    fill(c, l, t, r - 1, bt - 1, C_BODY);
    let p = line(c, (l, bt - 1), (l, t), C_LIGHT);
    line(c, p, (r, t), C_LIGHT);
    let p = line(c, (r - 1, t + 1), (r - 1, bt - 1), C_DARK);
    line(c, p, (l, bt - 1), C_DARK);
}

/// An item (0x24424): fill, bevel outside the rectangle, text (centred, or at l + 4).
fn item(c: &mut [u8], font: &crate::text::Font, it: &Item, ink: u8) {
    let (l, t, r, b) = (it.x0, it.y0, it.x1, it.y1);
    if !it.bare {
        fill(c, l, t, r - 1, b - 1, C_BODY);
        let (tl, br) = if it.sunken { (C_DARK, C_LIGHT) } else { (C_LIGHT, C_DARK) };
        let p = line(c, (l - 1, b), (l - 1, t - 1), tl);
        line(c, p, (r + 1, t - 1), tl);
        let p = line(c, (r, t), (r, b), br);
        line(c, p, (l - 1, b), br);
    }
    let n = it.label.chars().count() as i32;
    let x = if it.left { l + 4 } else { l + (r - l - 6 * n) / 2 };
    text(c, font, x, t + (b - t - 8) / 2, &it.label, ink);
}

/// The text-entry caret (0x24424): the character under the caret (a space at the end) redrawn
/// opaque, 0xc9 on 0xdd.
fn caret(c: &mut [u8], font: &crate::text::Font, x: i32, y: i32, ch: char) {
    let g = font.glyph(ch);
    for (r, bits) in g.iter().enumerate() {
        for col in 0..6 {
            let v = if bits & (0x20 >> col) != 0 { C_BODY } else { C_TEXT_HI };
            let (px, py) = (x + col, y + r as i32);
            if (0..WIDTH as i32).contains(&px) && (0..HEIGHT as i32).contains(&py) {
                c[py as usize * WIDTH + px as usize] = v;
            }
        }
    }
}

fn cursor(c: &mut [u8], x: i32, y: i32) {
    for (r, row) in CURSOR.iter().enumerate() {
        for (k, &ch) in row.iter().enumerate() {
            let v = match ch {
                b'#' => C_TEXT_HI,
                b'.' => C_CURSOR_FILL,
                b'-' => 0,
                _ => continue,
            };
            let (px, py) = (x + k as i32, y + r as i32);
            if (0..WIDTH as i32).contains(&px) && (0..HEIGHT as i32).contains(&py) {
                c[py as usize * WIDTH + px as usize] = v;
            }
        }
    }
}

/// Item rectangle from requester-relative (x, y, w, h) (negative = from the right / bottom).
fn rect(b: (i32, i32, i32, i32), x: i32, y: i32, w: i32, h: i32) -> (i32, i32, i32, i32) {
    let l = if x >= 0 { b.0 + x } else { b.0 + b.2 + x };
    let t = if y >= 0 { b.1 + y } else { b.1 + b.3 + y };
    (l, t, l + w, t + h)
}

impl Menu {
    fn new(page: Page) -> Menu {
        Menu {
            page,
            sel: 0,
            kbd: false,
            message: None,
            slot: 0,
            thumb: None,
            edit: vec![String::new(); crate::save::SLOTS],
            editing: None,
            caret: 0,
            name: String::new(),
        }
    }
}

impl Game {
    /// Current user options.
    pub fn options(&self) -> Options {
        self.options
    }

    /// Change the user options (music / effects / subtitles take effect at once, the language
    /// switches the subtitle tables and menu strings, detail the part filter).
    pub fn set_options(&mut self, o: Options) {
        let old = self.options;
        self.options = o;
        self.options.detail = o.detail.min(2);
        if old.language != o.language {
            self.set_language(o.language.code());
        }
        if old.music && !o.music {
            // turning music off stops the tune (INT 66h)
            self.music.stop();
        } else if !old.music && o.music {
            // engine convenience: restart the tune the scripts asked for last
            if let Some(n) = self.wanted_tune {
                let Game { music, assets, .. } = self;
                music.start(&assets.disc, n);
            }
        }
        if !o.effects {
            self.mixer = crate::audio::Mixer::new();
        }
        if !o.subtitles {
            self.overlay.clear_subtitles();
        }
    }

    /// Is the title screen showing (QuitToDos / Return to DOS)?
    pub fn front_is_title(&self) -> bool {
        self.front.title
    }

    /// Is a menu or the title screen showing (the game is paused)?
    pub fn menu_open(&self) -> bool {
        self.front.active()
    }

    /// The requester that is open (None: no menu — the game, or the bare title screen).
    pub fn menu_page(&self) -> Option<Page> {
        self.front.menu.as_ref().map(|m| m.page)
    }

    /// Does the open requester take typed text? True on the save requester: typing edits the
    /// selected slot's name (forward characters with [`Game::text_input`]).
    pub fn text_field_active(&self) -> bool {
        self.front.menu.as_ref().is_some_and(|m| m.page == Page::Save)
    }

    /// Open the main menu (Esc / ForceEscapeKey); the keyboard selection starts on Cancel, the
    /// requester's default result 5.
    pub fn open_menu(&mut self) {
        let mut m = Menu::new(Page::Main);
        m.sel = 6;
        self.front.menu = Some(m);
    }

    /// The title screen (TITLE_S.RAW); any key opens the main menu over it. Used for QuitToDos
    /// and "Return to DOS".
    pub fn go_to_title(&mut self) {
        self.front.title = true;
        self.front.menu = None;
        self.music.stop();
        self.mixer = crate::audio::Mixer::new();
        self.overlay = crate::text::Overlay::default();
    }

    /// Close the open requester (0x23cb0): page 2 is rebuilt from the view picture, so PutGraphic
    /// overlays vanish (docs/re/07 rev 6); subtitles are re-armed. BugFixes (BUGFIXES.md fix 3):
    /// the overlays stay, as they do on a frame without the menu.
    fn close_menu(&mut self) {
        self.front.menu = None;
        if self.enhance.bug_fixes == 0 {
            self.overlay.graphics.clear();
        }
    }

    fn menu_items(&self) -> Vec<Item> {
        let Some(m) = self.front.menu.as_ref() else {
            return Vec::new();
        };
        let l = self.options.language;
        let mk = |r: (i32, i32, i32, i32), label: String, act: Act| Item {
            x0: r.0,
            y0: r.1,
            x1: r.2,
            y1: r.3,
            label,
            act,
            left: false,
            sunken: false,
            hi: false,
            bare: false,
        };
        let mut v = Vec::new();
        match m.page {
            Page::Main => {
                let s = strings(l);
                let acts = [Act::Start(false), Act::Start(true), Act::SavePage, Act::LoadPage, Act::Settings, Act::Quit];
                for (k, act) in acts.iter().enumerate() {
                    v.push(mk(rect(MAIN_BOX, 20, MAIN_Y[k], 170, 10), s[k].to_string(), *act));
                }
                let r = rect(MAIN_BOX, CANCEL.0, CANCEL.1, CANCEL.2, CANCEL.3);
                v.push(mk(r, s[6].to_string(), Act::Cancel));
            }
            Page::Settings => {
                let s = settings_strings(&self.options);
                let acts = [Act::Music, Act::Effects, Act::Subtitles];
                for (k, act) in acts.iter().enumerate() {
                    v.push(mk(rect(SETTINGS_BOX, 25, 30 + 15 * k as i32, 150, 10), s[k + 1].clone(), *act));
                }
                v.push(mk(rect(SETTINGS_BOX, OK.0, OK.1, OK.2, OK.3), "OK".into(), Act::SettingsOk));
            }
            Page::Save | Page::Load => {
                for slot in 0..crate::save::SLOTS {
                    let label: String = if m.page == Page::Save {
                        m.edit.get(slot).cloned().unwrap_or_default()
                    } else {
                        self.slot_description(slot).unwrap_or_default()
                    };
                    let act = if m.page == Page::Save { Act::SaveSlot(slot) } else { Act::LoadSlot(slot) };
                    let mut it = mk(rect(SLOT_BOX, 102, 27 + 11 * slot as i32, 158, 8), label, act);
                    it.left = true;
                    it.sunken = true;
                    it.hi = m.slot == slot as i32;
                    v.push(it);
                }
                let titles = requester_title(m.page, l);
                let y1 = if titles.len() > 1 { 5 } else { 10 };
                let mut t1 = mk(rect(SLOT_BOX, 18, y1, 230, 10), titles.first().copied().unwrap_or("").to_string(), Act::Label);
                let mut t2 = mk(rect(SLOT_BOX, 18, 15, 230, 10), titles.get(1).copied().unwrap_or("").to_string(), Act::Label);
                for t in [&mut t2, &mut t1] {
                    t.bare = true;
                    t.hi = true;
                }
                v.push(t2);
                v.push(t1);
                v.push(mk(rect(SLOT_BOX, CANCEL.0, CANCEL.1, CANCEL.2, CANCEL.3), strings(l)[6].to_string(), Act::SlotCancel));
                v.push(mk(rect(SLOT_BOX, OK.0, OK.1, OK.2, OK.3), "OK".into(), Act::SlotOk));
            }
        }
        v
    }

    /// The 25-character description of a saved slot (the requesters list them, docs/re/10).
    fn slot_description(&self, slot: usize) -> Option<String> {
        self.slot_cache.get(slot).cloned().flatten().map(|(d, _)| d)
    }

    /// Re-read every slot's description and thumbnail from the store (e.g. after the shell
    /// imported or deleted a saved game). Updates an open load / save requester.
    pub fn refresh_slots(&mut self) {
        self.slot_cache = (0..crate::save::SLOTS)
            .map(|s| {
                let b = self.store.load(s)?;
                crate::save::header(&b)
            })
            .collect();
        let descs: Vec<String> = (0..crate::save::SLOTS).map(|s| self.slot_description(s).unwrap_or_default()).collect();
        if let Some(m) = self.front.menu.as_mut() {
            if m.page == Page::Save {
                for (k, d) in descs.into_iter().enumerate() {
                    if m.editing != Some(k) {
                        m.edit[k] = d;
                    }
                }
            }
        }
    }

    /// Open the load / save requester (0x2535e): descriptions from the slots, slot 0
    /// preselected, thumbnail area black.
    fn open_slots(&mut self, p: Page) {
        self.refresh_slots();
        let mut m = Menu::new(p);
        m.edit = (0..crate::save::SLOTS).map(|s| self.slot_description(s).unwrap_or_default()).collect();
        m.slot = 0;
        self.front.menu = Some(m);
    }

    fn set_msg(&mut self, s: String) {
        if let Some(m) = self.front.menu.as_mut() {
            m.message = Some(s);
        }
    }

    fn activate(&mut self, act: Act) {
        match act {
            Act::Start(female) => self.start_new_game(female),
            Act::Settings => self.switch_page(Page::Settings),
            Act::SavePage => {
                if self.front.title {
                    self.set_msg("No game to save".into());
                } else {
                    self.open_slots(Page::Save);
                }
            }
            Act::LoadPage => self.open_slots(Page::Load),
            Act::Quit => {
                if self.front.title {
                    self.close_menu();
                } else {
                    self.go_to_title();
                }
            }
            Act::Cancel | Act::SettingsOk | Act::SlotCancel => self.close_menu(),
            Act::Music => {
                let mut o = self.options;
                o.music = !o.music;
                self.set_options(o);
            }
            Act::Effects => {
                let mut o = self.options;
                o.effects = !o.effects;
                self.set_options(o);
            }
            Act::Subtitles => {
                let mut o = self.options;
                o.subtitles = !o.subtitles;
                self.set_options(o);
            }
            Act::Label => {}
            Act::LoadSlot(slot) => {
                // 0x272e5: highlight, slot := i, its thumbnail; a missing file → slot −1
                let exists = self.slot_cache.get(slot).is_some_and(|x| x.is_some());
                if let Some(m) = self.front.menu.as_mut() {
                    m.slot = if exists { slot as i32 } else { -1 };
                    m.thumb = exists.then_some(slot);
                    m.message = None;
                }
            }
            Act::SaveSlot(slot) => self.start_editing(slot),
            Act::SlotOk => {
                let Some(m) = self.front.menu.as_ref() else { return };
                let (page, slot) = (m.page, m.slot);
                let Ok(slot) = usize::try_from(slot) else {
                    self.set_msg("No game selected!".into());
                    return;
                };
                if page == Page::Save {
                    self.save_slot(slot);
                } else {
                    self.load_slot(slot);
                }
            }
        }
    }

    /// Save slot click (0x27337): its thumbnail, every edit buffer back to its description, the
    /// clicked slot emptied and highlighted — editing starts.
    fn start_editing(&mut self, slot: usize) {
        let descs: Vec<String> = (0..crate::save::SLOTS).map(|s| self.slot_description(s).unwrap_or_default()).collect();
        let exists = self.slot_cache.get(slot).is_some_and(|x| x.is_some());
        if let Some(m) = self.front.menu.as_mut() {
            m.edit = descs;
            if let Some(b) = m.edit.get_mut(slot) {
                b.clear();
            }
            m.slot = slot as i32;
            m.thumb = exists.then_some(slot);
            m.editing = Some(slot);
            m.caret = 0;
            m.name.clear();
            m.message = None;
        }
    }

    fn save_slot(&mut self, slot: usize) {
        let name = self
            .front
            .menu
            .as_ref()
            .and_then(|m| m.edit.get(slot).cloned())
            .unwrap_or_default();
        let data = self.save_state_named(&name);
        match self.store.store(slot, data) {
            Ok(()) => {
                self.close_menu();
                self.refresh_slots();
            }
            Err(e) => self.set_msg(e),
        }
    }

    fn load_slot(&mut self, slot: usize) {
        match self.store.load(slot) {
            Some(b) => match self.load_state(&b) {
                Ok(()) => {
                    self.front = Front::default();
                    self.overlay.graphics.clear();
                }
                Err(e) => self.set_msg(e),
            },
            None => self.set_msg("No game selected!".into()),
        }
    }

    fn switch_page(&mut self, p: Page) {
        let back_to = self.front.menu.as_ref().map(|m| m.page);
        let mut m = Menu::new(p);
        if p == Page::Main {
            // back on the button that opened the sub-requester
            m.sel = match back_to {
                Some(Page::Save) => 2,
                Some(Page::Load) => 3,
                Some(Page::Settings) => 4,
                _ => 6,
            };
        }
        self.front.menu = Some(m);
    }

    /// Keyboard while the front end is active (engine addition — the original requesters are
    /// mouse only): arrows move the selection, Enter / Space activate, left / right toggle
    /// settings, Esc goes back (closes the main menu). While a save slot is being edited, left /
    /// right move the caret and Enter saves.
    pub(crate) fn front_keys(&mut self, _keys: u32, pressed: u32) {
        if self.front.menu.is_none() {
            // title: any key opens the main menu
            if pressed != 0 {
                self.open_menu();
            }
            return;
        }
        let editing = self.front.menu.as_ref().and_then(|m| m.editing);
        if let Some(slot) = editing {
            if pressed & key::ENTER != 0 {
                // Enter ends editing: close, then Save(slot, buffer) at once
                self.save_slot(slot);
                return;
            }
            if let Some(m) = self.front.menu.as_mut() {
                let n = m.edit.get(slot).map_or(0, |b| b.chars().count());
                if pressed & key::LEFT != 0 {
                    m.caret = m.caret.saturating_sub(1);
                }
                if pressed & key::RIGHT != 0 {
                    m.caret = (m.caret + 1).min(n);
                }
            }
            if pressed & (key::LEFT | key::RIGHT) != 0 {
                return;
            }
        }
        let items = self.menu_items();
        let n = items.len().max(1);
        let page = self.front.menu.as_ref().map_or(Page::Main, |m| m.page);
        let sel = self.front.menu.as_ref().map_or(0, |m| m.sel.min(n - 1));
        if pressed & key::ESCAPE != 0 {
            match page {
                Page::Main => self.close_menu(),
                _ => self.switch_page(Page::Main),
            }
            return;
        }
        let selectable = |k: usize| items.get(k).is_some_and(|it| it.act != Act::Label);
        let mut new_sel = sel;
        if pressed & key::UP != 0 {
            new_sel = (sel + n - 1) % n;
            while !selectable(new_sel) && new_sel != sel {
                new_sel = (new_sel + n - 1) % n;
            }
        }
        if pressed & key::DOWN != 0 {
            new_sel = (sel + 1) % n;
            while !selectable(new_sel) && new_sel != sel {
                new_sel = (new_sel + 1) % n;
            }
        }
        if let Some(m) = self.front.menu.as_mut() {
            m.sel = new_sel;
            if pressed & (key::UP | key::DOWN | key::LEFT | key::RIGHT) != 0 {
                m.kbd = true;
                m.message = None;
            }
        }
        let toggle = page == Page::Settings && pressed & (key::LEFT | key::RIGHT) != 0;
        if pressed & (key::ENTER | key::ACTION1) != 0 || toggle {
            if let Some(it) = items.get(new_sel) {
                if !(toggle && matches!(it.act, Act::SettingsOk)) {
                    self.activate(it.act);
                }
            }
        }
    }

    /// Pointer input in framebuffer coordinates (mouse / touch): a press of button bit 0 inside
    /// an item activates it (the original reacts on the press, without hover highlight). While
    /// no menu is open, a click on the title screen opens the main menu; during play the
    /// pointer does nothing (the original's menu is mouse driven, the game itself is not).
    pub fn pointer(&mut self, x: i32, y: i32, buttons: u32) {
        let press = buttons & 1 != 0 && self.front.buttons & 1 == 0;
        self.front.buttons = buttons;
        self.front.pointer_at = Some((x, y));
        if !self.front.active() {
            return;
        }
        if self.front.menu.is_none() {
            if press {
                self.open_menu();
            }
            return;
        }
        let items = self.menu_items();
        let hit = items.iter().position(|it| it.act != Act::Label && x >= it.x0 && x < it.x1 && y >= it.y0 && y < it.y1);
        if press {
            if let Some(k) = hit {
                if let Some(m) = self.front.menu.as_mut() {
                    m.sel = k;
                }
                self.activate(items[k].act);
            }
        }
        self.render();
    }

    /// Typed characters for the save-game name (shells forward text input; '\u{8}' = Backspace,
    /// '\u{7f}' = Delete). On the save requester they edit the slot being edited — typing
    /// without a clicked slot starts editing the selected one.
    pub fn text_input(&mut self, c: char) {
        if !self.text_field_active() {
            return;
        }
        if self.front.menu.as_ref().is_some_and(|m| m.editing.is_none()) {
            let slot = self.front.menu.as_ref().map_or(0, |m| m.slot.max(0) as usize);
            self.start_editing(slot);
        }
        let Some(m) = self.front.menu.as_mut() else {
            return;
        };
        let Some(slot) = m.editing else { return };
        let Some(buf) = m.edit.get_mut(slot) else { return };
        let mut chars: Vec<char> = buf.chars().collect();
        let k = m.caret.min(chars.len());
        match c {
            '\u{8}' => {
                if k > 0 {
                    chars.remove(k - 1);
                    m.caret = k - 1;
                }
            }
            '\u{7f}' => {
                if k < chars.len() {
                    chars.remove(k);
                }
            }
            _ if chars.len() < DESC_MAX && crate::text::Font::index(c) != 0x66 => {
                chars.insert(k, c);
                m.caret = k + 1;
            }
            _ => {}
        }
        *buf = chars.into_iter().collect();
        m.name = buf.clone();
        self.render();
    }

    /// TITLE_S.RAW (32-byte header, 768-byte palette, 320×200 pixels) as the background.
    pub(crate) fn draw_title(&mut self) {
        let raw = self.assets.disc.iso.file("TITLE_S.RAW").map(|b| b.to_vec());
        match raw.as_deref().and_then(|b| b.get(800..800 + WIDTH * HEIGHT)) {
            Some(px) => self.fb.colour.copy_from_slice(px),
            None => self.fb.colour.iter_mut().for_each(|c| *c = 0),
        }
    }

    /// Draw the open requester over the palette plane.
    pub(crate) fn draw_front(&mut self) {
        let Some(m) = self.front.menu.clone() else {
            return;
        };
        let items = self.menu_items();
        let wide = matches!(m.page, Page::Save | Page::Load);
        let bx = match m.page {
            Page::Main => MAIN_BOX,
            Page::Settings => SETTINGS_BOX,
            Page::Save | Page::Load => SLOT_BOX,
        };
        let title_disabled = self.front.title;
        let thumb = m.thumb.and_then(|s| self.slot_cache.get(s).cloned().flatten()).map(|x| x.1);
        let font = &self.font;
        let c = &mut self.fb.colour;
        dialog(c, bx);
        if m.page == Page::Settings {
            // title: pen (L + (w − 6·len)/2, T + 10), colour 0xdd
            let t = settings_strings(&self.options)[0].clone();
            let x = bx.0 + (bx.2 - 6 * t.chars().count() as i32) / 2;
            text(c, font, x, bx.1 + 10, &t, C_TEXT_HI);
        }
        for (k, it) in items.iter().enumerate() {
            let ink = if it.hi || (m.kbd && k == m.sel) {
                C_TEXT_HI
            } else if matches!(it.act, Act::SavePage) && title_disabled {
                C_DARK
            } else {
                C_TEXT
            };
            let mut it = it.clone();
            if matches!(it.act, Act::SaveSlot(_) | Act::LoadSlot(_)) {
                it.label = it.label.chars().take(DESC_MAX).collect();
            }
            item(c, font, &it, ink);
            if let (Act::SaveSlot(s), Some(e)) = (it.act, m.editing) {
                if s == e {
                    let k = m.caret.min(it.label.chars().count());
                    let ch = it.label.chars().nth(k).unwrap_or(' ');
                    caret(c, font, it.x0 + 4 + 6 * k as i32, it.y0, ch);
                }
            }
        }
        if wide {
            // 0x249ac: the slot's 80×50 column-major thumbnail at (35,44), 1:1; none → black
            let (tx, ty) = THUMB_AT;
            fill(c, tx, ty, tx + 79, ty + 49, 0);
            if let Some(thumb) = thumb {
                for x in 0..80usize {
                    for y in 0..50usize {
                        if let Some(&v) = thumb.get(x * 50 + y) {
                            c[(ty as usize + y) * WIDTH + tx as usize + x] = v;
                        }
                    }
                }
            }
        }
        if let Some(msg) = &m.message {
            let x = bx.0 + (bx.2 - 6 * msg.chars().count() as i32) / 2;
            let y = if m.page == Page::Main { bx.1 + bx.3 - 32 } else { bx.1 + bx.3 - 34 };
            text(c, font, x, y, msg, C_TEXT_HI);
        }
        if let Some((x, y)) = self.front.pointer_at {
            cursor(c, x, y);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn main_buttons_match_the_requester_table() {
        // docs/re/10 rev 5: Male (75,45)–(245,55) … Return to DOS (75,130)–(245,140), Cancel (199,155)–(255,167)
        let ys: Vec<i32> = MAIN_Y.iter().map(|&y| rect(MAIN_BOX, 20, y, 170, 10).1).collect();
        assert_eq!(ys, vec![45, 60, 75, 90, 105, 130]);
        assert_eq!(rect(MAIN_BOX, 20, 0x14, 170, 10), (75, 45, 245, 55));
        assert_eq!(rect(MAIN_BOX, CANCEL.0, CANCEL.1, CANCEL.2, CANCEL.3), (199, 155, 255, 167));
    }
    #[test]
    fn settings_and_slot_requesters_match_rev6() {
        // settings: box (60,48)–(259,151), Music (85,78)–(235,88), Sound (85,93), Subtitles
        // (85,108), OK (70,132)–(126,144)
        assert_eq!(rect(SETTINGS_BOX, 25, 30, 150, 10), (85, 78, 235, 88));
        assert_eq!(rect(SETTINGS_BOX, 25, 60, 150, 10), (85, 108, 235, 118));
        assert_eq!(rect(SETTINGS_BOX, OK.0, OK.1, OK.2, OK.3), (70, 132, 126, 144));
        assert_eq!((SETTINGS_BOX.0, SETTINGS_BOX.1), ((320 - 200) / 2, (200 - 104) / 2));
        // load / save: box (25,17)–(294,181), slot i (127, 44+11i)–(285, 52+11i), Cancel
        // (229,162)–(285,174), OK (35,162)–(91,174), title lines (43,27) / (43,32)
        assert_eq!(rect(SLOT_BOX, 102, 27, 158, 8), (127, 44, 285, 52));
        assert_eq!(rect(SLOT_BOX, 102, 27 + 99, 158, 8), (127, 143, 285, 151));
        assert_eq!(rect(SLOT_BOX, CANCEL.0, CANCEL.1, CANCEL.2, CANCEL.3), (229, 162, 285, 174));
        assert_eq!(rect(SLOT_BOX, OK.0, OK.1, OK.2, OK.3), (35, 162, 91, 174));
        assert_eq!(rect(SLOT_BOX, 18, 10, 230, 10), (43, 27, 273, 37));
        assert_eq!(settings_strings(&Options::default())[1], "Music                 ON");
        assert!(settings_strings(&Options::default()).iter().skip(1).all(|s| s.chars().count() == 24));
        // the accents are the patched bytes (0xe4 / 0xfc Latin-1, 0x85 CP437)
        assert!(requester_title(Page::Load, Lang::Fr)[0].contains('\u{85}'));
        assert!(strings(Lang::De)[5].contains('\u{fc}'));
    }
    #[test]
    fn sunken_slot_frame() {
        let mut c = vec![0u8; WIDTH * HEIGHT];
        let f = crate::text::Font::new();
        let (l, t, r, b) = rect(SLOT_BOX, 102, 27, 158, 8);
        let it = Item { x0: l, y0: t, x1: r, y1: b, label: "CONTROL START".into(), act: Act::Label, left: true, sunken: true, hi: true, bare: false };
        item(&mut c, &f, &it, C_TEXT_HI);
        let px = |c: &[u8], x: usize, y: usize| c[y * WIDTH + x];
        // dark top / left, light bottom / right; text from x 131
        assert_eq!(px(&c, 126, 48), C_DARK);
        assert_eq!(px(&c, 200, 43), C_DARK);
        assert_eq!(px(&c, 285, 48), C_LIGHT);
        assert_eq!(px(&c, 200, 52), C_LIGHT);
        assert!((131..137).any(|x| (44..52).any(|y| px(&c, x, y) == C_TEXT_HI)));
        assert!((127..131).all(|x| (44..52).all(|y| px(&c, x, y) == C_BODY)));
    }
    #[test]
    fn frame_and_text_positions() {
        let mut c = vec![0u8; WIDTH * HEIGHT];
        dialog(&mut c, MAIN_BOX);
        let px = |c: &[u8], x: usize, y: usize| c[y * WIDTH + x];
        // column 55 rows 25–174 light, row 25 light, column 264 rows 26–174 dark, row 174 x 56–264 dark
        assert!((25..175).all(|y| px(&c, 55, y) == C_LIGHT));
        assert!((55..265).all(|x| px(&c, x, 25) == C_LIGHT));
        assert!((26..175).all(|y| px(&c, 264, y) == C_DARK));
        assert!((56..265).all(|x| px(&c, x, 174) == C_DARK));
        assert_eq!(px(&c, 100, 100), C_BODY);
        let f = crate::text::Font::new();
        let (l, t, r, b) = rect(MAIN_BOX, 20, 0x14, 170, 10);
        let it = Item { x0: l, y0: t, x1: r, y1: b, label: "Start game (Male)".into(), act: Act::Cancel, left: false, sunken: false, hi: false, bare: false };
        item(&mut c, &f, &it, C_TEXT);
        // light column 74 rows 44–55 and row 44 x 74–245; dark column 245 rows 45–54 and row 55 x 75–245
        assert!((44..56).all(|y| px(&c, 74, y) == C_LIGHT));
        assert!((74..246).all(|x| px(&c, x, 44) == C_LIGHT));
        assert!((45..55).all(|y| px(&c, 245, y) == C_DARK));
        assert!((75..246).all(|x| px(&c, x, 55) == C_DARK));
        // text at (109, 46): the stand-in glyph is a block in columns 1–4, rows 1–6 → (110, 47)
        assert_eq!(px(&c, 110, 47), C_TEXT);
        assert_eq!(px(&c, 109, 47), C_BODY);
        assert_eq!(px(&c, 110, 46), C_BODY);
    }
}
