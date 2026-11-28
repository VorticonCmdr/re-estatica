import * as THREE from 'three';
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';
import { h } from './dom.ts';

/** A self-sizing three.js viewport with orbit controls and a soft studio floor. */
export class ThreeStage {
  readonly el = h('div', { class: 'three' });
  readonly renderer: THREE.WebGLRenderer;
  readonly scene = new THREE.Scene();
  readonly camera = new THREE.PerspectiveCamera(32, 1, 10, 60000);
  readonly controls: OrbitControls;
  readonly floor = new THREE.Group();
  onFrame?: (dt: number) => void;
  private raf = 0;
  private last = performance.now();
  private ro: ResizeObserver;

  constructor(host: HTMLElement, opts: { floor?: boolean } = {}) {
    this.renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true, preserveDrawingBuffer: true });
    this.renderer.setPixelRatio(Math.min(2, window.devicePixelRatio || 1));
    this.renderer.setClearColor(0x000000, 0);
    this.el.style.background = 'radial-gradient(1100px 700px at 50% 38%, #24211d 0%, #121110 55%, #0b0a09 100%)';
    this.el.appendChild(this.renderer.domElement);
    host.appendChild(this.el);
    this.controls = new OrbitControls(this.camera, this.renderer.domElement);
    this.controls.enableDamping = true; this.controls.dampingFactor = 0.09;
    this.controls.zoomToCursor = true;
    this.controls.maxPolarAngle = Math.PI * 0.94;
    if (opts.floor !== false) this.buildFloor();
    this.ro = new ResizeObserver(() => this.resize());
    this.ro.observe(this.el);
    this.resize();
    const loop = (now: number) => {
      this.raf = requestAnimationFrame(loop);
      const dt = Math.min(0.1, (now - this.last) / 1000);
      this.last = now;
      this.onFrame?.(dt);
      this.controls.update();
      this.renderer.render(this.scene, this.camera);
    };
    this.raf = requestAnimationFrame(loop);
  }

  private buildFloor() {
    const c = document.createElement('canvas');
    c.width = c.height = 256;
    const g = c.getContext('2d')!;
    const grad = g.createRadialGradient(128, 128, 0, 128, 128, 128);
    grad.addColorStop(0, 'rgba(0,0,0,0.55)'); grad.addColorStop(0.45, 'rgba(0,0,0,0.22)'); grad.addColorStop(1, 'rgba(0,0,0,0)');
    g.fillStyle = grad; g.fillRect(0, 0, 256, 256);
    const shadow = new THREE.Mesh(new THREE.CircleGeometry(1, 48), new THREE.MeshBasicMaterial({ map: new THREE.CanvasTexture(c), transparent: true, depthWrite: false }));
    shadow.rotation.x = -Math.PI / 2; shadow.name = 'shadow';
    const grid = new THREE.PolarGridHelper(1, 12, 5, 72, 0xe3a34f, 0xe3a34f);
    (grid.material as THREE.LineBasicMaterial).transparent = true;
    (grid.material as THREE.LineBasicMaterial).opacity = 0.09;
    (grid.material as THREE.LineBasicMaterial).depthWrite = false;
    grid.name = 'grid';
    this.floor.add(shadow, grid);
    this.scene.add(this.floor);
  }

  /** Scale the floor decoration and aim the camera at a bounding box (three space). */
  frame(box: THREE.Box3, opts: { azimuth?: number; elevation?: number; keepAngle?: boolean } = {}) {
    if (box.isEmpty()) return;
    const size = box.getSize(new THREE.Vector3()), centre = box.getCenter(new THREE.Vector3());
    const radius = Math.max(size.x, size.y, size.z) * 0.5 + 1;
    const dist = (radius / Math.tan((this.camera.fov * Math.PI) / 360)) * 1.28;
    let dir: THREE.Vector3;
    if (opts.keepAngle) dir = this.camera.position.clone().sub(this.controls.target).normalize();
    else {
      const az = opts.azimuth ?? -0.5, el = opts.elevation ?? 0.16;
      dir = new THREE.Vector3(Math.sin(az) * Math.cos(el), Math.sin(el), -Math.cos(az) * Math.cos(el));
    }
    const aim = centre.clone(); aim.y -= size.y * 0.09;     // leave room for the floating dock
    this.controls.target.copy(aim);
    this.camera.position.copy(aim).addScaledVector(dir, dist * 1.08);
    this.camera.near = Math.max(1, dist / 200); this.camera.far = dist * 40;
    this.camera.updateProjectionMatrix();
    this.controls.minDistance = radius * 0.15; this.controls.maxDistance = dist * 8;
    const footprint = Math.max(size.x, size.z) * 0.5;
    const shadow = this.floor.getObjectByName('shadow'), grid = this.floor.getObjectByName('grid');
    const groundY = Math.abs(box.min.y) < size.y * 0.25 ? 0 : box.min.y;   // most actors stand on y = 0
    this.floor.position.set(centre.x, groundY, centre.z);
    shadow?.scale.setScalar(footprint * 1.7 + 20);
    grid?.scale.setScalar(Math.max(radius * 2.6, 200));
    this.controls.update();
  }

  resize() {
    const w = this.el.clientWidth || 1, hh = this.el.clientHeight || 1;
    this.renderer.setSize(w, hh, false);
    this.camera.aspect = w / hh;
    this.camera.updateProjectionMatrix();
  }

  dispose() {
    cancelAnimationFrame(this.raf);
    this.ro.disconnect();
    this.controls.dispose();
    this.scene.traverse(o => {
      const m = o as THREE.Mesh;
      m.geometry?.dispose?.();
      const mat = m.material as THREE.Material | THREE.Material[] | undefined;
      if (Array.isArray(mat)) mat.forEach(x => x.dispose()); else mat?.dispose?.();
    });
    this.renderer.dispose();
    this.renderer.forceContextLoss();
    this.el.remove();
  }
}
