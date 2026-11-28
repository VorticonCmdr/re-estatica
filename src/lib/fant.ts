/**
 * FANT container – the single file format behind almost everything in Ecstatica:
 * actors (ellipsoid skeletons), actions (key-framed animation), scenes (cut-scene
 * scripts), repertoires, sounds, the "slang" scripts and the world map.
 * Everything is a stream of 10-byte big-endian events: (type, index, v1, v2, v3).
 */
export const EV = [
  'NO_EVENT', 'ROTATE', 'OFFSET', 'COLOUR', 'VECTOR1', 'VECTOR2', 'VECTOR3', 'ADD_PART', 'ADD_THING', 'TYPE',
  'ADD_PART_TO_THING', 'PSEUDO_ACTION', 'PSEUDO_KEY', 'DISP_PNT', 'FLAGS', 'MOVE_ACT', 'RAND_ACT', 'RAND_INFO',
  'ROTATE_THING', 'MOVE_THING', 'START_POSITION', 'THING_FLAGS', 'SCRIPT_MOVE', 'SCRIPT_TURN', 'SPAWN_ACTION',
  'PSEUDO_SCENE', 'PSEUDO_SCRIPT', 'NEXT_SCENE', 'ANCHOR_PART', 'LOOSEN_JOINT', 'UNLOOSEN_JOINT', 'POSITION',
  '2_PART_LIMB', 'FIX_PART', 'UNFIX_PART', 'UNMAKE_LIMB', 'REORIENT_THING', 'PSEUDO_ADJUNCT', 'PSEUDO_ADJUNCT_2',
  'ABSOLUTE_POS', 'ABSOLUTE_ROT', 'ADD_POINT', 'OFFSET_POINT', 'ADD_TRIANGLE', 'COLOUR_TRIANGLE', 'TRIANGLE_FLAGS',
  'INTERACT', 'PSEUDO_ACTION_2', 'POINT_TO_POINT', 'HELD_OFFSET', 'HELD_ROTATE', 'BACKGROUND', 'PSEUDO_SCENE_2',
  'PSEUDO_REP', 'REP_ENTRY', 'ACTOR_REP', 'DEF_ROTATE', 'DEF_OFFSET', 'DEF_VECTOR1', 'DEF_VECTOR2', 'DEF_COLOUR',
  'DEF_FLAGS', 'DEF_POSITION', 'CUT_PART', 'HELD_OFF_LEFT', 'HELD_ROT_LEFT', 'THING_CODE',
] as const;

export const E = Object.fromEntries(EV.map((n, i) => [n, i])) as Record<(typeof EV)[number], number>;

export interface FEvent { t: number; i: number; a: number; b: number; c: number; s?: string; }

export interface FSound { nameIdx: number; flags: number; rateField: number; length: number; volume: number; dataOffset: number; }
export interface FCode { nameIdx: number; tokens: number[]; lines: string[]; }
export interface FCamera { x: number; y: number; z: number; ax: number; ay: number; az: number; f: number; }
export interface FMapArea { nameIdx: number; values: number[]; }

export interface Fant {
  version: number;
  compact: boolean;                 // true → no name tables (archive chunk)
  names?: Record<NameKind, string[]>;
  action: FEvent[]; actor: FEvent[]; scene: FEvent[]; rep: FEvent[];
  codes: FCode[];
  sounds: FSound[];
  world?: { sectorMap: Uint16Array; sections: Uint8Array; sectionCount: number; cameras: FCamera[]; mapAreas: FMapArea[] };
  start: number; end: number;
}

export type NameKind = 'part' | 'actor' | 'action' | 'scene' | 'point' | 'tri' | 'code' | 'rep' | 'sound' | 'maparea';
const NAME_KINDS: NameKind[] = ['part', 'actor', 'action', 'scene', 'point', 'tri', 'code', 'rep', 'sound', 'maparea'];

class Cur {
  dv: DataView;
  constructor(readonly b: Uint8Array, public p: number) { this.dv = new DataView(b.buffer, b.byteOffset, b.byteLength); }
  be16() { const v = this.dv.getInt16(this.p, false); this.p += 2; return v; }
  le16() { const v = this.dv.getInt16(this.p, true); this.p += 2; return v; }
  u8() { return this.b[this.p++]; }
  cstr() {
    let s = '';
    while (this.b[this.p] !== 0) s += String.fromCharCode(this.b[this.p++]);
    this.p++;
    return s;
  }
  names() {
    const out: string[] = [];
    while (this.b[this.p] !== 0) out.push(this.cstr());
    this.p++;
    return out;
  }
  events() {
    const out: FEvent[] = [];
    for (;;) {
      const t = this.be16(), i = this.be16(), a = this.be16(), b = this.be16(), c = this.be16();
      if (t === 0) break;
      const ev: FEvent = { t, i, a, b, c };
      if (t === E.NEXT_SCENE && i !== 0) ev.s = this.cstr();
      out.push(ev);
    }
    return out;
  }
}

export function parseFant(bytes: Uint8Array, offset = 0): Fant {
  const r = new Cur(bytes, offset);
  if (!(bytes[offset] === 0x46 && bytes[offset + 1] === 0x41 && bytes[offset + 2] === 0x4e && bytes[offset + 3] === 0x54)) {
    throw new Error(`No FANT signature at 0x${offset.toString(16)}`);
  }
  r.p += 4;
  const version = r.be16();
  const compact = r.be16() !== 0;
  r.p += 26;
  const f: Fant = { version, compact, action: [], actor: [], scene: [], rep: [], codes: [], sounds: [], start: offset, end: 0 };
  if (!compact) {
    f.names = {} as Record<NameKind, string[]>;
    for (const k of NAME_KINDS) f.names[k] = r.names();
  }
  f.action = r.events();
  f.actor = r.events();
  f.scene = r.events();
  const nCodes = r.be16();
  for (let n = 0; n < nCodes; n++) {
    const nameIdx = r.be16();
    const tokens: number[] = [];
    for (;;) {
      const t = r.be16() & 0xffff;
      if (t === 0) break;
      tokens.push(t);
      if ((t & 0xf000) === 0xe000) r.p += ((t & 0xfff) + 1) >> 1 << 1;   // inline string literal
    }
    const nl = r.be16();
    const lines: string[] = [];
    for (let l = 0; l < nl; l++) lines.push(r.cstr());
    f.codes.push({ nameIdx, tokens, lines });
  }
  f.rep = r.events();
  while (r.u8() !== 0) {
    const nameIdx = r.le16();
    const flags = r.le16() & 0xffff;
    const rateField = r.le16() & 0xffff;
    const length = r.dv.getInt32(r.p, true); r.p += 4;
    const volume = r.le16();
    f.sounds.push({ nameIdx, flags, rateField, length, volume, dataOffset: r.p });
    r.p += length;
  }
  if (r.be16() !== 0) {
    const sectorMap = new Uint16Array(128 * 128);
    for (let i = 0; i < sectorMap.length; i++) sectorMap[i] = r.dv.getUint16(r.p + i * 2, true);
    r.p += 128 * 128 * 2;
    const sectionCount = r.dv.getInt32(r.p, false); r.p += 4;
    const sections = bytes.subarray(r.p, r.p + sectionCount * 10);
    r.p += sectionCount * 10;
    const nCam = r.le16();
    const cameras: FCamera[] = [];
    for (let i = 0; i < nCam; i++) {
      cameras.push({ x: r.le16(), y: r.le16(), z: r.le16(), ax: r.le16(), ay: r.le16(), az: r.le16(), f: r.le16() });
    }
    const mapAreas: FMapArea[] = [];
    while (r.u8() !== 0) {
      const nameIdx = r.le16();
      const n = r.le16();
      const values: number[] = [];
      for (let i = 0; i < Math.min(n, 10); i++) values.push(r.le16());
      mapAreas.push({ nameIdx, values });
    }
    f.world = { sectorMap, sections, sectionCount, cameras, mapAreas };
  }
  f.end = r.p;
  return f;
}
