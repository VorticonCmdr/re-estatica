// Thin wrapper around the engine's plain C-ABI wasm module (crates/web). No wasm-bindgen.
import type { SaveSlots } from './play-saves.ts';

interface Exports {
  memory: WebAssembly.Memory;
  ecs_alloc(len: number): number;
  ecs_free(ptr: number, len: number): void;
  ecs_init(ptr: number, len: number): number;
  ecs_error_ptr(): number;
  ecs_error_len(): number;
  ecs_tick(keys: number, dtMs: number): void;
  ecs_frame_ptr(): number;
  ecs_frame_width(): number;
  ecs_frame_height(): number;
  ecs_enhancement?(id: number): number;
  ecs_set_enhancement?(id: number, value: number): void;
  ecs_audio(out: number, frames: number, sampleRate: number): void;
  ecs_pointer(x: number, y: number, buttons: number): void;
  ecs_text_input(cp: number): void;
  ecs_text_field_active(): number;
  ecs_movement_mode(): number;
  ecs_refresh_slots(): void;
  ecs_state(): number;
  ecs_options(): number;
  ecs_set_options(bits: number): void;
  ecs_open_menu(): void;
  ecs_go_to_title(): void;
  ecs_start_new_game(female: number): void;
  ecs_save_state(namePtr: number, nameLen: number): number;
  ecs_load_state(ptr: number, len: number): number;
  ecs_save_header(ptr: number, len: number): number;
  ecs_action_name(): number;
  ecs_subtitles(): number;
  ecs_buf_ptr(): number;
  ecs_buf_len(): number;
  ecs_str_ptr(): number;
  ecs_str_len(): number;
}

export type Lang = 'en' | 'de' | 'fr';
const LANGS: Lang[] = ['en', 'de', 'fr'];
/** Engine options (`engine::Options`). */
export interface Options { music: boolean; effects: boolean; subtitles: boolean; language: Lang; detail: 0 | 1 | 2 }
export const packOptions = (o: Options) =>
  (+o.music) | (+o.effects << 1) | (+o.subtitles << 2) | (LANGS.indexOf(o.language) << 4) | (o.detail << 8);
export const unpackOptions = (b: number): Options => ({
  music: !!(b & 1), effects: !!(b & 2), subtitles: !!(b & 4),
  language: LANGS[(b >> 4) & 3] ?? 'en', detail: Math.min(2, (b >> 8) & 3) as 0 | 1 | 2,
});

/** Front-end / game state flags (`ecs_state`). */
export interface EngineState { menu: boolean; title: boolean; intro: boolean; control: boolean }

/** Engine key bits — mirrors `engine::key` in crates/engine/src/lib.rs. */
export const Key = {
  UP: 1 << 0, DOWN: 1 << 1, LEFT: 1 << 2, RIGHT: 1 << 3,
  ACTION1: 1 << 4, ACTION2: 1 << 5, ACTION3: 1 << 6,
  ESCAPE: 1 << 7, ENTER: 1 << 8,
  KP7: 1 << 9, KP9: 1 << 10, KP5: 1 << 11, // hit left · hit right · dodge
  F1: 1 << 12, // F1…F12 → bits 12…23
  KP1: 1 << 24, KP3: 1 << 25, // left / right hand (pick up · put down)
  SPACE: 1 << 4, // = ACTION1: fight stance, skips the intro
} as const;

/** Thrown when the module traps (Rust panic → abort) or is otherwise unusable. */
export class EngineCrash extends Error {
  constructor(message: string, readonly detail?: string) { super(message); this.name = 'EngineCrash'; }
}

const utf8 = new TextDecoder();
const utf8enc = new TextEncoder();
const MAX_AUDIO_FRAMES = 8192;

export class Engine {
  crashed?: EngineCrash;
  private panicMsg?: string;
  private image?: ImageData;
  private imageBuf?: ArrayBuffer;
  private imagePtr = 0;
  private imageW = 0;
  private imageH = 0;
  private audioRaw = 0;
  private audioPtr = 0;

  private constructor(private x: Exports, setPanicSink: (fn: (m: string) => void) => void) {
    setPanicSink(m => { this.panicMsg = m; console.error('[engine panic]', m); });
  }

  /** Current framebuffer size: 320×200 originally, larger with the RenderScale enhancement. Query every frame. */
  get width(): number { return this.call(() => this.x.ecs_frame_width()) >>> 0; }
  get height(): number { return this.call(() => this.x.ecs_frame_height()) >>> 0; }

  /** Does this build export the enhancement API? */
  get hasEnhancements(): boolean { return typeof this.x.ecs_set_enhancement === 'function'; }
  /** Read an enhancement (`engine::enhance::Setting` id); 0 = original. */
  enhancement(id: number): number { const f = this.x.ecs_enhancement; return f ? this.call(() => f(id >>> 0)) : 0; }
  /** Set an enhancement; the engine clamps the value to the setting's range. */
  setEnhancement(id: number, value: number) { const f = this.x.ecs_set_enhancement; if (f) this.call(() => f(id >>> 0, value | 0)); }

  /** Fetch + instantiate the module. Throws a friendly Error when it has not been built yet. */
  static async load(url: string, saves?: SaveSlots): Promise<Engine> {
    const res = await fetch(url);
    if (!res.ok || (res.headers.get('Content-Type') ?? '').includes('text/html'))
      throw new Error('engine module not found — run “npm run build:wasm” (the dev server also builds it on start)');
    let sink: (m: string) => void = () => {};
    let memory: WebAssembly.Memory | undefined;
    const env: Record<string, unknown> = {
      ecs_panic: (ptr: number, len: number) => {
        let msg = `panic (${len} byte message)`;
        try { msg = utf8.decode(new Uint8Array(memory!.buffer, ptr, len)); } catch { /* keep fallback */ }
        sink(msg);
      },
      // Save slots: answered synchronously from the in-memory map (never call back into wasm here).
      ecs_store_save: (slot: number, ptr: number, len: number) => {
        if (!saves) return 1;
        try { saves.set(slot, new Uint8Array(memory!.buffer, ptr, len)); return 0; } catch (err) { console.error('[saves]', err); return 2; }
      },
      ecs_store_load: (slot: number, out: number, cap: number) => {
        const d = saves?.get(slot);
        if (!d) return -1;
        if (out && d.length <= cap) new Uint8Array(memory!.buffer, out, d.length).set(d);
        return d.length;
      },
    };
    const bytes = await res.arrayBuffer();
    const module = await WebAssembly.compile(bytes);
    // Stub any import the engine may grow later so instantiation never fails on a new symbol.
    for (const imp of WebAssembly.Module.imports(module))
      if (imp.module === 'env' && imp.kind === 'function' && !(imp.name in env))
        env[imp.name] = (..._a: unknown[]) => { console.warn(`[engine] unimplemented import env.${imp.name}`); return 0; };
    const inst = await WebAssembly.instantiate(module, { env: env as WebAssembly.ModuleImports });
    const x = inst.exports as unknown as Exports;
    memory = x.memory;
    return new Engine(x, fn => { sink = fn; });
  }

  private get mem() { return this.x.memory.buffer; }

  private call<T>(fn: () => T): T {
    if (this.crashed) throw this.crashed;
    try { return fn(); } catch (err) {
      const e = err as Error;
      this.crashed = new EngineCrash(this.panicMsg ?? `${e.name}: ${e.message}`, e.stack);
      throw this.crashed;
    }
  }

  private errorText(): string {
    const p = this.x.ecs_error_ptr(), n = this.x.ecs_error_len();
    return n ? utf8.decode(new Uint8Array(this.mem, p, n)) : 'unknown error';
  }

  /**
   * Stream the CD image straight into wasm linear memory (no intermediate JS copy of the
   * whole file) and start the game. `total` is a size hint (Content-Length / File.size).
   */
  async boot(stream: ReadableStream<Uint8Array>, total: number, onProgress: (loaded: number) => void): Promise<void> {
    const x = this.x;
    let ptr = 0, cap = 0, len = 0;
    const reserve = (need: number) => {
      if (need <= cap) return;
      const ncap = Math.max(need, Math.floor(cap * 1.5), 1 << 20);
      const np = this.call(() => x.ecs_alloc(ncap));
      if (!np) throw new Error(`out of memory reserving ${(ncap / 1048576).toFixed(0)} MB for the CD image`);
      if (len) new Uint8Array(this.mem).copyWithin(np, ptr, ptr + len);
      if (ptr) x.ecs_free(ptr, cap);
      ptr = np; cap = ncap;
    };
    try {
      if (total > 0) reserve(total);
      const reader = stream.getReader();
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        reserve(len + value.length);
        new Uint8Array(this.mem, ptr + len, value.length).set(value); // fresh view: memory may have grown
        len += value.length;
        onProgress(len);
      }
      if (len === 0) throw new Error('the CD image is empty');
      if (len !== cap) { // size hint was wrong: move into an exact-size block (ecs_init owns ptr/len)
        const np = this.call(() => x.ecs_alloc(len));
        if (!np) throw new Error('out of memory');
        new Uint8Array(this.mem).copyWithin(np, ptr, ptr + len);
        x.ecs_free(ptr, cap);
        ptr = np; cap = len;
      }
    } catch (err) {
      if (ptr) x.ecs_free(ptr, cap);
      throw err;
    }
    const rc = this.call(() => x.ecs_init(ptr, len)); // ownership passes to the engine, even on error
    if (rc !== 0) throw new Error(this.errorText());
  }

  tick(keys: number, dtMs: number) { this.call(() => this.x.ecs_tick(keys >>> 0, dtMs >>> 0)); }

  pointer(x: number, y: number, buttons: number) { this.call(() => this.x.ecs_pointer(x | 0, y | 0, buttons >>> 0)); }
  textInput(ch: string) { const cp = ch.codePointAt(0); if (cp !== undefined) this.call(() => this.x.ecs_text_input(cp)); }
  /** Does the open requester take typing (the save requester's name field)? */
  textFieldActive(): boolean { return this.call(() => this.x.ecs_text_field_active()) !== 0; }
  /** The hero's movement mode (F1–F4 sneak, F5–F8 walk, F9–F12 run). */
  movementMode(): 'sneak' | 'walk' | 'run' { return (['sneak', 'walk', 'run'] as const)[this.call(() => this.x.ecs_movement_mode())] ?? 'run'; }
  /** Re-read the save slots after the page changed them (never from inside the store imports). */
  refreshSlots() { this.call(() => this.x.ecs_refresh_slots()); }
  state(): EngineState {
    const b = this.call(() => this.x.ecs_state());
    return { menu: !!(b & 1), title: !!(b & 2), intro: !!(b & 4), control: !!(b & 8) };
  }
  get options(): Options { return unpackOptions(this.call(() => this.x.ecs_options())); }
  set options(o: Options) { this.call(() => this.x.ecs_set_options(packOptions(o))); }
  openMenu() { this.call(() => this.x.ecs_open_menu()); }
  goToTitle() { this.call(() => this.x.ecs_go_to_title()); }
  startNewGame(female: boolean) { this.call(() => this.x.ecs_start_new_game(female ? 1 : 0)); }
  /** Subtitle lines on screen ('\n'-joined). */
  subtitles(): string { const n = this.call(() => this.x.ecs_subtitles()); return this.str(n); }
  actionName(): string { const n = this.call(() => this.x.ecs_action_name()); return this.str(n); }

  private str(n: number) { return n ? utf8.decode(new Uint8Array(this.mem, this.x.ecs_str_ptr(), n)) : ''; }
  private bytes(n: number) { return new Uint8Array(this.mem, this.x.ecs_buf_ptr(), n).slice(); }
  /** Copy `data` into a temporary wasm block, run `fn(ptr, len)`, free the block. */
  private withBytes<T>(data: Uint8Array, fn: (ptr: number, len: number) => T): T {
    const len = Math.max(1, data.length);
    const ptr = this.call(() => this.x.ecs_alloc(len));
    if (!ptr) throw new Error('out of memory');
    try { new Uint8Array(this.mem, ptr, data.length).set(data); return this.call(() => fn(ptr, data.length)); }
    finally { this.x.ecs_free(ptr, len); }
  }

  /** Serialise the running game as a `.ecs` file (original layout + exact-state extension). */
  saveState(name = ''): Uint8Array {
    return this.withBytes(utf8enc.encode(name), (p, n) => this.bytes(this.x.ecs_save_state(n ? p : 0, n)));
  }
  /** Restore a `.ecs` file; throws with the engine's message when it is rejected. */
  loadState(data: Uint8Array) {
    const rc = this.withBytes(data, (p, n) => this.x.ecs_load_state(p, n));
    if (rc !== 0) throw new Error(rc === 1 ? this.errorText() : 'engine not ready');
  }
  /** Description and 80×50 thumbnail of a saved game, or null when the bytes are not one. */
  saveHeader(data: Uint8Array): { name: string; thumb: ImageData | null } | null {
    return this.withBytes(data, (p, n) => {
      const len = this.x.ecs_save_header(p, n);
      if (len < 0) return null;
      const name = this.str(len);
      const tn = this.x.ecs_buf_len();
      const thumb = tn === 80 * 50 * 4 ? new ImageData(new Uint8ClampedArray(this.bytes(tn).buffer), 80, 50) : null;
      return { name, thumb };
    });
  }

  /**
   * ImageData aliasing the engine framebuffer. Its size follows the engine (it changes with the
   * RenderScale enhancement); re-created only when the size changes, memory grows or the buffer moves.
   */
  frame(): ImageData {
    const ptr = this.call(() => this.x.ecs_frame_ptr());
    if (!ptr) throw new EngineCrash('engine has no framebuffer');
    const w = this.width, h = this.height;
    if (!w || !h) throw new EngineCrash(`engine reported a ${w}×${h} framebuffer`);
    if (!this.image || this.imageBuf !== this.mem || this.imagePtr !== ptr || this.imageW !== w || this.imageH !== h) {
      if (ptr + w * h * 4 > this.mem.byteLength) throw new EngineCrash(`framebuffer ${w}×${h} at ${ptr} lies outside wasm memory`);
      this.image = new ImageData(new Uint8ClampedArray(this.mem, ptr, w * h * 4), w, h);
      this.imageBuf = this.mem; this.imagePtr = ptr; this.imageW = w; this.imageH = h;
    }
    return this.image;
  }

  /** Pull `frames` interleaved stereo samples. Returns a fresh (transferable) copy. */
  audio(frames: number, sampleRate: number): Float32Array {
    frames = Math.min(frames, MAX_AUDIO_FRAMES);
    if (this.crashed) return new Float32Array(frames * 2);
    if (!this.audioRaw) {
      this.audioRaw = this.call(() => this.x.ecs_alloc(MAX_AUDIO_FRAMES * 8 + 4));
      this.audioPtr = (this.audioRaw + 3) & ~3; // Float32Array views need 4-byte alignment
    }
    this.call(() => this.x.ecs_audio(this.audioPtr, frames, sampleRate));
    return new Float32Array(this.mem, this.audioPtr, frames * 2).slice();
  }
}
