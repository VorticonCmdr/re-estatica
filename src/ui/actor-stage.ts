import * as THREE from 'three';
import { basePose, sampleAction, solvePose, type Action, type Actor, type Pose } from '../lib/actor.ts';
import type { Game } from '../lib/game.ts';
import { Rig, paletteTexture } from './rig.ts';
import { ThreeStage } from './three-stage.ts';

/** BIOS timer (PIT channel 0 at its default divisor): 1193182 / 65536 ≈ 18.2065 Hz. */
export const BIOS_HZ = 1193182 / 65536;
/** Game time advances 3 ticks per BIOS timer tick (reverse engineered). */
export const TICKS_PER_BIOS_TICK = 3;
/** ≈ 54.62 game ticks per second. */
export const TICKS_PER_SECOND = BIOS_HZ * TICKS_PER_BIOS_TICK;
/** The original renders one frame per BIOS timer tick: ≈ 18.2 fps. */
export const ORIGINAL_FPS = BIOS_HZ;

/**
 * Wall-clock gate for the "18 fps (original)" mode: `step(dt)` is true when a new original frame
 * is due (always true when stepping is off). Playback time keeps running continuously; only the
 * moments at which the pose is re-sampled are quantised to the 18.2 Hz grid.
 */
export class FrameGate {
  on = false;
  private acc = 0;
  step(dt: number): boolean {
    if (!this.on) return true;
    this.acc += dt;
    if (this.acc < 1 / ORIGINAL_FPS) return false;
    this.acc %= 1 / ORIGINAL_FPS;
    return true;
  }
}
let palTex: THREE.DataTexture | undefined;
export const sharedPalette = (g: Game) => (palTex ??= paletteTexture(g.palette));

/** Viewport that poses one actor, optionally driven by an action. */
export class ActorStage {
  readonly three: ThreeStage;
  rig!: Rig;
  actor!: Actor;
  action?: Action;
  private base!: Pose;
  private pose: Pose = new Map();
  time = 0;                 // 0…65536
  playing = true;
  speed = 1;
  loop = true;
  ik = true;
  /** Re-pose only at the original 18.2 Hz frame rate (stepped) instead of every display frame. */
  readonly gate = new FrameGate();
  turntable = false;
  selected: number | null = null;
  onTime?: () => void;
  onPick?: (part: number | null) => void;
  private dirty = true;

  constructor(host: HTMLElement, private game: Game) {
    this.three = new ThreeStage(host);
    this.three.onFrame = dt => this.frame(dt);
    const canvas = this.three.renderer.domElement;
    let down: { x: number; y: number } | null = null;
    canvas.addEventListener('pointerdown', e => { down = { x: e.clientX, y: e.clientY }; });
    canvas.addEventListener('pointerup', e => {
      if (!down || Math.hypot(e.clientX - down.x, e.clientY - down.y) > 4) return;
      const r = canvas.getBoundingClientRect();
      const ray = new THREE.Raycaster();
      ray.setFromCamera(new THREE.Vector2(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1), this.three.camera);
      this.onPick?.(this.rig.pick(ray));
    });
  }

  setActor(actor: Actor, opts: { keepCamera?: boolean } = {}) {
    if (this.rig) { this.three.scene.remove(this.rig.group); this.rig.dispose(); }
    this.actor = actor;
    this.base = basePose(actor);
    this.pose = new Map();
    this.rig = new Rig(actor, this.game.palette, sharedPalette(this.game));
    this.three.scene.add(this.rig.group);
    this.rig.update(this.base, solvePose(actor, this.base, this.ik));
    this.three.frame(this.rig.box.clone(), { keepAngle: opts.keepCamera });
    this.dirty = true;
  }

  setAction(action?: Action) { this.action = action; this.time = 0; this.dirty = true; this.onTime?.(); }
  set smooth(v: boolean) { this.rig.smooth = v; this._smooth = v; }
  private _smooth = false;
  set skeleton(v: boolean) { this.rig.skeleton = v; this._skeleton = v; }
  private _skeleton = false;
  applyLook() { this.rig.smooth = this._smooth; this.rig.skeleton = this._skeleton; this.rig.highlight(this.selected); }
  select(part: number | null) { this.selected = part; this.rig.highlight(part); }
  seek(t: number) { this.time = Math.max(0, Math.min(65535, t)); this.dirty = true; this.onTime?.(); }
  invalidate() { this.dirty = true; }
  resetCamera() { this.three.frame(this.rig.box.clone()); }

  get seconds() { return this.action ? this.action.duration / TICKS_PER_SECOND : 0; }

  private frame(dt: number) {
    if (this.turntable) {
      const c = this.three.camera.position, t = this.three.controls.target;
      const a = dt * 0.5, dx = c.x - t.x, dz = c.z - t.z;
      c.x = t.x + dx * Math.cos(a) - dz * Math.sin(a); c.z = t.z + dx * Math.sin(a) + dz * Math.cos(a);
    }
    if (this.action && this.playing) {
      this.time += (dt * this.speed / Math.max(0.05, this.seconds)) * 65536;
      if (this.time >= 65536) { if (this.loop) this.time %= 65536; else { this.time = 65535; this.playing = false; } }
      if (this.gate.step(dt)) this.dirty = true;
      this.onTime?.();
    }
    if (!this.dirty) return;
    this.dirty = false;
    const pose = this.action ? sampleAction(this.actor, this.base, this.action, this.time, this.loop, this.pose) : this.base;
    this.rig.update(pose, solvePose(this.actor, pose, this.ik));
  }

  dispose() { this.rig?.dispose(); this.three.dispose(); }
}

// ───────────── tiny offscreen renderer for list thumbnails ─────────────
let thumbRenderer: THREE.WebGLRenderer | undefined;
const thumbScene = new THREE.Scene();
const thumbCam = new THREE.PerspectiveCamera(30, 64 / 40, 1, 100000);

export function paintActorThumb(canvas: HTMLCanvasElement, game: Game, actor: Actor) {
  const W = 128, H = 80;
  if (!thumbRenderer) {
    thumbRenderer = new THREE.WebGLRenderer({ antialias: true, alpha: true, preserveDrawingBuffer: true });
    thumbRenderer.setSize(W, H, false);
    thumbRenderer.setClearColor(0x000000, 0);
  }
  const rig = new Rig(actor, game.palette, sharedPalette(game));
  const pose = basePose(actor);
  rig.update(pose, solvePose(actor, pose));
  thumbScene.add(rig.group);
  const size = rig.box.getSize(new THREE.Vector3()), centre = rig.box.getCenter(new THREE.Vector3());
  const fovV = (thumbCam.fov * Math.PI) / 360, fovH = Math.atan(Math.tan(fovV) * thumbCam.aspect);
  const dist = Math.max(size.y / 2 / Math.tan(fovV), Math.max(size.x, size.z) / 2 / Math.tan(fovH)) * 1.12 + Math.max(size.x, size.z) / 2;
  const dir = new THREE.Vector3(Math.sin(-0.55), 0.18, -Math.cos(-0.55)).normalize();
  thumbCam.position.copy(centre).addScaledVector(dir, dist);
  thumbCam.near = dist / 50; thumbCam.far = dist * 10; thumbCam.updateProjectionMatrix();
  thumbCam.lookAt(centre);
  thumbRenderer.render(thumbScene, thumbCam);
  thumbScene.remove(rig.group);
  rig.dispose();
  canvas.width = W; canvas.height = H;
  const g = canvas.getContext('2d')!;
  g.fillStyle = '#1b1917'; g.fillRect(0, 0, W, H);
  g.drawImage(thumbRenderer.domElement, 0, 0);
}
