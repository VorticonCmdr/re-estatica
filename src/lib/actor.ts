/**
 * Ecstatica actors are trees of ellipsoids ("parts").  A part hangs off its parent's
 * ellipsoid centre (+OFFSET), is oriented by three 16-bit angles (R = Ry·Rx·Rz), and draws
 * an ellipsoid with half-axes VECTOR1 centred at VECTOR2 in its own frame.
 * Arms and legs are "2-part limbs": the hand/foot carries an absolute POSITION target in
 * actor space and the two bones above are solved by inverse kinematics.
 */
import { E, type FEvent } from './fant.ts';

export type Vec3 = [number, number, number];
export type Mat3 = Float64Array; // row-major 3×3

export interface Part {
  id: number; name: string; parent: number; children: number[];
  offset: Vec3; position: Vec3; rotate: Vec3; radii: Vec3; centre: Vec3; dispPnt: Vec3;
  colour: number; colourFlags: number; flags: number; depth: number;
}
export interface Point { id: number; part: number; offset: Vec3; }
export interface Tri { id: number; points: Vec3; front: number; back: number; flags: number; }

export interface Actor {
  index: number; name: string;
  parts: Map<number, Part>; order: number[]; root: number;
  points: Map<number, Point>; tris: Tri[];
  startPosition: Vec3; thingFlags: Vec3; rep: number; codes: Vec3;
  heldOffset: Vec3; heldRotate: Vec3;
  limbs: Limb[];
}
export interface Limb { root: number; mid: number; end: number; sign: number; }

export const FLAG_LIMB = 0x20;

export function buildActor(index: number, name: string, events: FEvent[], partName: (i: number) => string): Actor {
  const a: Actor = {
    index, name, parts: new Map(), order: [], root: -1, points: new Map(), tris: [],
    startPosition: [0, 0, 0], thingFlags: [0, 0, 0], rep: -1, codes: [0, 0, 0], heldOffset: [0, 0, 0], heldRotate: [0, 0, 0], limbs: [],
  };
  let tri: Tri | undefined;
  for (const e of events) {
    const v: Vec3 = [e.a, e.b, e.c];
    const p = a.parts.get(e.i);
    switch (e.t) {
      case E.ADD_PART_TO_THING:
      case E.ADD_PART: {
        const parent = e.t === E.ADD_PART ? e.i : -1;
        const part: Part = {
          id: e.a, name: partName(e.a), parent, children: [], offset: [0, 0, 0], position: [0, 0, 0], rotate: [0, 0, 0],
          radii: [0, 0, 0], centre: [0, 0, 0], dispPnt: [0, 0, 0], colour: 0, colourFlags: 0, flags: 0,
          depth: parent >= 0 ? (a.parts.get(parent)?.depth ?? 0) + 1 : 0,
        };
        a.parts.set(part.id, part); a.order.push(part.id);
        if (parent >= 0) a.parts.get(parent)?.children.push(part.id); else if (a.root < 0) a.root = part.id;
        break;
      }
      case E.OFFSET: if (p) p.offset = v; break;
      case E.POSITION: if (p) p.position = v; break;
      case E.ROTATE: if (p) p.rotate = v; break;
      case E.VECTOR1: if (p) p.radii = v; break;
      case E.VECTOR2: if (p) p.centre = v; break;
      case E.DISP_PNT: if (p) p.dispPnt = v; break;
      case E.COLOUR: if (p) { p.colour = e.a & 15; p.colourFlags = e.b & 0xffff; } break;
      case E.FLAGS: if (p) p.flags = e.a & 0xffff; break;
      case E.ADD_POINT: a.points.set(e.a, { id: e.a, part: e.i, offset: [0, 0, 0] }); break;
      case E.OFFSET_POINT: { const pt = a.points.get(e.i); if (pt) pt.offset = v; break; }
      case E.ADD_TRIANGLE: tri = { id: e.i, points: v, front: 0, back: 0, flags: 0 }; a.tris.push(tri); break;
      case E.COLOUR_TRIANGLE: if (tri) { tri.front = e.a; tri.back = e.b; } break;
      case E.TRIANGLE_FLAGS: if (tri) tri.flags = e.a & 0xffff; break;
      case E.START_POSITION: a.startPosition = v; break;
      case E.THING_FLAGS: a.thingFlags = v; break;
      case E.ACTOR_REP: a.rep = e.a; break;
      case E.THING_CODE: a.codes = v; break;
      case E.HELD_OFFSET: a.heldOffset = v; break;
      case E.HELD_ROTATE: a.heldRotate = v; break;
    }
  }
  for (const id of a.order) {
    const p = a.parts.get(id)!;
    if (!(p.flags & FLAG_LIMB) || !p.children.length) continue;
    const mid = a.parts.get(p.children[0])!;
    if (!mid.children.length) continue;
    a.limbs.push({ root: id, mid: mid.id, end: mid.children[0], sign: mid.rotate[0] <= 0 ? -1 : 1 });
  }
  return a;
}

// ───────────────────────────── maths ─────────────────────────────
const TAU = Math.PI * 2;
export function rotFromAngles(a: Vec3, out: Mat3 = new Float64Array(9)): Mat3 {
  const x = (a[0] / 65536) * TAU, y = (a[1] / 65536) * TAU, z = (a[2] / 65536) * TAU;
  const cx = Math.cos(x), sx = Math.sin(x), cy = Math.cos(y), sy = Math.sin(y), cz = Math.cos(z), sz = Math.sin(z);
  // Ry · Rx · Rz
  out[0] = cy * cz + sy * sx * sz; out[1] = -cy * sz + sy * sx * cz; out[2] = sy * cx;
  out[3] = cx * sz;                out[4] = cx * cz;                 out[5] = -sx;
  out[6] = -sy * cz + cy * sx * sz; out[7] = sy * sz + cy * sx * cz; out[8] = cy * cx;
  return out;
}
function mul(a: Mat3, b: Mat3, out: Mat3 = new Float64Array(9)): Mat3 {
  const r = out === a || out === b ? new Float64Array(9) : out;
  for (let i = 0; i < 3; i++) for (let j = 0; j < 3; j++) r[i * 3 + j] = a[i * 3] * b[j] + a[i * 3 + 1] * b[3 + j] + a[i * 3 + 2] * b[6 + j];
  if (r !== out) out.set(r);
  return out;
}
function xf(m: Mat3, v: Vec3): Vec3 {
  return [m[0] * v[0] + m[1] * v[1] + m[2] * v[2], m[3] * v[0] + m[4] * v[1] + m[5] * v[2], m[6] * v[0] + m[7] * v[1] + m[8] * v[2]];
}
const add = (a: Vec3, b: Vec3): Vec3 => [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
const sub = (a: Vec3, b: Vec3): Vec3 => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
const len = (a: Vec3) => Math.hypot(a[0], a[1], a[2]);
function rotX(t: number): Mat3 { const c = Math.cos(t), s = Math.sin(t); return Float64Array.of(1, 0, 0, 0, c, -s, 0, s, c); }
/** Shortest-arc rotation taking direction a onto direction b. */
function arc(a: Vec3, b: Vec3): Mat3 {
  const la = len(a) || 1, lb = len(b) || 1;
  const ax = a[0] / la, ay = a[1] / la, az = a[2] / la, bx = b[0] / lb, by = b[1] / lb, bz = b[2] / lb;
  const vx = ay * bz - az * by, vy = az * bx - ax * bz, vz = ax * by - ay * bx;
  const c = ax * bx + ay * by + az * bz;
  if (c < -0.999999) return Float64Array.of(-1, 0, 0, 0, -1, 0, 0, 0, 1);
  const k = 1 / (1 + c);
  return Float64Array.of(
    1 - k * (vy * vy + vz * vz), -vz + k * vx * vy, vy + k * vx * vz,
    vz + k * vx * vy, 1 - k * (vx * vx + vz * vz), -vx + k * vy * vz,
    -vy + k * vx * vz, vx + k * vy * vz, 1 - k * (vx * vx + vy * vy));
}

// ───────────────────────────── posing ─────────────────────────────
export interface PartPose { offset: Vec3; position: Vec3; rotate: Vec3; radii: Vec3; centre: Vec3; colour: number; }
export type Pose = Map<number, PartPose>;
export interface Solved { T: Vec3; R: Mat3; C: Vec3; radii: Vec3; colour: number; }

export function basePose(a: Actor): Pose {
  const pose: Pose = new Map();
  for (const [id, p] of a.parts) pose.set(id, { offset: [...p.offset], position: [...p.position], rotate: [...p.rotate], radii: [...p.radii], centre: [...p.centre], colour: p.colour });
  return pose;
}

export function solvePose(a: Actor, pose: Pose, useIk = true): Map<number, Solved> {
  const out = new Map<number, Solved>();
  const preset = new Set<number>();
  const limbOf = new Map<number, Limb>();
  if (useIk) for (const l of a.limbs) limbOf.set(l.root, l);
  for (const id of a.order) {
    const p = a.parts.get(id)!, s = pose.get(id)!;
    let cur = out.get(id);
    if (!cur) {
      cur = { T: [0, 0, 0], R: new Float64Array(9), C: [0, 0, 0], radii: s.radii, colour: s.colour };
      out.set(id, cur);
    }
    cur.radii = s.radii; cur.colour = s.colour;
    if (!preset.has(id)) {
      const parent = out.get(p.parent);
      if (!parent) { cur.T = [...s.offset]; rotFromAngles(s.rotate, cur.R); }
      else {
        const ps = pose.get(p.parent)!;
        cur.T = add(parent.T, xf(parent.R, add(ps.centre, s.offset)));
        mul(parent.R, rotFromAngles(s.rotate), cur.R);
      }
    }
    const limb = limbOf.get(id);
    if (limb && !preset.has(id)) {
      const ms = pose.get(limb.mid)!, es = pose.get(limb.end)!;
      const k = add(s.centre, ms.offset);             // knee/elbow in root frame
      const h = add(ms.centre, es.offset);            // hand/foot in mid frame
      const d = sub(es.position, cur.T);
      const dist = len(d);
      if (dist > 1e-3 && len(k) > 1e-3 && len(h) > 1e-3) {
        let t0 = Math.atan2(k[1], k[2]) - Math.atan2(h[1], h[2]);
        const reach = (t: number) => len(add(k, xf(rotX(t), h)));
        if (Math.abs(reach(t0) - (len(k) + len(h))) > Math.abs(reach(-t0) - (len(k) + len(h)))) t0 = -t0;
        let lo = 0, hi = Math.PI;
        for (let i = 0; i < 32; i++) { const m = (lo + hi) / 2; if (reach(t0 + limb.sign * m) > dist) lo = m; else hi = m; }
        const th = t0 + limb.sign * lo;
        const bend = rotX(th);
        const e = add(k, xf(bend, h));
        mul(arc(xf(cur.R, e), d), cur.R, cur.R);
        const mid: Solved = { T: add(cur.T, xf(cur.R, k)), R: mul(cur.R, bend), C: [0, 0, 0], radii: ms.radii, colour: ms.colour };
        const end: Solved = { T: add(mid.T, xf(mid.R, h)), R: rotFromAngles(es.rotate), C: [0, 0, 0], radii: es.radii, colour: es.colour };
        out.set(limb.mid, mid); out.set(limb.end, end);
        preset.add(limb.mid); preset.add(limb.end);
      }
    }
    cur = out.get(id)!;
    cur.C = add(cur.T, xf(cur.R, s.centre));
  }
  return out;
}

export function pointWorld(a: Actor, pose: Pose, solved: Map<number, Solved>, pointId: number): Vec3 | undefined {
  const pt = a.points.get(pointId);
  if (!pt) return undefined;
  const s = solved.get(pt.part), ps = pose.get(pt.part);
  if (!s || !ps) return undefined;
  return add(s.T, xf(s.R, add(ps.centre, pt.offset)));
}

// ───────────────────────────── animation ─────────────────────────────
export interface Track { type: number; part: number; times: number[]; values: Vec3[]; }
export interface Action {
  index: number; name: string;
  duration: number;      // in game ticks (3 per 18.2 Hz BIOS tick ≈ 1/54.6 s)
  flags: number; param: number; next: number;
  keyTimes: number[];    // 0…65535
  tracks: Track[];
  parts: Set<number>;
  eventCount: number;
  rootMotion: { time: number; move?: Vec3; turn?: Vec3 }[];
  cues: { time: number; kind: number; value: number }[];
}
const TRACKED = new Set<number>([E.ROTATE, E.OFFSET, E.POSITION, E.VECTOR1, E.VECTOR2]);

export function buildAction(index: number, name: string, events: FEvent[]): Action {
  const act: Action = { index, name, duration: 70, flags: 0, param: 0, next: -1, keyTimes: [], tracks: [], parts: new Set(), eventCount: events.length, rootMotion: [], cues: [] };
  const byKey = new Map<string, Track>();
  let time = 0;
  for (const e of events) {
    if (e.t === E.PSEUDO_ACTION) { act.duration = Math.max(1, e.a); act.flags = e.b & 0xffff; act.param = e.c; }
    else if (e.t === E.PSEUDO_ACTION_2) act.next = e.a;
    else if (e.t === E.PSEUDO_KEY) { time = e.a & 0xffff; act.keyTimes.push(time); }
    else if (TRACKED.has(e.t)) {
      const key = e.t + ':' + e.i;
      let tr = byKey.get(key);
      if (!tr) { tr = { type: e.t, part: e.i, times: [], values: [] }; byKey.set(key, tr); act.tracks.push(tr); act.parts.add(e.i); }
      tr.times.push(time); tr.values.push([e.a, e.b, e.c]);
    } else if (e.t === E.MOVE_THING) act.rootMotion.push({ time, move: [e.a, e.b, e.c] });
    else if (e.t === E.ROTATE_THING) act.rootMotion.push({ time, turn: [e.a, e.b, e.c] });
    else if (e.t === E.INTERACT) act.cues.push({ time, kind: e.a, value: e.b });
  }
  return act;
}

const wrap16 = (d: number) => ((((d + 32768) % 65536) + 65536) % 65536) - 32768;

function resetPose(base: Pose, out?: Pose): Pose {
  const pose: Pose = out ?? new Map();
  for (const [id, b] of base) {
    let s = pose.get(id);
    if (!s) { s = { offset: [0, 0, 0], position: [0, 0, 0], rotate: [0, 0, 0], radii: [0, 0, 0], centre: [0, 0, 0], colour: 0 }; pose.set(id, s); }
    for (let i = 0; i < 3; i++) { s.offset[i] = b.offset[i]; s.position[i] = b.position[i]; s.rotate[i] = b.rotate[i]; s.radii[i] = b.radii[i]; s.centre[i] = b.centre[i]; }
    s.colour = b.colour;
  }
  return pose;
}

/** Interpolate one channel at time t. `period` > 0 wraps around (looping); otherwise the ends hold. */
export function sampleTrack(tr: Track, t: number, period: number, rest: ArrayLike<number>, target: number[], angles: boolean) {
  const n = tr.times.length;
  if (!n) return;
  let k = 0;
  while (k < n && tr.times[k] < t) k++;
  let t0: number, t1: number, v0: ArrayLike<number>, v1: ArrayLike<number>;
  if (k === 0) {
    t1 = tr.times[0]; v1 = tr.values[0];
    if (period > 0) { t0 = tr.times[n - 1] - period; v0 = tr.values[n - 1]; } else { t0 = 0; v0 = [rest[0], rest[1], rest[2]]; }
  } else if (k === n) {
    t0 = tr.times[n - 1]; v0 = tr.values[n - 1];
    if (period > 0) { t1 = tr.times[0] + period; v1 = tr.values[0]; } else { t1 = t0; v1 = v0; }
  } else { t0 = tr.times[k - 1]; v0 = tr.values[k - 1]; t1 = tr.times[k]; v1 = tr.values[k]; }
  const u = t1 > t0 ? Math.min(1, Math.max(0, (t - t0) / (t1 - t0))) : 1;
  for (let i = 0; i < 3; i++) target[i] = angles ? v0[i] + wrap16(v1[i] - v0[i]) * u : v0[i] + (v1[i] - v0[i]) * u;
}

export function sampleTracks(base: Pose, tracks: Track[], t: number, period: number, out?: Pose): Pose {
  const pose = resetPose(base, out);
  for (const tr of tracks) {
    const s = pose.get(tr.part);
    if (!s) continue;
    const target = tr.type === E.ROTATE ? s.rotate : tr.type === E.OFFSET ? s.offset : tr.type === E.POSITION ? s.position : tr.type === E.VECTOR1 ? s.radii : s.centre;
    sampleTrack(tr, t, period, target, target, tr.type === E.ROTATE);
  }
  return pose;
}

/** Sample an action at t ∈ [0, 65536) on top of the actor's base pose. */
export function sampleAction(_a: Actor, base: Pose, act: Action, t: number, loop: boolean, out?: Pose): Pose {
  return sampleTracks(base, act.tracks, t, loop ? 65536 : 0, out);
}

/** Move a solved (actor-local) pose into the world: p' = R·p + position. */
export function placeInWorld(solved: Map<number, Solved>, position: Vec3, turn: Vec3) {
  const M = rotFromAngles(turn);
  for (const s of solved.values()) {
    s.T = add(xf(M, s.T), position);
    s.C = add(xf(M, s.C), position);
    s.R = mul(M, s.R, new Float64Array(9));
  }
}

// ───────────────────────────── scenes ─────────────────────────────
export interface SceneCue { frame: number; part: number; kind: number; value: number; }
export interface SceneTrack {
  actor: number; length: number; flags: number;
  keyFrames: number[];
  move: Track; turn: Track;
  tracks: Track[];
  cues: SceneCue[];
}
export interface Scene {
  index: number; name: string; length: number;
  header: Vec3; header2: Vec3; links: string[];
  tracks: SceneTrack[]; eventCount: number;
}

export function buildScene(index: number, name: string, events: FEvent[]): Scene {
  const sc: Scene = { index, name, length: 1, header: [0, 0, 0], header2: [0, 0, 0], links: [], tracks: [], eventCount: events.length };
  let cur: SceneTrack | undefined;
  let byKey = new Map<string, Track>();
  let frame = 0;
  for (const e of events) {
    if (e.t === E.PSEUDO_SCENE) sc.header = [e.a, e.b, e.c];
    else if (e.t === E.PSEUDO_SCENE_2) sc.header2 = [e.a, e.b, e.c];
    else if (e.t === E.NEXT_SCENE) { if (e.s) sc.links.push(e.s); }
    else if (e.t === E.PSEUDO_SCRIPT) {
      cur = { actor: e.c, length: Math.max(1, e.a), flags: e.b & 0xffff, keyFrames: [], move: { type: E.SCRIPT_MOVE, part: -1, times: [], values: [] }, turn: { type: E.SCRIPT_TURN, part: -1, times: [], values: [] }, tracks: [], cues: [] };
      byKey = new Map(); frame = 0;
      sc.tracks.push(cur);
      sc.length = Math.max(sc.length, cur.length);
    } else if (!cur) continue;
    else if (e.t === E.PSEUDO_KEY) { frame = e.a & 0xffff; cur.keyFrames.push(frame); sc.length = Math.max(sc.length, frame); }
    else if (e.t === E.SCRIPT_MOVE) { cur.move.times.push(frame); cur.move.values.push([e.a, e.b, e.c]); }
    else if (e.t === E.SCRIPT_TURN) { cur.turn.times.push(frame); cur.turn.values.push([e.a, e.b, e.c]); }
    else if (TRACKED.has(e.t)) {
      const key = e.t + ':' + e.i;
      let tr = byKey.get(key);
      if (!tr) { tr = { type: e.t, part: e.i, times: [], values: [] }; byKey.set(key, tr); cur.tracks.push(tr); }
      tr.times.push(frame); tr.values.push([e.a, e.b, e.c]);
    } else if (e.t === E.INTERACT) cur.cues.push({ frame, part: e.i, kind: e.a, value: e.b });
  }
  return sc;
}

// ───────────────────────────── colours ─────────────────────────────
/** The 16 ellipsoid colours → (palette ramp, darkness bias) as built by the game's map-palette init. */
export const COLOUR_RAMP: [ramp: number, bias: number][] = [
  [0, 0], [1, 80], [1, 48], [1, 0], [2, 48], [2, 0], [3, 48], [3, 0], [4, 48], [4, 0], [5, 48], [5, 0], [6, 48], [6, 0], [7, 48], [8, 0],
];
/** lightness 0…127 → palette index for one of the 16 part colours. */
export function shadeIndex(colour: number, lightness: number): number {
  const [ramp, bias] = COLOUR_RAMP[colour & 15];
  const t = Math.min(127, Math.max(0, (lightness >> 1) + 63 - bias));
  return Math.min(255, ramp * 32 + (t >> 2));
}
