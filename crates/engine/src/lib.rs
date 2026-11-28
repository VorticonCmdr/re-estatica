//! Platform-independent Ecstatica engine.
//!
//! The contract with every platform shell (WASM, desktop) is deliberately tiny:
//!   * hand the engine the bytes of the CD image,
//!   * call [`Game::tick`] with the current input state and elapsed time,
//!   * blit [`Game::framebuffer`] (320×200, 0xAABBGGRR = RGBA bytes in memory order),
//!   * pull interleaved stereo f32 samples from [`Game::mix_audio`].
//!
//! No I/O, threads, clocks or platform APIs in this crate.
//!
//! Optional extras for shells (milestone 3): [`Game::pointer`] (mouse / touch in framebuffer
//! coordinates for the menus), [`Game::text_input`] (typed characters for the save-game name),
//! [`Game::save_state`] / [`Game::load_state`] (the original `saved\NNNN.ecs` layout),
//! [`Game::set_save_store`] (where the menu's ten save slots live; in memory by default) and
//! [`Game::options`] / [`Game::set_options`] (music, effects, subtitles, language, detail).
//!
//! Milestone 4: [`Game::menu_page`] / [`Game::text_field_active`] (which requester is open,
//! whether it takes typing), [`Game::movement_mode`] (sneak / walk / run), [`Game::subtitles`],
//! [`Game::refresh_slots`] (after the shell changed the save store) and
//! [`Game::set_key_chords`] (keyboard chord fallbacks, off by default).

#![forbid(unsafe_code)]

pub mod actor;
pub mod anim;
pub mod assets;
pub mod audio;
pub mod behave;
pub mod camera;
pub mod combat;
pub mod debug;
pub mod enhance;
pub mod enhanced;
pub mod fixed;
pub mod game;
pub mod host;
pub mod math;
pub mod menu;
pub mod music;
pub mod png;
pub mod raster;
pub mod save;
pub mod scene;
pub mod script;
pub mod text;
pub mod thing;
pub mod timestep;
pub mod world;

pub use game::{Game, MoveMode};
pub use menu::{Lang, Options, Page as MenuPage};
pub use save::{MemoryStore, SaveStore, SLOTS};

pub const WIDTH: usize = 320;
pub const HEIGHT: usize = 200;
pub const PIXELS: usize = WIDTH * HEIGHT;

/// Bit flags for [`Input::keys`]. Shells map physical keys onto these.
pub mod key {
    pub const UP: u32 = 1 << 0;
    pub const DOWN: u32 = 1 << 1;
    pub const LEFT: u32 = 1 << 2;
    pub const RIGHT: u32 = 1 << 3;
    /// The three original "mode" keys (walk / run / sneak style modifiers and attacks).
    pub const ACTION1: u32 = 1 << 4;
    pub const ACTION2: u32 = 1 << 5;
    pub const ACTION3: u32 = 1 << 6;
    pub const ESCAPE: u32 = 1 << 7;
    pub const ENTER: u32 = 1 << 8;
    /// Numeric keypad keys of the original's keyboard table (docs/re/04, 09): KP7 hit left, KP9
    /// hit right swing, KP5 dodge, KP1 / KP3 left / right hand (pick up / put down). Arrows are
    /// KP8/2/4/6, ACTION1 is SPACE. Optional chords for shells without a keypad
    /// ([`Game::set_key_chords`], off by default): SPACE + LEFT / RIGHT / DOWN give KP7 / KP9 /
    /// KP5, ACTION2 / ACTION3 act as KP1 / KP3.
    pub const KP7: u32 = 1 << 9;
    pub const KP9: u32 = 1 << 10;
    pub const KP5: u32 = 1 << 11;
    /// F1…F12 occupy bits 12…23.
    pub const F1: u32 = 1 << 12;
    pub const KP1: u32 = 1 << 24;
    pub const KP3: u32 = 1 << 25;
    /// SPACE (= ACTION1): idle fight stands, skips the intro.
    pub const SPACE: u32 = ACTION1;
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Input {
    /// Keys currently held (see [`key`]).
    pub keys: u32,
}
