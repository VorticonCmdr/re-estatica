// Save slots for the engine's menu: a synchronous in-memory map (the wasm `SaveStore` imports read
// and write it during a tick) mirrored to IndexedDB, with a localStorage fallback, so saved games
// survive reloads. Load it before `ecs_init` so the menu sees the persisted slots at once.

export const SLOTS = 10;
const DB = 'ecstatica', STORE = 'saves', LS = 'ecstatica.save.';

function openDb(): Promise<IDBDatabase> {
  return new Promise((res, rej) => {
    const r = indexedDB.open(DB, 1);
    r.onupgradeneeded = () => { if (!r.result.objectStoreNames.contains(STORE)) r.result.createObjectStore(STORE); };
    r.onsuccess = () => res(r.result);
    r.onerror = () => rej(r.error);
    r.onblocked = () => rej(new Error('IndexedDB blocked'));
  });
}

const b64 = {
  enc(u: Uint8Array) { let s = ''; for (let i = 0; i < u.length; i += 0x8000) s += String.fromCharCode(...u.subarray(i, i + 0x8000)); return btoa(s); },
  dec(s: string) { const b = atob(s), u = new Uint8Array(b.length); for (let i = 0; i < b.length; i++) u[i] = b.charCodeAt(i); return u; },
};

export class SaveSlots {
  private map = new Map<number, Uint8Array>();
  private db?: IDBDatabase;
  /** Called after any slot changed (menu save, import, delete). */
  onChange: () => void = () => {};

  /** Read every persisted slot into memory. Never throws (storage may be unavailable). */
  static async open(): Promise<SaveSlots> {
    const s = new SaveSlots();
    try {
      s.db = await openDb();
      const tx = s.db.transaction(STORE, 'readonly'), st = tx.objectStore(STORE);
      await Promise.all(Array.from({ length: SLOTS }, (_, k) => new Promise<void>(done => {
        const r = st.get(k);
        r.onsuccess = () => { const v = r.result; if (v instanceof ArrayBuffer) s.map.set(k, new Uint8Array(v)); else if (v instanceof Uint8Array) s.map.set(k, v); done(); };
        r.onerror = () => done();
      })));
    } catch (err) {
      console.warn('[saves] IndexedDB unavailable, using localStorage', err);
      s.db = undefined;
    }
    // localStorage fallback copies (written when IndexedDB failed)
    for (let k = 0; k < SLOTS; k++) {
      if (s.map.has(k)) continue;
      try { const v = localStorage.getItem(LS + k); if (v) s.map.set(k, b64.dec(v)); } catch { /* ignore */ }
    }
    return s;
  }

  get(slot: number): Uint8Array | undefined { return this.map.get(slot); }
  has(slot: number) { return this.map.has(slot); }

  set(slot: number, data: Uint8Array) {
    if (slot < 0 || slot >= SLOTS) throw new Error(`slot ${slot} out of range`);
    const copy = data.slice();
    this.map.set(slot, copy);
    this.persist(slot, copy);
    queueMicrotask(() => this.onChange());
  }

  delete(slot: number) {
    this.map.delete(slot);
    this.persist(slot, undefined);
    queueMicrotask(() => this.onChange());
  }

  private persist(slot: number, data: Uint8Array | undefined) {
    const lsWrite = () => {
      try { if (data) localStorage.setItem(LS + slot, b64.enc(data)); else localStorage.removeItem(LS + slot); }
      catch (err) { console.warn('[saves] could not persist slot', slot, err); }
    };
    if (!this.db) return lsWrite();
    try {
      const tx = this.db.transaction(STORE, 'readwrite'), st = tx.objectStore(STORE);
      if (data) st.put(data.buffer.slice(data.byteOffset, data.byteOffset + data.byteLength), slot); else st.delete(slot);
      tx.onerror = () => { console.warn('[saves] IndexedDB write failed, falling back', tx.error); lsWrite(); };
      if (!data) try { localStorage.removeItem(LS + slot); } catch { /* ignore */ }
    } catch { lsWrite(); }
  }
}
