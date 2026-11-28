//! WASM shell: plain C-ABI exports, no wasm-bindgen, no external crates.
//!
//! The JavaScript side (`src/play.ts`) drives everything through these exports:
//!
//! | export                                   | meaning                                                         |
//! |------------------------------------------|-----------------------------------------------------------------|
//! | `ecs_alloc(len) -> ptr`                  | allocate `len` bytes (align 1) in linear memory                 |
//! | `ecs_free(ptr, len)`                     | free a block from `ecs_alloc` that was *not* handed to init     |
//! | `ecs_init(ptr, len) -> i32`              | take ownership of an `ecs_alloc(len)` block holding the ISO and |
//! |                                          | start the game; 0 = ok, 1 = engine error, 2 = bad args          |
//! | `ecs_error_ptr() / ecs_error_len()`      | UTF-8 message of the last error (or panic)                      |
//! | `ecs_tick(keys, dt_ms)`                  | advance one frame (`keys` = `engine::key` bit set)              |
//! | `ecs_frame_ptr()`                        | 320×200 RGBA bytes, valid until the next export call            |
//! | `ecs_frame_width() / ecs_frame_height()` | framebuffer dimensions                                          |
//! | `ecs_audio(out, frames, rate)`           | write `frames` interleaved stereo f32 samples to `out`          |
//! | `ecs_pointer(x, y, buttons)`             | mouse / touch in framebuffer coords (bit 0 = primary button)    |
//! | `ecs_text_input(codepoint)`              | typed character for the save name (8 = backspace)               |
//! | `ecs_text_field_active() -> u32`         | 1 while the save requester takes typed text (its name field)    |
//! | `ecs_menu_page() -> u32`                 | open requester: 0 none, 1 main, 2 settings, 3 save, 4 load      |
//! | `ecs_movement_mode() -> u32`             | hero movement mode: 0 sneak, 1 walk, 2 run                      |
//! | `ecs_refresh_slots()`                    | re-read the save slots (after the page changed the store)       |
//! | `ecs_set_key_chords(on)`                 | SPACE+arrow / ACTION2/3 keypad chord fallbacks (default off)    |
//! | `ecs_state() -> u32`                     | bit 0 menu/title open, 1 title, 2 intro playing, 3 hero control |
//! | `ecs_options() -> u32`                   | packed options (see [`pack_options`])                           |
//! | `ecs_set_options(bits)`                  | apply packed options                                            |
//! | `ecs_open_menu() / ecs_go_to_title()`    | front-end shortcuts                                             |
//! | `ecs_start_new_game(female)`             | new game (0 = male, 1 = female)                                 |
//! | `ecs_save_state(name_ptr, name_len)`     | serialise the game → length; bytes at `ecs_buf_ptr()`           |
//! | `ecs_load_state(ptr, len) -> i32`        | restore a `.ecs` file; 0 = ok, 1 = error (`ecs_error_*`)        |
//! | `ecs_save_header(ptr, len) -> i32`       | description → `ecs_str_*` (returns its length, −1 = invalid);   |
//! |                                          | 80×50 RGBA thumbnail (row-major) at `ecs_buf_ptr()`             |
//! | `ecs_action_name() -> len`               | hero's running action name → `ecs_str_*` (diagnostics)          |
//! | `ecs_subtitles() -> len`                 | subtitle lines on screen ('\n'-joined) → `ecs_str_*`           |
//! | `ecs_buf_ptr() / ecs_buf_len()`          | last byte result                                                |
//! | `ecs_str_ptr() / ecs_str_len()`          | last UTF-8 string result                                        |
//!
//! Imports (`env`):
//! * `ecs_panic(ptr, len)`: the panic hook calls it with the formatted panic message right
//!   before the module traps (`panic = "abort"`), so the page can show what went wrong instead
//!   of a bare `RuntimeError: unreachable`.
//! * `ecs_store_save(slot, ptr, len) -> i32` (0 = ok) and `ecs_store_load(slot, out, cap) -> i32`
//!   (slot length, −1 = empty; copies only when `len <= cap`): the menu's save slots. The page
//!   answers both synchronously from an in-memory map it mirrors to IndexedDB. They must not call
//!   back into the module.

use std::alloc::{alloc, dealloc, Layout};
use std::cell::UnsafeCell;

use ecstatica_engine::{Game, Input, Lang, MoveMode, Options, SaveStore, HEIGHT, WIDTH};

#[link(wasm_import_module = "env")]
extern "C" {
    fn ecs_panic(ptr: *const u8, len: usize);
    fn ecs_store_save(slot: u32, ptr: *const u8, len: usize) -> i32;
    fn ecs_store_load(slot: u32, out: *mut u8, cap: usize) -> i32;
}

/// Save slots kept by the page (in-memory map mirrored to IndexedDB on the JS side).
struct JsStore;

impl SaveStore for JsStore {
    fn load(&mut self, slot: usize) -> Option<Vec<u8>> {
        // SAFETY: the import only reads its arguments / writes at most `cap` bytes to `out`.
        let n = unsafe { ecs_store_load(slot as u32, std::ptr::null_mut(), 0) };
        if n < 0 {
            return None;
        }
        let mut v = vec![0u8; n as usize];
        let m = unsafe { ecs_store_load(slot as u32, v.as_mut_ptr(), v.len()) };
        (m == n).then_some(v)
    }
    fn store(&mut self, slot: usize, data: Vec<u8>) -> Result<(), String> {
        match unsafe { ecs_store_save(slot as u32, data.as_ptr(), data.len()) } {
            0 => Ok(()),
            e => Err(format!("Saving failed ({e})")),
        }
    }
}

/// Single-threaded global (wasm32-unknown-unknown has no threads here).
struct Global<T>(UnsafeCell<T>);
unsafe impl<T> Sync for Global<T> {}

struct State {
    game: Option<Game>,
    error: String,
    audio: Vec<f32>,
    hook_installed: bool,
    /// Last byte result (`ecs_buf_*`).
    buf: Vec<u8>,
    /// Last string result (`ecs_str_*`).
    text: String,
}

static STATE: Global<State> = Global(UnsafeCell::new(State {
    game: None,
    error: String::new(),
    audio: Vec::new(),
    hook_installed: false,
    buf: Vec::new(),
    text: String::new(),
}));

#[allow(clippy::mut_from_ref)]
fn state() -> &'static mut State {
    // SAFETY: single-threaded; exports are never re-entered.
    unsafe { &mut *STATE.0.get() }
}

fn install_panic_hook() {
    let s = state();
    if s.hook_installed {
        return;
    }
    s.hook_installed = true;
    std::panic::set_hook(Box::new(|info| {
        let msg = info.to_string();
        // Keep a copy for `ecs_error_ptr/len` too (memory is still readable after the trap).
        // Avoid touching `state()` mutably beyond this field: we may be mid-borrow.
        unsafe {
            let st = &mut *STATE.0.get();
            st.error = msg;
            ecs_panic(st.error.as_ptr(), st.error.len());
        }
    }));
}

fn byte_layout(len: usize) -> Option<Layout> {
    Layout::array::<u8>(len.max(1)).ok()
}

/// Allocate `len` bytes. Returns null on failure (e.g. out of memory).
#[no_mangle]
pub extern "C" fn ecs_alloc(len: usize) -> *mut u8 {
    install_panic_hook();
    match byte_layout(len) {
        // SAFETY: non-zero size layout.
        Some(l) => unsafe { alloc(l) },
        None => std::ptr::null_mut(),
    }
}

/// Free a block obtained from [`ecs_alloc`] with the same `len`.
///
/// # Safety
/// Pointer arguments must be null or point to `len` valid bytes of this module's memory.
#[no_mangle]
pub unsafe extern "C" fn ecs_free(ptr: *mut u8, len: usize) {
    if ptr.is_null() {
        return;
    }
    if let Some(l) = byte_layout(len) {
        dealloc(ptr, l);
    }
}

/// Start the game from an ISO image previously written into an `ecs_alloc(len)` block.
/// Ownership of the block always passes to the engine (do not `ecs_free` it afterwards),
/// so the 63 MB image exists exactly once in linear memory.
///
/// # Safety
/// Pointer arguments must be null or point to `len` valid bytes of this module's memory.
#[no_mangle]
pub unsafe extern "C" fn ecs_init(ptr: *mut u8, len: usize) -> i32 {
    install_panic_hook();
    let s = state();
    s.game = None;
    s.error.clear();
    if ptr.is_null() || len == 0 {
        s.error.push_str("ecs_init: empty ISO buffer");
        return 2;
    }
    // SAFETY: the block was allocated by `ecs_alloc(len)` → layout = array::<u8>(len), which is
    // exactly what a Vec<u8> with capacity `len` deallocates with.
    let iso = Vec::from_raw_parts(ptr, len, len);
    match Game::new(iso) {
        Ok(mut g) => {
            g.set_save_store(Box::new(JsStore));
            s.game = Some(g);
            0
        }
        Err(e) => {
            s.error = e;
            1
        }
    }
}

#[no_mangle]
pub extern "C" fn ecs_error_ptr() -> *const u8 {
    state().error.as_ptr()
}

#[no_mangle]
pub extern "C" fn ecs_error_len() -> usize {
    state().error.len()
}

/// Advance the simulation by `dt_ms` and render one frame. No-op before a successful init.
#[no_mangle]
pub extern "C" fn ecs_tick(keys: u32, dt_ms: u32) {
    if let Some(g) = state().game.as_mut() {
        g.tick(Input { keys }, dt_ms);
    }
}

/// Pointer to the current frame (WIDTH×HEIGHT×4 RGBA bytes), or null before init.
#[no_mangle]
pub extern "C" fn ecs_frame_ptr() -> *const u8 {
    match state().game.as_ref() {
        Some(g) => g.framebuffer().as_ptr() as *const u8,
        None => std::ptr::null(),
    }
}

#[no_mangle]
pub extern "C" fn ecs_frame_width() -> u32 {
    state().game.as_ref().map_or(WIDTH, |g| g.frame_size().0) as u32
}

/// Read an enhancement setting by id (`ecstatica_engine::enhance::Setting`); 0 = original.
#[no_mangle]
pub extern "C" fn ecs_enhancement(id: u32) -> i32 {
    state().game.as_ref().map_or(0, |g| g.enhancement(id))
}

/// Set an enhancement setting by id; the value is clamped to the setting's range.
#[no_mangle]
pub extern "C" fn ecs_set_enhancement(id: u32, value: i32) {
    if let Some(g) = state().game.as_mut() {
        g.set_enhancement(id, value);
    }
}

/// 1 while the engine draws a new (interpolated) picture on every `ecs_tick` (SmoothAnimation):
/// the shell should tick at display rate. 0: pictures change only at the 18.2 Hz logic rate.
#[no_mangle]
pub extern "C" fn ecs_wants_display_rate() -> u32 {
    state().game.as_ref().is_some_and(|g| g.wants_display_rate()) as u32
}

#[no_mangle]
pub extern "C" fn ecs_frame_height() -> u32 {
    state().game.as_ref().map_or(HEIGHT, |g| g.frame_size().1) as u32
}

/// Write `frames` interleaved stereo f32 samples (`frames * 8` bytes) at `sample_rate` Hz to
/// `out`. `out` needs no particular alignment. Writes silence before init.
///
/// # Safety
/// Pointer arguments must be null or point to `len` valid bytes of this module's memory.
#[no_mangle]
pub unsafe extern "C" fn ecs_audio(out: *mut u8, frames: usize, sample_rate: u32) {
    if out.is_null() || frames == 0 {
        return;
    }
    let s = state();
    let n = frames * 2;
    s.audio.clear();
    s.audio.resize(n, 0.0);
    if let Some(g) = s.game.as_mut() {
        g.mix_audio(&mut s.audio, sample_rate);
    }
    std::ptr::copy_nonoverlapping(s.audio.as_ptr() as *const u8, out, n * 4);
}

// ───────────────────────────── milestone-3 API ─────────────────────────────

/// Mouse / touch in framebuffer coordinates (0…319, 0…199); `buttons` bit 0 = primary.
#[no_mangle]
pub extern "C" fn ecs_pointer(x: i32, y: i32, buttons: u32) {
    if let Some(g) = state().game.as_mut() {
        g.pointer(x, y, buttons);
    }
}

/// A typed character (Unicode scalar) for the save-game name; 8 deletes the last one.
#[no_mangle]
pub extern "C" fn ecs_text_input(codepoint: u32) {
    if let (Some(g), Some(c)) = (state().game.as_mut(), char::from_u32(codepoint)) {
        g.text_input(c);
    }
}

/// Does the open requester take typed text (the save requester's name field)?
#[no_mangle]
pub extern "C" fn ecs_text_field_active() -> u32 {
    state().game.as_ref().is_some_and(|g| g.text_field_active()) as u32
}

/// The open requester: 0 none (game or bare title screen), 1 main menu, 2 settings, 3 save,
/// 4 load.
#[no_mangle]
pub extern "C" fn ecs_menu_page() -> u32 {
    use ecstatica_engine::MenuPage;
    match state().game.as_ref().and_then(|g| g.menu_page()) {
        None => 0,
        Some(MenuPage::Main) => 1,
        Some(MenuPage::Settings) => 2,
        Some(MenuPage::Save) => 3,
        Some(MenuPage::Load) => 4,
    }
}

/// The hero's movement mode (the F1–F4 / F5–F8 / F9–F12 groups): 0 sneak, 1 walk, 2 run.
#[no_mangle]
pub extern "C" fn ecs_movement_mode() -> u32 {
    match state().game.as_ref().map(|g| g.movement_mode()) {
        Some(MoveMode::Sneak) => 0,
        Some(MoveMode::Walk) => 1,
        _ => 2,
    }
}

/// Re-read the save slots' descriptions / thumbnails (after the page imported or deleted one).
/// Must not be called from inside the store imports.
#[no_mangle]
pub extern "C" fn ecs_refresh_slots() {
    if let Some(g) = state().game.as_mut() {
        g.refresh_slots();
        if g.menu_open() {
            g.render();
        }
    }
}

/// Enable (1) or disable (0, the default) the keyboard chord fallbacks: SPACE + LEFT / RIGHT /
/// DOWN as keypad 7 / 9 / 5 and ACTION2 / ACTION3 as keypad 1 / 3.
#[no_mangle]
pub extern "C" fn ecs_set_key_chords(on: u32) {
    if let Some(g) = state().game.as_mut() {
        g.set_key_chords(on != 0);
    }
}

/// Bit 0 = menu or title showing (game paused), 1 = title screen, 2 = intro playing,
/// 3 = hero under player control.
#[no_mangle]
pub extern "C" fn ecs_state() -> u32 {
    match state().game.as_ref() {
        Some(g) => {
            (g.menu_open() as u32)
                | (g.front_is_title() as u32) << 1
                | (g.intro_playing() as u32) << 2
                | (g.hero_has_control() as u32) << 3
        }
        None => 0,
    }
}

/// Options packed as bit 0 music, bit 1 effects, bit 2 subtitles, bits 4–5 language
/// (0 English, 1 German, 2 French), bits 8–9 detail (0 low … 2 high).
fn pack_options(o: &Options) -> u32 {
    let lang = match o.language {
        Lang::En => 0,
        Lang::De => 1,
        Lang::Fr => 2,
    };
    (o.music as u32) | (o.effects as u32) << 1 | (o.subtitles as u32) << 2 | lang << 4 | (o.detail.min(2) as u32) << 8
}

fn unpack_options(b: u32) -> Options {
    Options {
        music: b & 1 != 0,
        effects: b & 2 != 0,
        subtitles: b & 4 != 0,
        language: match (b >> 4) & 3 {
            1 => Lang::De,
            2 => Lang::Fr,
            _ => Lang::En,
        },
        detail: ((b >> 8) & 3).min(2) as u8,
    }
}

#[no_mangle]
pub extern "C" fn ecs_options() -> u32 {
    state().game.as_ref().map_or_else(|| pack_options(&Options::default()), |g| pack_options(&g.options()))
}

#[no_mangle]
pub extern "C" fn ecs_set_options(bits: u32) {
    if let Some(g) = state().game.as_mut() {
        let o = unpack_options(bits);
        if o != g.options() {
            g.set_options(o);
            g.render();
        }
    }
}

#[no_mangle]
pub extern "C" fn ecs_open_menu() {
    if let Some(g) = state().game.as_mut() {
        if !g.menu_open() {
            g.open_menu();
            g.render();
        }
    }
}

#[no_mangle]
pub extern "C" fn ecs_go_to_title() {
    if let Some(g) = state().game.as_mut() {
        g.go_to_title();
        g.render();
    }
}

#[no_mangle]
pub extern "C" fn ecs_start_new_game(female: u32) {
    if let Some(g) = state().game.as_mut() {
        g.start_new_game(female != 0);
        g.render();
    }
}

/// Serialise the current game (`name` = description, empty = the engine's default). Returns the
/// length; the bytes are at [`ecs_buf_ptr`].
///
/// # Safety
/// Pointer arguments must be null or point to `len` valid bytes of this module's memory.
#[no_mangle]
pub unsafe extern "C" fn ecs_save_state(name_ptr: *const u8, name_len: usize) -> usize {
    let s = state();
    let Some(g) = s.game.as_ref() else {
        s.buf.clear();
        return 0;
    };
    let name = if name_ptr.is_null() || name_len == 0 {
        String::new()
    } else {
        String::from_utf8_lossy(std::slice::from_raw_parts(name_ptr, name_len)).into_owned()
    };
    s.buf = if name.trim().is_empty() { g.save_state() } else { g.save_state_named(name.trim()) };
    s.buf.len()
}

/// Restore a saved game (`.ecs` bytes in an `ecs_alloc` block the caller frees). 0 = ok,
/// 1 = rejected (message at `ecs_error_*`; the running game is unchanged), 2 = bad args.
///
/// # Safety
/// Pointer arguments must be null or point to `len` valid bytes of this module's memory.
#[no_mangle]
pub unsafe extern "C" fn ecs_load_state(ptr: *const u8, len: usize) -> i32 {
    let s = state();
    let Some(g) = s.game.as_mut() else {
        return 2;
    };
    if ptr.is_null() {
        return 2;
    }
    match g.load_state(std::slice::from_raw_parts(ptr, len)) {
        Ok(()) => {
            g.render();
            0
        }
        Err(e) => {
            s.error = e;
            1
        }
    }
}

/// Description and thumbnail of a saved game. Returns the description length (string at
/// `ecs_str_*`) or −1 when the bytes are not a saved game; the 80×50 thumbnail is converted to
/// RGBA (row-major, 16000 bytes) at [`ecs_buf_ptr`].
///
/// # Safety
/// Pointer arguments must be null or point to `len` valid bytes of this module's memory.
#[no_mangle]
pub unsafe extern "C" fn ecs_save_header(ptr: *const u8, len: usize) -> i32 {
    let s = state();
    s.buf.clear();
    s.text.clear();
    if ptr.is_null() {
        return -1;
    }
    let Some((desc, thumb)) = ecstatica_engine::save::header(std::slice::from_raw_parts(ptr, len)) else {
        return -1;
    };
    s.text = desc;
    if let Some(g) = s.game.as_ref() {
        let pal = &g.assets.pal32;
        s.buf.resize(80 * 50 * 4, 0);
        for y in 0..50 {
            for x in 0..80 {
                let c = pal[thumb.get(x * 50 + y).copied().unwrap_or(0) as usize];
                s.buf[(y * 80 + x) * 4..(y * 80 + x) * 4 + 4].copy_from_slice(&c.to_le_bytes());
            }
        }
    }
    s.text.len() as i32
}

/// The hero's running action name (diagnostics / automated checks) → `ecs_str_*`.
#[no_mangle]
pub extern "C" fn ecs_action_name() -> usize {
    let s = state();
    s.text = s.game.as_ref().map(|g| g.action_name()).unwrap_or_default();
    s.text.len()
}

/// The subtitle lines currently on screen, top to bottom, joined by '\n' → `ecs_str_*`
/// (diagnostics; also usable for a screen-reader live region).
#[no_mangle]
pub extern "C" fn ecs_subtitles() -> usize {
    let s = state();
    s.text.clear();
    if let Some(g) = s.game.as_ref() {
        s.text = g.subtitles().join("\n");
    }
    s.text.len()
}

#[no_mangle]
pub extern "C" fn ecs_buf_ptr() -> *const u8 {
    state().buf.as_ptr()
}

#[no_mangle]
pub extern "C" fn ecs_buf_len() -> usize {
    state().buf.len()
}

#[no_mangle]
pub extern "C" fn ecs_str_ptr() -> *const u8 {
    state().text.as_ptr()
}

#[no_mangle]
pub extern "C" fn ecs_str_len() -> usize {
    state().text.len()
}
