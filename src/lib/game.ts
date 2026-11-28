import { Iso } from './iso.ts';
import { parseFant, type Fant, type FEvent, type FSound, type NameKind } from './fant.ts';
import { decodeMhwanh, isMhwanh } from './images.ts';

/** Slot layout of OFFSETS (big-endian u32 table into FILES/ECSTATIC). */
const SLOTS = { scene: [0, 1000], actor: [1000, 500], action: [1500, 1000], rep: [2500, 150], sound: [2650, 500], music: [3150, 375] } as const;
export type ChunkKind = keyof typeof SLOTS;

export interface Subtitle { key: string; text: string; }

export class Game {
  readonly iso: Iso;
  readonly main: Fant;                       // CODE/ECSTATIC.FAN: every name table, all scripts, the world map
  readonly archive: Uint8Array;              // FILES/ECSTATIC: thousands of concatenated FANT chunks
  readonly offsets: Uint32Array;
  readonly palette: Uint8Array;              // global VGA palette (from TITLE_S.RAW)
  private sortedOffsets: number[];
  private cache = new Map<string, Fant>();

  constructor(bytes: Uint8Array) {
    this.iso = new Iso(bytes);
    for (const need of ['CODE/ECSTATIC.FAN', 'FILES/ECSTATIC', 'OFFSETS', 'TITLE_S.RAW']) {
      if (!this.iso.has(need)) throw new Error(`This image does not look like Ecstatica (missing ${need})`);
    }
    this.main = parseFant(this.iso.file('CODE/ECSTATIC.FAN'));
    this.archive = this.iso.file('FILES/ECSTATIC');
    const off = this.iso.file('OFFSETS');
    const dv = new DataView(off.buffer, off.byteOffset, off.byteLength);
    this.offsets = new Uint32Array(off.length >> 2);
    for (let i = 0; i < this.offsets.length; i++) this.offsets[i] = dv.getUint32(i * 4, false);
    this.sortedOffsets = [...this.offsets].filter(o => o !== 0xffffffff).sort((a, b) => a - b);
    this.sortedOffsets.push(this.archive.length);
    this.palette = decodeMhwanh(this.iso.file('TITLE_S.RAW')).palette;
  }

  names(kind: NameKind): string[] { return this.main.names![kind]; }
  name(kind: NameKind, idx: number): string { return this.main.names![kind][idx] ?? `#${idx}`; }

  /** Indices of the populated slots of one archive section. */
  indices(kind: ChunkKind): number[] {
    const [start, count] = SLOTS[kind];
    const out: number[] = [];
    for (let i = 0; i < count; i++) if (this.offsets[start + i] !== 0xffffffff) out.push(i);
    return out;
  }

  chunkOffset(kind: ChunkKind, idx: number): number {
    const [start, count] = SLOTS[kind];
    if (idx < 0 || idx >= count) return -1;
    const o = this.offsets[start + idx];
    return o === 0xffffffff ? -1 : o;
  }

  chunkSize(kind: ChunkKind, idx: number): number {
    const o = this.chunkOffset(kind, idx);
    if (o < 0) return 0;
    let lo = 0, hi = this.sortedOffsets.length - 1;
    while (lo < hi) { const m = (lo + hi) >> 1; if (this.sortedOffsets[m] > o) hi = m; else lo = m + 1; }
    return this.sortedOffsets[lo] - o;
  }

  chunkBytes(kind: ChunkKind, idx: number): Uint8Array {
    const o = this.chunkOffset(kind, idx);
    return this.archive.subarray(o, o + this.chunkSize(kind, idx));
  }

  chunk(kind: Exclude<ChunkKind, 'music'>, idx: number): Fant | undefined {
    const key = kind + idx;
    let f = this.cache.get(key);
    if (!f) {
      const o = this.chunkOffset(kind, idx);
      if (o < 0) return undefined;
      f = parseFant(this.archive, o);
      if (this.cache.size > 600) this.cache.clear();
      this.cache.set(key, f);
    }
    return f;
  }

  actorEvents(idx: number): FEvent[] { return this.chunk('actor', idx)?.actor ?? []; }
  actionEvents(idx: number): FEvent[] { return this.chunk('action', idx)?.action ?? []; }
  sceneEvents(idx: number): FEvent[] { return this.chunk('scene', idx)?.scene ?? []; }
  repEvents(idx: number): FEvent[] { return this.chunk('rep', idx)?.rep ?? []; }

  sound(idx: number): { info: FSound; rate: number; pcm: Int8Array } | undefined {
    const f = this.chunk('sound', idx);
    const info = f?.sounds[0];
    if (!info) return undefined;
    const a = this.archive, p = info.dataOffset;
    const hdr = a[p] | (a[p + 1] << 8);
    const rate = a[p + 16] | (a[p + 17] << 8);
    const start = p + (hdr > 0 && hdr < info.length ? hdr : 32);
    const end = p + info.length;
    return { info, rate: rate || 11025, pcm: new Int8Array(a.buffer, a.byteOffset + start, end - start) };
  }

  /** Still images: every "mhwanh" RAW on the disc. */
  imagePaths(): string[] {
    return this.iso.entries.filter(e => !e.dir && /\.RAW$/i.test(e.name) && !e.path.toUpperCase().startsWith('VIEWS/') && isMhwanh(this.iso.file(e.path))).map(e => e.path);
  }

  viewPaths(): string[] {
    return this.iso.entries.filter(e => !e.dir && e.path.toUpperCase().startsWith('VIEWS/')).map(e => e.path);
  }

  subtitles(path: string): Subtitle[] {
    if (!this.iso.has(path)) return [];
    const text = decodeDos(this.iso.file(path));
    const out: Subtitle[] = [];
    const lines = text.split(/\r?\n/);
    let key = '';
    let buf: string[] = [];
    const flush = () => { if (key && buf.length) out.push({ key, text: buf.join('\n') }); key = ''; buf = []; };
    for (const raw of lines) {
      const l = raw.trimEnd();
      if (/^\s*[-*_=]{5,}/.test(l) || l.trimStart().startsWith('/')) { flush(); continue; }
      if (!l.trim()) { if (buf.length) flush(); continue; }
      if (!key) key = l.trim(); else buf.push(l.replace(/^"|"$/g, ''));
    }
    flush();
    return out;
  }
}

const CP850 =
  'ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜø£Ø×ƒáíóúñÑªº¿®¬½¼¡«»░▒▓│┤ÁÂÀ©╣║╗╝¢¥┐└┴┬├─┼ãÃ╚╔╩╦╠═╬¤ðÐÊËÈıÍÎÏ┘┌█▄¦Ì▀ÓßÔÒõÕµþÞÚÛÙýÝ¯´\u00ad±‗¾¶§÷¸°¨·¹³²■\u00a0';

/**
 * Text files on the disc are not consistent: FRENCH.TXT is DOS code page 850, GERMAN.TXT is Latin-1.
 * Decode both ways and keep whichever turns more of the high bytes into actual letters.
 */
export function decodeDos(b: Uint8Array): string {
  let dos = '', latin = '', dosScore = 0, latinScore = 0;
  const letter = /\p{L}/u;
  for (let i = 0; i < b.length; i++) {
    const c = b[i];
    if (c < 0x80) { const ch = String.fromCharCode(c); dos += ch; latin += ch; continue; }
    const a = CP850[c - 0x80], l = c < 0xa0 ? '\ufffd' : String.fromCharCode(c);
    dos += a; latin += l;
    if (letter.test(a)) dosScore++;
    if (letter.test(l)) latinScore++;
  }
  return latinScore > dosScore ? latin : dos;
}

/** Fetch with progress – the image is ~63 MB. */
export async function fetchBytes(url: string, onProgress: (loaded: number, total: number) => void): Promise<Uint8Array> {
  const res = await fetch(url);
  if (!res.ok || !res.body) throw new Error(`HTTP ${res.status}`);
  const total = Number(res.headers.get('Content-Length')) || 0;
  if ((res.headers.get('Content-Type') ?? '').includes('text/html')) throw new Error('not found');
  const reader = res.body.getReader();
  const chunks: Uint8Array[] = [];
  let loaded = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    chunks.push(value); loaded += value.length;
    onProgress(loaded, total);
  }
  const out = new Uint8Array(loaded);
  let o = 0;
  for (const c of chunks) { out.set(c, o); o += c.length; }
  return out;
}
