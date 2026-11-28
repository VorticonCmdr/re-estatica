import './styles.css';
import './play.css';
import { h, clear, button, segmented, fmtBytes, persisted, download } from './ui/dom.ts';
import { Engine, EngineCrash, Key, type Options, type Lang, packOptions, unpackOptions } from './play-engine.ts';
import { AudioOut } from './play-audio.ts';
import { SaveSlots, SLOTS } from './play-saves.ts';
import { Gamepads } from './play-gamepad.ts';
import {
  GROUPS, SETTINGS, ID, type Setting, type Values, ORIGINAL, enhancedPreset, isOriginal, sameValues, countChanged,
  blockedBy, loadValues, saveValues, clampValue,
} from './play-enhance.ts';

import { CACHED_LABEL, ISO_URL, cachedIso, forgetIso, rememberIso } from './iso-cache.ts';
const WASM_URL = `${import.meta.env.BASE_URL}ecstatica.wasm`;
const root = document.getElementById('app')!;
/** The original screen: pointer coordinates are always in this space, whatever the render scale. */
const ORIG_W = 320, ORIG_H = 200;

// ───────────────────────────── icons (same stroke language as the viewer) ─────────────────────────────
const svg = (d: string) =>
  `<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">${d}</svg>`;
const ICONS = {
  back: svg('<path d="M14.5 6 8.5 12l6 6"/>'),
  gear: svg('<circle cx="12" cy="12" r="3"/><path d="M12 2.8v2.4M12 18.8v2.4M4.2 7.5l2.1 1.2M17.7 15.3l2.1 1.2M4.2 16.5l2.1-1.2M17.7 8.7l2.1-1.2"/><circle cx="12" cy="12" r="6.3"/>'),
  download: svg('<path d="M12 4v11M7.5 11 12 15.5 16.5 11M5 19.5h14"/>'),
  upload: svg('<path d="M12 15.5V4.5M7.5 9 12 4.5 16.5 9M5 19.5h14"/>'),
  trash: svg('<path d="M5 7h14M10 7V5h4v2M7 7l1 12.5h8L17 7"/>'),
  sound: svg('<path d="M4 9.5v5h3.5L12 18.5v-13L7.5 9.5z"/><path d="M15.5 9a4 4 0 0 1 0 6M18 6.5a7.5 7.5 0 0 1 0 11"/>'),
  muted: svg('<path d="M4 9.5v5h3.5L12 18.5v-13L7.5 9.5z"/><path d="m16 9.5 5 5M21 9.5l-5 5"/>'),
  full: svg('<path d="M4 9V5.5A1.5 1.5 0 0 1 5.5 4H9M15 4h3.5A1.5 1.5 0 0 1 20 5.5V9M20 15v3.5a1.5 1.5 0 0 1-1.5 1.5H15M9 20H5.5A1.5 1.5 0 0 1 4 18.5V15"/>'),
  exitFull: svg('<path d="M9 4v3.5A1.5 1.5 0 0 1 7.5 9H4M15 4v3.5A1.5 1.5 0 0 0 16.5 9H20M20 15h-3.5a1.5 1.5 0 0 0-1.5 1.5V20M4 15h3.5A1.5 1.5 0 0 1 9 16.5V20"/>'),
  pulse: svg('<path d="M3 12h4l2.5-6 5 12 2.5-6h4"/>'),
  keyboard: svg('<rect x="2.5" y="6" width="19" height="12" rx="2.5"/><path d="M6.5 10h.01M10 10h.01M13.5 10h.01M17 10h.01M7 14h10"/>'),
  pad: svg('<rect x="2.5" y="7" width="19" height="10" rx="5"/><path d="M7.5 10.5v3M6 12h3"/><circle cx="15.5" cy="11" r=".6" fill="currentColor"/><circle cx="17.5" cy="13" r=".6" fill="currentColor"/>'),
  spark: svg('<path d="M12 3.5c.6 4.3 2.2 5.9 6.5 6.5-4.3.6-5.9 2.2-6.5 6.5-.6-4.3-2.2-5.9-6.5-6.5 4.3-.6 5.9-2.2 6.5-6.5z"/><path d="M18.5 15.5c.25 1.6.9 2.25 2.5 2.5-1.6.25-2.25.9-2.5 2.5-.25-1.6-.9-2.25-2.5-2.5 1.6-.25 2.25-.9 2.5-2.5z"/>'),
  orig: svg('<ellipse cx="12" cy="8" rx="3.6" ry="4.2"/><ellipse cx="12" cy="17" rx="6" ry="3.8"/>'),
  explorer: svg('<rect x="4" y="4" width="7" height="7" rx="1.5"/><rect x="13" y="4" width="7" height="7" rx="1.5"/><rect x="4" y="13" width="7" height="7" rx="1.5"/><rect x="13" y="13" width="7" height="7" rx="1.5"/>'),
};
type Ic = keyof typeof ICONS;
const ico = (n: Ic) => h('span', { class: 'ico', html: ICONS[n] });
function iconBtn(n: Ic, title: string, onClick: () => void, cls = '') {
  const b = h('button', { class: 'btn btn-icon ' + cls, type: 'button', title, 'aria-label': title,
    onclick: (e: MouseEvent) => { onClick(); if (e.detail) (e.currentTarget as HTMLElement).blur(); } }, ico(n));
  return Object.assign(b, { setIcon: (m: Ic) => { b.firstElementChild!.innerHTML = ICONS[m]; } });
}

// ───────────────────────────── boot ─────────────────────────────
async function boot() {
  const bar = h('i');
  const status = h('small', null, 'loading engine …');
  const card = h('div', { class: 'boot-card' },
    h('div', { class: 'sigil' }, h('i'), h('i'), h('i'), h('i')),
    h('h1', null, 'E', h('em', null, 'c'), 'statica'),
    h('p', null, 'The 1994 original, running on a from-scratch reimplementation of its engine — straight from your CD image, in the browser.'),
    h('div', { class: 'progress' }, bar), status,
    h('a', { class: 'boot-back', href: './viewer.html' }, ico('back'), 'Asset Explorer'));
  clear(root); root.appendChild(h('div', { class: 'boot' }, card));

  let engine: Engine;
  const saves = await SaveSlots.open(); // persisted slots are in memory before ecs_init
  try {
    engine = await Engine.load(WASM_URL, saves);
  } catch (err) {
    card.querySelector('.progress')?.remove(); status.remove();
    card.insertBefore(h('div', { class: 'drop' }, h('b', null, 'The engine could not be loaded'), h('div', { class: 'err' }, String((err as Error).message ?? err))),
      card.querySelector('.boot-back'));
    return;
  }

  const progress = (total: number) => (loaded: number) => {
    const b = card.querySelector<HTMLElement>('.progress > i'), s = card.querySelector('small');
    if (b) b.style.width = total ? `${Math.min(100, (loaded / total) * 100)}%` : '60%';
    if (s) s.textContent = `${fmtBytes(loaded)}${total ? ' / ' + fmtBytes(total) : ''}`;
  };
  const start: Start = async (stream, total, label, keep) => {
    try {
      const t0 = performance.now();
      await engine.boot(stream, total, progress(total));
      console.info(`[ecstatica] booted ${label} in ${(performance.now() - t0).toFixed(0)} ms`);
      new Player(engine, label, saves);
      if (keep) void rememberIso(keep);
    } catch (err) {
      if (err instanceof EngineCrash) return crashScreen(card, err);
      if (label === CACHED_LABEL) await forgetIso();
      dropZone(card, start, String((err as Error).message ?? err));
    }
  };

  status.textContent = 'locating game/ecstatica.iso …';
  let res: Response | undefined;
  try {
    res = await fetch(ISO_URL);
    if (!res.ok || !res.body || (res.headers.get('Content-Type') ?? '').includes('text/html')) res = undefined;
  } catch { res = undefined; }
  if (res) return void start(res.body!, Number(res.headers.get('Content-Length')) || 0, 'game/ecstatica.iso');
  const kept = await cachedIso();
  if (kept) void start(kept.stream() as ReadableStream<Uint8Array>, kept.size, CACHED_LABEL);
  else dropZone(card, start);
}

type Start = (stream: ReadableStream<Uint8Array>, total: number, label: string, keep?: Blob) => Promise<void>;
function dropZone(card: HTMLElement, start: Start, error?: string) {
  const input = h('input', { type: 'file', accept: '.iso,.bin,.img', style: 'display:none' }) as HTMLInputElement;
  const load = (f?: File | null) => {
    if (!f) return;
    zone.remove();
    const bar = h('i'), small = h('small', null, f.name);
    card.insertBefore(h('div', { class: 'progress' }, bar), card.querySelector('.boot-back'));
    card.insertBefore(small, card.querySelector('.boot-back'));
    void start(f.stream() as ReadableStream<Uint8Array>, f.size, f.name, f);
  };
  input.onchange = () => load(input.files?.[0]);
  const zone = h('div', { class: 'drop' },
    h('b', null, 'Drop your Ecstatica CD image here'),
    h('span', null, 'You need your own copy of the 1994 CD as an ISO file. Nothing is uploaded — the game runs locally, and the image is kept in this browser for next time.'),
    import.meta.env.DEV ? h('span', null, ' Or place it at ', h('code', null, 'game/ecstatica.iso'), ' and reload.') : null,
    h('div', null, button('Choose ISO…', 'files', () => input.click(), { cls: 'primary' })), input,
    error ? h('div', { class: 'err' }, error) : null);
  zone.ondragover = e => { e.preventDefault(); zone.classList.add('over'); };
  zone.ondragleave = () => zone.classList.remove('over');
  zone.ondrop = e => { e.preventDefault(); zone.classList.remove('over'); load(e.dataTransfer?.files[0]); };
  card.querySelector('.progress')?.remove(); card.querySelector('small')?.remove(); card.querySelector('.drop')?.remove();
  card.insertBefore(zone, card.querySelector('.boot-back'));
}

function crashScreen(host: HTMLElement, err: EngineCrash) {
  host.querySelector('.progress')?.remove(); host.querySelector('small')?.remove(); host.querySelector('.drop')?.remove();
  host.querySelector('.crash')?.remove();
  host.appendChild(h('div', { class: 'crash' },
    h('b', null, 'The engine stopped'),
    h('pre', null, err.message),
    h('div', { class: 'crash-actions' },
      button('Reload', null, () => location.reload(), { cls: 'primary' }),
      button('Copy details', null, () => void navigator.clipboard?.writeText(`${err.message}\n\n${err.detail ?? ''}`)))));
}

// ───────────────────────────── input ─────────────────────────────
// Physical keys (by `KeyboardEvent.code`) → engine key bits. The original is a keypad game
// (docs/re/04): 8/2/4/6 move, 7/9 hit left / right, 5 dodge, 1/3 left / right hand, Space fight
// stance, F1–F4 / F5–F8 / F9–F12 sneak / walk / run, Esc menu. Laptops get two keypad mirrors:
// U I O · J K L · M , . (the embedded-numpad layout) and, around WASD, Q E · X · Z C.
const KEYMAP: Record<string, number> = {
  // movement
  ArrowUp: Key.UP, KeyW: Key.UP, Numpad8: Key.UP, KeyI: Key.UP,
  ArrowDown: Key.DOWN, KeyS: Key.DOWN, Numpad2: Key.DOWN, Comma: Key.DOWN,
  ArrowLeft: Key.LEFT, KeyA: Key.LEFT, Numpad4: Key.LEFT, KeyJ: Key.LEFT,
  ArrowRight: Key.RIGHT, KeyD: Key.RIGHT, Numpad6: Key.RIGHT, KeyL: Key.RIGHT,
  // attacks and hands
  Numpad7: Key.KP7, KeyQ: Key.KP7, KeyU: Key.KP7,
  Numpad9: Key.KP9, KeyE: Key.KP9, KeyO: Key.KP9,
  Numpad5: Key.KP5, KeyX: Key.KP5, KeyK: Key.KP5,
  Numpad1: Key.KP1, KeyZ: Key.KP1, KeyM: Key.KP1,
  Numpad3: Key.KP3, KeyC: Key.KP3, Period: Key.KP3,
  Space: Key.SPACE, Numpad0: Key.SPACE,
  // movement modes without F-keys (macOS laptops need fn for those)
  Digit1: Key.F1, Digit2: Key.F1 << 4, Digit3: Key.F1 << 8,
  Escape: Key.ESCAPE, Enter: Key.ENTER, NumpadEnter: Key.ENTER,
};
for (let i = 0; i < 12; i++) KEYMAP[`F${i + 1}`] = Key.F1 << i;

type Mode = 'sneak' | 'walk' | 'run';
const MODE_KEY: Record<Mode, number> = { sneak: Key.F1, walk: Key.F1 << 4, run: Key.F1 << 8 };
/** Which movement mode an F-key bit set selects (F1–F4 sneak, F5–F8 walk, F9–F12 run). */
const modeOf = (bits: number): Mode | null => {
  const f = (bits >>> 12) & 0xfff;
  return f & 0x00f ? 'sneak' : f & 0x0f0 ? 'walk' : f & 0xf00 ? 'run' : null;
};

interface TextSink {
  /** Is the engine's save-name field taking typed text right now? */
  active(): boolean;
  type(ch: string): void;
  /** Something that may change the requester page happened (Enter, Esc, a click). */
  invalidate(): void;
}

class Keyboard {
  private held = new Set<string>();
  bits = 0;
  enabled = true;
  constructor(onActivity: () => void, text: TextSink, onMode: (m: Mode) => void) {
    const recompute = () => { let b = 0; for (const c of this.held) b |= KEYMAP[c]; this.bits = b; };
    window.addEventListener('keydown', e => {
      if (!this.enabled) return;
      if (e.metaKey || e.ctrlKey) return; // leave browser / OS shortcuts alone
      // Save requester: printable characters and Backspace edit the name instead of playing.
      const printable = e.key.length === 1 || e.key === 'Backspace';
      if (printable && !e.altKey && text.active()) {
        e.preventDefault();
        onActivity();
        text.type(e.key === 'Backspace' ? '\b' : e.key);
        return;
      }
      const bit = KEYMAP[e.code];
      if (bit === undefined) return;
      e.preventDefault();
      onActivity();
      if (e.code === 'Enter' || e.code === 'NumpadEnter' || e.code === 'Escape') text.invalidate();
      const m = modeOf(bit);
      if (m) onMode(m);
      if (!this.held.has(e.code)) { this.held.add(e.code); recompute(); }
    }, true);
    window.addEventListener('keyup', e => {
      if (e.key === 'Meta') { this.clear(); return; } // macOS swallows keyups while ⌘ is down
      if (!this.held.delete(e.code)) return;
      e.preventDefault();
      recompute();
    }, true);
    window.addEventListener('blur', () => this.clear());
    document.addEventListener('visibilitychange', () => { if (document.hidden) this.clear(); });
  }
  clear() { this.held.clear(); this.bits = 0; }
}

const capture = (el: Element, id: number) => { try { el.setPointerCapture(id); } catch { /* synthetic / already released */ } };

/**
 * On-screen controls: 8-way d-pad (slide between directions), the keypad's attack / hand cluster
 * plus the fight stance, Esc, and the sneak / walk / run selector (one-shot F1 / F5 / F9).
 */
class TouchPad {
  readonly el: HTMLElement;
  private dirBits = 0;
  private btnBits = new Map<HTMLElement, number>();
  private pulse = 0;
  private pulseUntil = 0;
  private modeSeg: ReturnType<typeof segmented<Mode>>;
  get bits() {
    let b = this.dirBits;
    for (const v of this.btnBits.values()) b |= v;
    if (this.pulse && performance.now() < this.pulseUntil) b |= this.pulse; else this.pulse = 0;
    return b;
  }

  constructor(onActivity: () => void, onMode: (m: Mode) => void) {
    const arrows = ['up', 'right', 'down', 'left'].map(d => h('i', { class: 'arr ' + d }));
    const dpad = h('div', { class: 'dpad', 'aria-label': 'Direction pad' }, arrows, h('b'));
    let padPointer = -1;
    const setDir = (e: PointerEvent | null) => {
      let b = 0;
      if (e) {
        const r = dpad.getBoundingClientRect();
        const dx = (e.clientX - r.left) / r.width * 2 - 1, dy = (e.clientY - r.top) / r.height * 2 - 1;
        if (Math.hypot(dx, dy) > 0.22) {
          const sector = Math.round(Math.atan2(dy, dx) / (Math.PI / 4)); // -4..4, 0 = right, 2 = down
          const s = ((sector % 8) + 8) % 8;
          if (s === 7 || s === 0 || s === 1) b |= Key.RIGHT;
          if (s === 1 || s === 2 || s === 3) b |= Key.DOWN;
          if (s === 3 || s === 4 || s === 5) b |= Key.LEFT;
          if (s === 5 || s === 6 || s === 7) b |= Key.UP;
        }
      }
      this.dirBits = b;
      arrows[0].classList.toggle('on', !!(b & Key.UP)); arrows[1].classList.toggle('on', !!(b & Key.RIGHT));
      arrows[2].classList.toggle('on', !!(b & Key.DOWN)); arrows[3].classList.toggle('on', !!(b & Key.LEFT));
    };
    dpad.addEventListener('pointerdown', e => { e.preventDefault(); onActivity(); padPointer = e.pointerId; capture(dpad, e.pointerId); setDir(e); });
    dpad.addEventListener('pointermove', e => { if (e.pointerId === padPointer) setDir(e); });
    const padUp = (e: PointerEvent) => { if (e.pointerId === padPointer) { padPointer = -1; setDir(null); } };
    dpad.addEventListener('pointerup', padUp); dpad.addEventListener('pointercancel', padUp);

    const mk = (label: string, cap: string | null, bit: number, cls: string, title: string) => {
      const b = h('button', { class: 'tbtn ' + cls, type: 'button', 'aria-label': title, title }, h('b', null, label), cap ? h('small', null, cap) : null);
      const ids = new Set<number>();
      const sync = () => { if (ids.size) this.btnBits.set(b, bit); else this.btnBits.delete(b); b.classList.toggle('on', ids.size > 0); };
      b.addEventListener('pointerdown', e => { e.preventDefault(); onActivity(); ids.add(e.pointerId); capture(b, e.pointerId); sync(); });
      const up = (e: PointerEvent) => { ids.delete(e.pointerId); sync(); };
      b.addEventListener('pointerup', up); b.addEventListener('pointercancel', up);
      return b;
    };
    // laid out like the keypad: 7 5 9 over 1 (stance) 3
    const actions = h('div', { class: 'acts' },
      mk('↶', 'hit', Key.KP7, 'hit-l', 'Hit left (keypad 7)'),
      mk('⤓', 'dodge', Key.KP5, 'dodge', 'Dodge (keypad 5)'),
      mk('↷', 'hit', Key.KP9, 'hit-r', 'Hit right (keypad 9)'),
      mk('L', 'hand', Key.KP1, 'hand-l', 'Left hand: pick up / put down (keypad 1)'),
      mk('⚔', 'guard', Key.SPACE, 'stance', 'Fight stance (Space, hold)'),
      mk('R', 'hand', Key.KP3, 'hand-r', 'Right hand: pick up / put down (keypad 3)'));
    this.modeSeg = segmented<Mode>([
      { value: 'sneak', label: 'Sneak', title: 'Sneak (F1)' },
      { value: 'walk', label: 'Walk', title: 'Walk (F5)' },
      { value: 'run', label: 'Run', title: 'Run (F9)' },
    ], 'run', m => { onActivity(); this.pulse = MODE_KEY[m]; this.pulseUntil = performance.now() + 120; onMode(m); });
    this.modeSeg.classList.add('modes');
    const sys = h('div', { class: 'sys' }, mk('Esc', null, Key.ESCAPE, 'pill', 'Menu (Esc)'));
    this.el = h('div', { class: 'touch' }, dpad, sys, this.modeSeg, actions);
    this.el.addEventListener('contextmenu', e => e.preventDefault());
  }
  showMode(m: Mode) { this.modeSeg.set(m, false); }
  clear() { this.dirBits = 0; this.btnBits.clear(); this.pulse = 0; this.el.querySelectorAll('.tbtn.on, .arr.on').forEach(e => e.classList.remove('on')); }
}

// ───────────────────────────── player ─────────────────────────────
type Scale = 'aspect' | 'square';
const prefScale = persisted<Scale>('play.scale', 'aspect');
const prefMute = persisted<boolean>('play.muted', false);
const prefStats = persisted<boolean>('play.stats', false);
const prefTouch = persisted<boolean | null>('play.touch', null);
const prefOptions = persisted<number | null>('play.options', null);
const prefMode = persisted<Mode>('play.mode', 'run');

const LANG_LABEL: Record<Lang, string> = { en: 'EN', de: 'DE', fr: 'FR' };
const k = (...keys: string[]) => keys.map(s => h('kbd', null, s));
const or = () => h('em', null, '·');

class Player {
  private shell: HTMLElement;
  private stage = h('div', { class: 'play-stage' });
  private canvas = h('canvas', { class: 'screen', 'aria-label': 'Game screen' });
  private ctx = this.canvas.getContext('2d', { alpha: false })!;
  private src = h('canvas', { width: 320, height: 200 });
  private sctx = this.src.getContext('2d', { alpha: false })!;
  private mid = h('canvas');
  private mctx = this.mid.getContext('2d', { alpha: false })!;
  private hud = h('div', { class: 'play-hud' });
  private hint = h('button', { class: 'sound-hint', type: 'button' }, ico('sound'), h('span', null, matchMedia('(pointer: coarse)').matches ? 'Tap for sound' : 'Click or press a key for sound'));
  private kb: Keyboard;
  private pad: TouchPad;
  private gamepads: Gamepads;
  /** Wanted enhancement values (persisted); re-applied whenever the engine disagrees. */
  private enh: Values = loadValues();
  private enhCheck = 0;
  private enhChip: HTMLButtonElement;
  private audio: AudioOut;
  private scale: Scale = prefScale.get();
  private muted = prefMute.get();
  private stats = prefStats.get();
  private raf = 0;
  private last = -1;
  private carry = 0;
  private dead = false;
  private out = { w: 0, h: 0 };
  /** Framebuffer size the presentation is laid out for (follows the engine every frame). */
  private fb = { w: ORIG_W, h: ORIG_H };
  private perf = { frames: 0, tickSum: 0, since: 0, fps: 0, tick: 0 };
  private muteBtn: ReturnType<typeof iconBtn>;
  private fullBtn: ReturnType<typeof iconBtn>;
  private statsBtn: ReturnType<typeof iconBtn>;
  private padBtn: ReturnType<typeof iconBtn>;
  private langSeg: ReturnType<typeof segmented<Lang>>;
  private idleTimer = 0;
  /** Engine options as last seen (persisted whenever the in-game settings change them). */
  private opts: Options;
  private optsBits = -1;
  /** Front end showing (menu / title): pad hidden, OS cursor hidden over the canvas. */
  private front = false;
  /** Movement mode last shown on the touch selector. */
  private mode: Mode | null = null;
  private buttons = 0;
  private sheet?: { close(): void; refresh(): void };

  constructor(private engine: Engine, label: string, private saves: SaveSlots) {
    this.audio = new AudioOut((n, r) => this.engine.audio(n, r), () => this.syncAudioUi());
    const activity = () => this.unlockAudio();
    const onMode = (m: Mode) => { prefMode.set(m); this.pad.showMode(m); };
    this.kb = new Keyboard(activity, {
      active: () => this.front && !this.dead && this.safe(() => this.engine.textFieldActive(), false),
      type: ch => this.safe(() => this.engine.textInput(ch), undefined),
      invalidate: () => {},
    }, onMode);
    this.pad = new TouchPad(activity, onMode);
    this.pad.showMode(prefMode.get());
    this.gamepads = new Gamepads(activity);

    // Enhancements: applied right after engine init, before the first tick.
    this.applyEnhancements();
    this.fb = { w: engine.width, h: engine.height };
    this.src.width = this.fb.w; this.src.height = this.fb.h;

    // Options: saved page options win over the engine defaults at boot.
    const saved = prefOptions.get();
    if (saved !== null) this.safe(() => { this.engine.options = unpackOptions(saved); }, undefined);
    this.opts = this.engine.options;

    const seg = segmented<Scale>([
      { value: 'aspect', label: '4:3', title: 'Original 4:3 display aspect (sharp scaling)' },
      { value: 'square', label: '1:1', title: 'Square pixels at an integer scale' },
    ], this.scale, v => { this.scale = v; prefScale.set(v); this.layout(); });
    this.langSeg = segmented<Lang>((['en', 'de', 'fr'] as Lang[]).map(l => ({
      value: l, label: LANG_LABEL[l], title: { en: 'English subtitles', de: 'Deutsche Untertitel', fr: 'Sous-titres français' }[l],
    })), this.opts.language, l => this.setOption({ language: l }));
    this.langSeg.classList.add('lang');
    this.statsBtn = iconBtn('pulse', 'Performance readout', () => this.setStats(!this.stats), 'tog');
    this.muteBtn = iconBtn(this.muted ? 'muted' : 'sound', 'Mute', () => this.toggleMute(), 'tog');
    this.padBtn = iconBtn('pad', 'On-screen controls', () => this.setTouch(!this.shell.classList.contains('touch-on')), 'tog');
    this.fullBtn = iconBtn('full', 'Fullscreen', () => this.toggleFullscreen());
    const fsSupported = !!(document.fullscreenEnabled || (document as any).webkitFullscreenEnabled);
    const helpBtn = iconBtn('keyboard', 'Controls', () => this.openHelp());
    const gearBtn = iconBtn('gear', 'Options & saved games', () => this.openSheet());
    this.enhChip = h('button', { class: 'enh-chip', type: 'button', onclick: () => this.openSheet('enh') },
      ico('spark'), h('span', null, 'Enhanced')) as HTMLButtonElement;

    const head = h('header', { class: 'play-head' },
      h('a', { class: 'brand', href: './viewer.html', title: 'Back to the Asset Explorer' },
        h('span', { class: 'mark' }), h('div', null, h('b', null, 'Ecstatica'), h('small', null, 'Play'))),
      h('span', { class: 'play-disc', title: label }, label),
      h('div', { class: 'sp' }),
      this.enhChip,
      this.langSeg, seg, h('span', { class: 'vsep' }),
      this.statsBtn, this.muteBtn, this.padBtn, helpBtn, gearBtn, fsSupported ? this.fullBtn : null,
      h('span', { class: 'vsep' }),
      h('a', { class: 'btn explorer', href: './viewer.html', title: 'Asset Explorer' }, ico('explorer'), h('span', null, 'Explorer')));

    const foot = h('footer', { class: 'play-foot' },
      h('span', null, k('↑', '↓', '←', '→'), or(), k('W', 'A', 'S', 'D'), h('i', null, 'Move')),
      h('span', null, k('Num7', 'Num9'), or(), k('Q', 'E'), or(), k('U', 'O'), h('i', null, 'Hit left · right')),
      h('span', null, k('Num5'), or(), k('X'), or(), k('K'), h('i', null, 'Dodge')),
      h('span', null, k('Num1', 'Num3'), or(), k('Z', 'C'), or(), k('M', '.'), h('i', null, 'Hands')),
      h('span', null, k('Space'), h('i', null, 'Fight stance')),
      h('span', { class: 'f-modes' }, k('1', '2', '3'), or(), k('F1', 'F5', 'F9'), h('i', null, 'Sneak · walk · run')),
      h('span', null, k('Esc'), h('i', null, 'Menu')));

    this.stage.append(this.canvas, this.hud, this.hint, this.pad.el);
    this.shell = h('div', { class: 'play' }, head, this.stage, foot);
    clear(root); root.appendChild(this.shell);

    this.hint.onclick = () => this.unlockAudio();
    this.canvas.addEventListener('contextmenu', e => e.preventDefault());
    this.wirePointer();
    const coarse = matchMedia('(pointer: coarse)').matches;
    this.setTouch(prefTouch.get() ?? coarse, false);
    window.addEventListener('touchstart', () => { if (prefTouch.get() === null && !this.shell.classList.contains('touch-on')) this.setTouch(true, false); }, { once: true, passive: true });
    // Unlock audio on the first gesture anywhere (iOS wants touchend; others pointerdown/keydown).
    for (const ev of ['pointerdown', 'keydown', 'touchend'] as const) window.addEventListener(ev, () => this.unlockAudio(), { capture: true, passive: true });

    new ResizeObserver(() => this.layout()).observe(this.stage);
    const dprWatch = () => matchMedia(`(resolution: ${devicePixelRatio}dppx)`).addEventListener('change', () => { this.layout(); dprWatch(); }, { once: true });
    dprWatch();
    document.addEventListener('fullscreenchange', () => this.onFullscreen());
    document.addEventListener('webkitfullscreenchange', () => this.onFullscreen());
    document.addEventListener('visibilitychange', () => this.onVisibility());
    this.shell.addEventListener('pointermove', () => this.wake());
    // (queued as a microtask by SaveSlots, so never inside an engine call)
    saves.onChange = () => { if (!this.dead) this.safe(() => this.engine.refreshSlots(), undefined); this.sheet?.refresh(); };

    this.setStats(this.stats);
    this.syncEnhChip();
    this.syncOptions();
    this.setMuted(this.muted);
    this.syncAudioUi();
    this.layout();
    this.resume();
    (window as any).__ecs = this; // handy for debugging / automated checks
  }

  /** Run an engine call from an event handler; a crash is reported like one in the loop. */
  private safe<T>(fn: () => T, fallback: T): T {
    if (this.dead) return fallback;
    try { return fn(); } catch (err) {
      this.die(err instanceof EngineCrash ? err : new EngineCrash(String((err as Error)?.message ?? err), (err as Error)?.stack));
      return fallback;
    }
  }

  // ── pointer → original-screen coordinates (the menus are mouse driven) ──
  private toFb(e: PointerEvent): [number, number] {
    // The canvas element is exactly the scaled picture (letterboxing is the stage around it),
    // in both the 4:3 and the 1:1 mode, so its box maps linearly onto the screen. `ecs_pointer`
    // takes ORIGINAL 320×200 coordinates (the menu's hit boxes are laid out in that space), so
    // the render scale never enters here.
    const r = this.canvas.getBoundingClientRect();
    const x = Math.floor((e.clientX - r.left) / r.width * ORIG_W);
    const y = Math.floor((e.clientY - r.top) / r.height * ORIG_H);
    return [Math.min(ORIG_W - 1, Math.max(0, x)), Math.min(ORIG_H - 1, Math.max(0, y))];
  }
  private wirePointer() {
    const c = this.canvas;
    const send = (e: PointerEvent, buttons: number) => {
      const [x, y] = this.toFb(e);
      this.buttons = buttons;
      this.safe(() => this.engine.pointer(x, y, buttons), undefined);
    };
    c.addEventListener('pointerdown', e => {
      if (e.button !== 0) return;
      e.preventDefault();
      this.unlockAudio();
      capture(c, e.pointerId);
      // touch has no hover: move there first so the press lands on the button under the finger
      if (e.pointerType !== 'mouse') send(e, 0);
      send(e, 1);
      this.syncFront();
    });
    c.addEventListener('pointermove', e => {
      if (e.pointerType !== 'mouse' && !this.buttons) return;
      send(e, this.buttons);
    });
    const up = (e: PointerEvent) => { if (this.buttons) { send(e, 0); this.syncFront(); } };
    c.addEventListener('pointerup', up);
    c.addEventListener('pointercancel', up);
  }

  // ── main loop ──
  private resume() {
    if (this.dead || this.raf || document.hidden) return;
    this.last = -1;
    this.raf = requestAnimationFrame(this.frame);
    this.audio.setRunning(true);
  }
  private pause() {
    cancelAnimationFrame(this.raf); this.raf = 0;
    this.kb.clear(); this.pad.clear();
    this.audio.setRunning(false);
  }
  private onVisibility() { if (document.hidden) this.pause(); else this.resume(); }

  private frame = (now: number) => {
    this.raf = 0;
    const dt = this.last < 0 ? 1000 / 60 : Math.min(Math.max(now - this.last, 0), 100);
    this.last = now;
    this.carry += dt;
    const ms = Math.floor(this.carry);
    this.carry -= ms;
    try {
      const t0 = performance.now();
      // Ticked every display frame with the real elapsed time: the engine runs its 18.2 Hz logic
      // from that and (with SmoothAnimation) renders interpolated poses in between.
      const pad = this.kb.enabled ? this.gamepads.poll(this.front) : 0;
      this.engine.tick(this.kb.bits | pad | (this.front ? 0 : this.pad.bits), ms);
      const t1 = performance.now();
      if (++this.enhCheck >= 30) { this.enhCheck = 0; this.verifyEnhancements(); }
      this.syncFront();
      this.syncOptions();
      this.syncMode();
      this.present();
      this.audio.pump();
      this.account(now, t1 - t0);
    } catch (err) {
      this.die(err instanceof EngineCrash ? err : new EngineCrash(String((err as Error)?.message ?? err), (err as Error)?.stack));
      return;
    }
    this.raf = requestAnimationFrame(this.frame);
  };

  /** Mirror the engine's menu / title state into the page (pad, cursor, text field). */
  private syncFront() {
    if (this.dead) return;
    const st = this.engine.state();
    if (st.menu !== this.front) {
      this.front = st.menu;
      this.shell.classList.toggle('menu-open', st.menu);
      if (st.menu) this.pad.clear();
    }
    this.shell.classList.toggle('title', st.title);
  }

  /** Show the engine's movement mode on the touch Sneak / Walk / Run selector. */
  private syncMode() {
    const m = this.engine.movementMode();
    if (m === this.mode) return;
    this.mode = m;
    prefMode.set(m);
    this.pad.showMode(m);
  }

  /** Pick up option changes made in the in-game settings requester and persist them. */
  private syncOptions() {
    if (this.dead) return;
    const o = this.engine.options, bits = packOptions(o);
    if (bits === this.optsBits) return;
    this.optsBits = bits; this.opts = o;
    prefOptions.set(bits);
    this.langSeg.set(o.language, false);
    this.syncMuteUi();
    this.sheet?.refresh();
  }
  private setOption(patch: Partial<Options>) {
    this.safe(() => { this.engine.options = { ...this.engine.options, ...patch }; }, undefined);
    this.syncOptions();
    if (!this.raf) try { this.present(); } catch { /* reported by the loop */ }
  }

  // ── enhancements ──
  /** Push every wanted enhancement value into the engine (boot, and whenever it disagrees). */
  private applyEnhancements() {
    if (!this.engine.hasEnhancements) return;
    this.safe(() => { for (const st of SETTINGS) this.engine.setEnhancement(st.id, this.enh[st.id] ?? 0); }, undefined);
  }
  /** Anything that rebuilds the engine's game state (loading a game, a new game, …) may reset
   *  the settings; a cheap periodic comparison re-applies them. */
  private verifyEnhancements() {
    if (this.dead || !this.engine.hasEnhancements) return;
    if (SETTINGS.some(st => this.engine.enhancement(st.id) !== (this.enh[st.id] ?? 0))) this.applyEnhancements();
  }
  private setEnhancements(patch: Values) {
    const next = { ...this.enh };
    for (const st of SETTINGS) if (st.id in patch) next[st.id] = clampValue(st, patch[st.id]);
    this.enh = next;
    saveValues(next);
    this.applyEnhancements();
    this.syncEnhChip();
    if (!this.raf) try { this.present(); } catch { /* reported by the loop */ }
    this.sheet?.refresh();
  }
  private syncEnhChip() {
    const on = !isOriginal(this.enh), n = countChanged(this.enh);
    this.enhChip.hidden = !on;
    this.enhChip.querySelector('span:not(.ico)')!.textContent = sameValues(this.enh, enhancedPreset()) ? 'Enhanced' : `Enhanced · ${n}`;
    this.enhChip.title = `${n} enhancement${n === 1 ? '' : 's'} on — not the original 1994 behaviour. Click to change.`;
    this.shell?.classList.toggle('enhanced', on);
  }

  private present() {
    const img = this.engine.frame();
    if (img.width !== this.fb.w || img.height !== this.fb.h) {
      // the framebuffer size changed (RenderScale): new backing canvas, new layout
      this.fb = { w: img.width, h: img.height };
      this.src.width = img.width; this.src.height = img.height;
      this.layout(false);
    }
    const { w, h: oh } = this.out;
    if (!w) return;
    this.sctx.putImageData(img, 0, 0);
    if (this.scale === 'square') {
      // integer multiple of the framebuffer → nearest; a framebuffer larger than the room → smooth downscale
      const down = w < this.fb.w;
      this.ctx.imageSmoothingEnabled = down;
      if (down) this.ctx.imageSmoothingQuality = 'high';
      this.ctx.drawImage(this.src, 0, 0, w, oh);
    } else {
      // Sharp-bilinear: nearest-neighbour to the largest integer multiple, then smooth the remainder.
      const direct = this.mid.width === this.fb.w && this.mid.height === this.fb.h; // no integer pre-scale needed
      if (!direct) {
        this.mctx.imageSmoothingEnabled = false;
        this.mctx.drawImage(this.src, 0, 0, this.mid.width, this.mid.height);
      }
      this.ctx.imageSmoothingEnabled = true;
      this.ctx.imageSmoothingQuality = 'high';
      this.ctx.drawImage(direct ? this.src : this.mid, 0, 0, w, oh);
    }
  }

  /**
   * Fit the picture into the stage in device pixels, for any framebuffer size (320×200 · k).
   *  - 1:1 — square original pixels: the largest integer multiple of the FRAMEBUFFER that fits
   *    (so every engine pixel covers whole device pixels: crisp at any render scale); when even
   *    1× does not fit, the largest integer multiple of the original 320×200, downscaled smoothly.
   *  - 4:3 — the original display aspect (320×240 units): sharp-bilinear, i.e. nearest-neighbour
   *    to the largest integer multiple of the framebuffer, then a smooth resize of the remainder.
   */
  private layout(redraw = true) {
    const r = this.stage.getBoundingClientRect();
    const dpr = devicePixelRatio || 1;
    const pad = document.fullscreenElement ? 0 : r.width < 640 ? 8 : 24;
    const W = Math.max(1, Math.floor((r.width - 2 * pad) * dpr)), H = Math.max(1, Math.floor((r.height - 2 * pad) * dpr));
    const sw = this.fb.w, sh = this.fb.h;
    let w: number, oh: number;
    if (this.scale === 'square') {
      const m = Math.floor(Math.min(W / sw, H / sh));
      if (m >= 1) { w = sw * m; oh = sh * m; } else {
        const s = Math.floor(Math.min(W / ORIG_W, H / ORIG_H));
        const f = s >= 1 ? s : Math.min(W / ORIG_W, H / ORIG_H); // tiny screens: whatever fits
        w = Math.max(1, Math.round(ORIG_W * f)); oh = Math.max(1, Math.round(ORIG_H * f));
      }
    } else {
      const dispH = sw * 3 / 4; // 320×200 shown at 4:3 → 320×240 display units (same ratio at k×)
      const f = Math.min(W / sw, H / dispH);
      w = Math.max(1, Math.round(sw * f)); oh = Math.max(1, Math.round(dispH * f));
      this.mid.width = sw * Math.max(1, Math.floor(w / sw));
      this.mid.height = sh * Math.max(1, Math.floor(oh / sh));
    }
    this.out = { w, h: oh };
    if (this.canvas.width !== w || this.canvas.height !== oh) { this.canvas.width = w; this.canvas.height = oh; }
    this.canvas.style.width = `${w / dpr}px`;
    this.canvas.style.height = `${oh / dpr}px`;
    this.shell.dataset.scale = this.scale;
    if (redraw && (this.raf || this.dead)) try { this.present(); } catch { /* reported by the loop */ }
    this.renderHud();
  }

  private account(now: number, tickMs: number) {
    const p = this.perf;
    p.frames++; p.tickSum += tickMs;
    if (!p.since) p.since = now;
    if (now - p.since >= 500) {
      p.fps = (p.frames * 1000) / (now - p.since);
      p.tick = p.tickSum / p.frames;
      p.frames = 0; p.tickSum = 0; p.since = now;
      if (this.stats) this.renderHud();
    }
  }

  private renderHud() {
    if (!this.stats) return;
    const p = this.perf, a = this.audio;
    const audio = a.state === 'running'
      ? `${(a.rate / 1000).toFixed(a.rate % 1000 ? 1 : 0)} kHz · ${a.mode === 'worklet' ? `worklet ${(a.ahead * 1000).toFixed(0)} ms` : 'script'}`
      : `audio ${a.state}`;
    clear(this.hud);
    this.hud.append(
      h('span', { class: 'chip' }, h('b', null, p.fps.toFixed(0)), ' fps'),
      h('span', { class: 'chip' }, h('b', null, p.tick.toFixed(2)), ' ms tick'),
      h('span', { class: 'chip' }, `${this.fb.w}×${this.fb.h} → ${this.out.w}×${this.out.h}`),
      h('span', { class: 'chip' }, audio));
  }

  // ── chrome ──
  private unlockAudio() {
    if (this.dead) return;
    this.audio.start();
  }
  private syncAudioUi() {
    const s = this.audio.state;
    this.hint.hidden = s === 'running' || s === 'unavailable' || this.silent;
    this.renderHud();
  }
  /** Nothing audible: the page mute, or both the music and the effects switched off in the engine. */
  private get silent() { return this.muted || (!this.opts.music && !this.opts.effects); }
  private syncMuteUi() {
    const s = this.silent;
    this.muteBtn.setIcon(s ? 'muted' : 'sound');
    this.muteBtn.classList.toggle('on', s);
    this.muteBtn.title = s ? 'Unmute' : 'Mute';
    this.syncAudioUi();
  }
  /** The mute button: page mute; unmuting also switches music + effects back on if both are off. */
  private toggleMute() {
    if (this.silent) {
      if (!this.opts.music && !this.opts.effects) this.setOption({ music: true, effects: true });
      this.setMuted(false);
    } else this.setMuted(true);
  }
  private setMuted(m: boolean) {
    this.muted = m; prefMute.set(m);
    this.audio.setMuted(m);
    this.syncMuteUi();
  }
  private setStats(on: boolean) {
    this.stats = on; prefStats.set(on);
    this.statsBtn.classList.toggle('on', on);
    this.hud.hidden = !on;
    this.renderHud();
  }
  private setTouch(on: boolean, remember = true) {
    if (remember) prefTouch.set(on);
    this.shell.classList.toggle('touch-on', on);
    this.padBtn.classList.toggle('on', on);
    if (!on) this.pad.clear();
  }

  private toggleFullscreen() {
    const d = document as any;
    if (document.fullscreenElement || d.webkitFullscreenElement) (document.exitFullscreen ?? d.webkitExitFullscreen).call(document);
    else {
      const el = this.shell as any;
      const p = (el.requestFullscreen ?? el.webkitRequestFullscreen)?.call(el, { navigationUI: 'hide' });
      if (p?.catch) p.catch(() => {});
    }
  }
  private onFullscreen() {
    const fs = !!(document.fullscreenElement || (document as any).webkitFullscreenElement);
    this.shell.classList.toggle('fs', fs);
    this.fullBtn.setIcon(fs ? 'exitFull' : 'full');
    this.fullBtn.title = fs ? 'Exit fullscreen' : 'Fullscreen';
    this.kb.clear();
    this.wake();
    this.layout();
  }
  /** In fullscreen the header slides away after a moment of no pointer movement. */
  private wake() {
    this.shell.classList.remove('idle');
    clearTimeout(this.idleTimer);
    if (this.shell.classList.contains('fs')) this.idleTimer = window.setTimeout(() => this.shell.classList.add('idle'), 2200);
  }

  /** A modal over the page; the game keyboard is off while it is open. */
  private modal(cls: string, build: (close: () => void) => HTMLElement[], onClose?: () => void) {
    this.kb.enabled = false; this.kb.clear();
    const close = () => { scrim.remove(); window.removeEventListener('keydown', onKey, true); this.kb.enabled = true; onClose?.(); };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' || (cls === 'help' && (e.key === '?' || e.key === 'Enter'))) { e.preventDefault(); e.stopPropagation(); close(); }
    };
    const scrim = h('div', { class: 'scrim', onmousedown: (e: MouseEvent) => { if (e.target === scrim) close(); } },
      h('div', { class: 'help ' + cls }, build(close)));
    window.addEventListener('keydown', onKey, true);
    this.shell.appendChild(scrim);
    return close;
  }

  private openHelp() {
    const to = () => h('span', { class: 'to' }, '–');
    const rows: [Node[], string][] = [
      [[...k('↑', '↓', '←', '→'), or(), ...k('W', 'A', 'S', 'D')], 'Walk forward · back, turn left · right (keypad 8 2 4 6 · I , J L)'],
      [[...k('Num7'), or(), ...k('Q'), or(), ...k('U')], 'Hit left'],
      [[...k('Num9'), or(), ...k('E'), or(), ...k('O')], 'Hit right (swing)'],
      [[...k('Num5'), or(), ...k('X'), or(), ...k('K')], 'Dodge'],
      [[...k('Num1'), or(), ...k('Z'), or(), ...k('M')], 'Left hand — pick up · put down'],
      [[...k('Num3'), or(), ...k('C'), or(), ...k('.')], 'Right hand — pick up · put down'],
      [[...k('Space')], 'Hold for the fight stance · skips the intro'],
      [[...k('F1'), to(), ...k('F4'), or(), ...k('1')], 'Sneak'],
      [[...k('F5'), to(), ...k('F8'), or(), ...k('2')], 'Walk'],
      [[...k('F9'), to(), ...k('F12'), or(), ...k('3')], 'Run'],
      [[...k('Esc')], 'Menu (new game, save, load, settings) · skips the intro'],
      [[...k('Enter')], 'Confirm in menus · skips the intro'],
    ];
    // the keypad grid with its laptop stand-ins (right-hand cluster mirrors it exactly)
    const cells: [string, string, string, string][] = [
      ['Hit left', '7', 'U', 'Q'], ['Forward', '8', 'I', 'W'], ['Hit right', '9', 'O', 'E'],
      ['Turn left', '4', 'J', 'A'], ['Dodge', '5', 'K', 'X'], ['Turn right', '6', 'L', 'D'],
      ['Left hand', '1', 'M', 'Z'], ['Back', '2', ',', 'S'], ['Right hand', '3', '.', 'C'],
    ];
    const pad = h('div', { class: 'kp-map' },
      h('div', { class: 'kp' }, cells.map(([f, n, r, l]) => h('div', null, h('b', null, f), h('span', null, h('kbd', null, n), h('kbd', null, r), h('kbd', null, l))))),
      h('p', null, 'Each move on the numeric keypad, the laptop cluster ', h('kbd', null, 'U I O'), ' ', h('kbd', null, 'J K L'), ' ', h('kbd', null, 'M , .'),
        ' (same shape as the keypad) and the WASD cluster ', h('kbd', null, 'Q W E'), ' ', h('kbd', null, 'A S D'), ' ', h('kbd', null, 'Z X C'), ' (S is back, X dodge).'));
    this.modal('help', close => [
      h('h2', null, 'Controls'),
      h('dl', null, rows.map(([keys, d]) => [h('dt', null, keys), h('dd', null, d)])),
      pad,
      h('p', { class: 'note' }, 'The menu is mouse driven: click (or tap) its buttons; type a name in the save requester, Backspace deletes. ',
        'On touch screens the on-screen pad has the d-pad (drag for diagonals), hit ↶ ↷, dodge, both hands, the fight stance, Esc and sneak · walk · run; it hides while the menu is open so taps reach it. ',
        'Sound starts after your first click, tap or key press.'),
      h('p', { class: 'note' }, h('b', null, 'Gamepad: '), 'left stick or d-pad move · A dodge · X hit left · B hit right · LT / RT left / right hand · LB / RB fight stance · Start menu · Y or Back confirm (in menus A confirms, B backs out).'),
      h('div', { class: 'help-actions' }, button('Got it', null, close, { cls: 'primary' })),
    ]);
  }

  // ── options & saved games ──
  private openSheet(focus?: 'enh') {
    const body = h('div', { class: 'sheet-body' });
    const file = h('input', { type: 'file', accept: '.ecs,application/octet-stream', style: 'display:none' }) as HTMLInputElement;
    let importSlot = 0;
    const msg = h('div', { class: 'sheet-msg' });
    const say = (t: string, bad = false) => { msg.textContent = t; msg.classList.toggle('bad', bad); };
    file.onchange = async () => {
      const f = file.files?.[0]; file.value = '';
      if (!f) return;
      const data = new Uint8Array(await f.arrayBuffer());
      const head = this.safe(() => this.engine.saveHeader(data), null);
      if (!head) return say(`${f.name} is not an Ecstatica saved game.`, true);
      this.saves.set(importSlot, data);
      say(`Imported “${head.name || f.name}” into slot ${importSlot} — open Load game… in the menu (Esc) to play it.`);
    };
    const fileName = (name: string) => `ecstatica-${(name || 'save').replace(/[^\w.-]+/g, '-').replace(/^-|-$/g, '').toLowerCase() || 'save'}.ecs`;
    const toggleRow = (label: string, key: 'music' | 'effects' | 'subtitles') => {
      const b = h('button', { class: 'btn tog' + (this.opts[key] ? ' on' : ''), type: 'button', 'aria-pressed': String(this.opts[key]),
        onclick: () => this.setOption({ [key]: !this.opts[key] }) }, label);
      return b;
    };
    const render = () => {
      const scrollTop = body.closest('.help')?.scrollTop ?? 0;
      clear(body);
      const o = this.opts;
      const lang = segmented<Lang>((['en', 'de', 'fr'] as Lang[]).map(l => ({ value: l, label: { en: 'English', de: 'Deutsch', fr: 'Français' }[l] })),
        o.language, l => this.setOption({ language: l }));
      const detail = segmented<'0' | '1' | '2'>([{ value: '0', label: 'Low' }, { value: '1', label: 'Medium' }, { value: '2', label: 'High' }],
        String(o.detail) as '0' | '1' | '2', v => this.setOption({ detail: +v as 0 | 1 | 2 }));
      const rows: HTMLElement[] = [];
      for (let s = 0; s < SLOTS; s++) {
        const data = this.saves.get(s);
        const head = data ? this.safe(() => this.engine.saveHeader(data), null) : null;
        const thumb = h('canvas', { class: 'thumb', width: 80, height: 50 });
        if (head?.thumb) thumb.getContext('2d')!.putImageData(head.thumb, 0, 0);
        rows.push(h('div', { class: 'slot' + (data ? '' : ' empty') },
          h('span', { class: 'n' }, String(s)), thumb,
          h('div', { class: 'meta' }, h('b', null, data ? (head?.name || '(unnamed)') : 'Empty'), data ? h('small', null, fmtBytes(data.length)) : null),
          h('div', { class: 'acts-row' },
            data ? iconBtn('download', `Download slot ${s} as .ecs`, () => download(new Blob([data.slice().buffer as ArrayBuffer]), fileName(head?.name ?? `slot-${s}`))) : null,
            iconBtn('upload', `Import a .ecs file into slot ${s}`, () => { importSlot = s; file.click(); }),
            data ? iconBtn('trash', `Delete slot ${s}`, () => { if (confirm(`Delete saved game ${s}${head?.name ? ` “${head.name}”` : ''}?`)) this.saves.delete(s); }) : null)));
      }
      const st = this.engine.state();
      body.append(
        h('section', null,
          h('h3', null, 'Game options'),
          h('div', { class: 'opt-grid' },
            h('span', null, 'Subtitle language'), lang,
            h('span', null, 'Detail'), detail,
            h('span', null, 'Sound'), h('div', { class: 'tog-row' }, toggleRow('Music', 'music'), toggleRow('Effects', 'effects'), toggleRow('Subtitles', 'subtitles'))),
          h('p', { class: 'note' }, 'The same settings as the in-game Settings… requester (Esc → Settings), remembered in this browser.')),
        this.enhSection(),
        h('section', null,
          h('h3', null, 'Saved games'),
          h('p', { class: 'note' }, 'Slots of the in-game Save game… / Load game… requesters, kept in this browser. Download a slot as an ',
            h('code', null, '.ecs'), ' file (the original saved\\NNNN.ecs layout) or import one into a slot.'),
          h('div', { class: 'slots' }, rows),
          msg,
          h('div', { class: 'sheet-actions' },
            button('Download current game', 'download', () => {
              if (st.title) return say('There is no game running to save.', true);
              const data = this.safe(() => this.engine.saveState(), new Uint8Array());
              const head = data.length ? this.safe(() => this.engine.saveHeader(data), null) : null;
              if (data.length) download(new Blob([data.slice().buffer as ArrayBuffer]), fileName(head?.name ?? 'current'));
            }, { title: 'Save the running game to a .ecs file' }),
            h('span', { class: 'sp' }),
            button('Done', null, () => close(), { cls: 'primary' }))),
        file);
      const box = body.closest('.help');
      if (box) box.scrollTop = scrollTop; // a refresh keeps the reader's place
    };
    const close = this.modal('sheet', () => [h('h2', null, 'Options & saved games'), body], () => { this.sheet = undefined; });
    this.sheet = { close, refresh: render };
    render();
    if (focus === 'enh') body.querySelector('.enh')?.scrollIntoView({ block: 'start' });
  }

  /** The Enhancements section of the sheet: presets, then one row per setting, grouped. */
  private enhSection(): HTMLElement {
    const v = this.enh;
    const sec = h('section', { class: 'enh' });
    if (!this.engine.hasEnhancements) {
      sec.append(h('h3', null, 'Enhancements'), h('p', { class: 'note' }, 'This engine build has no enhancement support yet (rebuild the wasm).'));
      return sec;
    }
    const enhanced = enhancedPreset();
    const state = isOriginal(v) ? 'original' : sameValues(v, enhanced) ? 'enhanced' : 'custom';
    const preset = (key: 'original' | 'enhanced', title: string, sub: string, vals: Values) =>
      h('button', { class: 'preset' + (state === key ? ' on' : ''), type: 'button', 'aria-pressed': String(state === key),
        onclick: () => this.setEnhancements(vals) },
        h('span', { class: 'preset-ico' }, ico(key === 'original' ? 'orig' : 'spark')),
        h('span', { class: 'preset-t' }, h('b', null, title), h('small', null, sub)));
    const scaleName = SETTINGS.find(st => st.id === ID.RenderScale)!.options[enhanced[ID.RenderScale]];
    sec.append(
      h('div', { class: 'enh-head' },
        h('h3', null, 'Enhancements'),
        h('span', { class: 'enh-state ' + state }, state === 'original' ? 'Original 1994' : state === 'enhanced' ? 'Enhanced' : `Custom · ${countChanged(v)} changed`)),
      h('p', { class: 'note' }, 'Optional improvements over the 1994 engine. With everything off the game looks, sounds and plays exactly like the original.'),
      h('div', { class: 'presets' },
        preset('original', 'Original (1994)', 'Exactly as shipped — every option off', ORIGINAL),
        preset('enhanced', 'Enhanced', `${scaleName} resolution, smooth motion, shadows, richer sound`, enhanced)));
    const ctx = { effects: this.opts.effects };
    for (const g of GROUPS) {
      const rows = SETTINGS.filter(st => st.group === g.name).map(st => this.enhRow(st, v, blockedBy(st, v, ctx)));
      sec.append(h('div', { class: 'enh-group' }, h('h4', null, g.name, h('small', null, g.blurb)), rows));
    }
    return sec;
  }

  private enhRow(st: Setting, v: Values, blocked: string | null): HTMLElement {
    const val = v[st.id] ?? 0;
    const lid = `enh-${st.key}`;
    let control: HTMLElement;
    if (st.options.length === 2) {
      control = h('button', { class: 'switch' + (val ? ' on' : ''), type: 'button', role: 'switch', 'aria-checked': String(!!val),
        'aria-labelledby': lid, title: `${st.label}: ${st.options[val]}`, disabled: !!blocked,
        onclick: () => this.setEnhancements({ [st.id]: val ? 0 : 1 }) }, h('i'));
    } else {
      const seg = segmented<string>(st.options.map((label, i) => ({ value: String(i), label, title: `${st.label}: ${label}` })),
        String(val), x => this.setEnhancements({ [st.id]: +x }));
      seg.setAttribute('aria-labelledby', lid);
      seg.classList.add('enh-seg');
      if (blocked) seg.querySelectorAll('button').forEach(b => { b.disabled = true; });
      control = seg;
    }
    return h('div', { class: 'enh-row' + (blocked ? ' blocked' : '') + (val ? ' changed' : '') },
      h('div', { class: 'enh-t' },
        h('b', { id: lid }, st.label),
        h('small', null, st.desc),
        blocked ? h('small', { class: 'hint' }, blocked) : null),
      control);
  }

  private die(err: EngineCrash) {
    if (this.dead) return;
    this.dead = true;
    this.pause();
    this.hint.hidden = true;
    this.sheet?.close();
    console.error('[ecstatica] engine crashed:', err.message, err.detail ?? '');
    const box = h('div', { class: 'crash-overlay' });
    this.stage.appendChild(box);
    crashScreen(box, err);
  }
}

void boot();
