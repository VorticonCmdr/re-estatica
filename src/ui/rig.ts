/** three.js rendering of one ellipsoid actor: instanced unit spheres + palette-ramp shading like the original. */
import * as THREE from 'three';
import { COLOUR_RAMP, pointWorld, shadeIndex, type Actor, type Pose, type Solved } from '../lib/actor.ts';

const SPHERE = new THREE.SphereGeometry(1, 32, 20);
const LIGHT = new THREE.Vector3(-0.42, 0.62, 0.66).normalize();

const VERT = /* glsl */ `
attribute float aRamp; attribute float aBias; attribute float aGlow;
varying vec3 vN; varying float vRamp; varying float vBias; varying float vGlow;
void main() {
  mat3 m = mat3(instanceMatrix);
  vec3 n = m[0] * (normal.x / dot(m[0], m[0])) + m[1] * (normal.y / dot(m[1], m[1])) + m[2] * (normal.z / dot(m[2], m[2]));
  vN = normalMatrix * n;
  vRamp = aRamp; vBias = aBias; vGlow = aGlow;
  gl_Position = projectionMatrix * modelViewMatrix * instanceMatrix * vec4(position, 1.0);
}`;
const FRAG = /* glsl */ `
uniform sampler2D uPal; uniform float uSmooth; uniform vec3 uLight; uniform float uDim;
varying vec3 vN; varying float vRamp; varying float vBias; varying float vGlow;
vec3 pal(float i) { return texture2D(uPal, vec2((clamp(i, 0.0, 255.0) + 0.5) / 256.0, 0.5)).rgb; }
void main() {
  vec3 n = normalize(vN);
  float d = max(dot(n, uLight), 0.0);
  float light = 0.16 + 0.84 * d + 0.25 * pow(d, 24.0);          // lightness 0…1 (the game looks this up in SHADEMAP)
  float t = clamp(light * 63.5 + 63.0 - vBias, 0.0, 127.0) / 4.0; // → shade inside the 32-step ramp
  float base = vRamp * 32.0;
  vec3 c = mix(pal(base + floor(t)), mix(pal(base + floor(t)), pal(base + min(floor(t) + 1.0, 31.0)), fract(t)), uSmooth);
  if (vRamp > 7.5) c = vec3(1.0);
  c = mix(c, vec3(0.07), uDim * (1.0 - vGlow));
  c += vGlow * vec3(0.30, 0.17, 0.02) * (0.6 + 0.4 * d);
  gl_FragColor = vec4(c, 1.0);
  #include <colorspace_fragment>
}`;

export function paletteTexture(palette: Uint8Array): THREE.DataTexture {
  const data = new Uint8Array(256 * 4);
  for (let i = 0; i < 256; i++) { data[i * 4] = palette[i * 3]; data[i * 4 + 1] = palette[i * 3 + 1]; data[i * 4 + 2] = palette[i * 3 + 2]; data[i * 4 + 3] = 255; }
  const tex = new THREE.DataTexture(data, 256, 1, THREE.RGBAFormat);
  tex.colorSpace = THREE.SRGBColorSpace;
  tex.magFilter = tex.minFilter = THREE.NearestFilter;
  tex.needsUpdate = true;
  return tex;
}

export class Rig {
  readonly group = new THREE.Group();
  readonly mesh: THREE.InstancedMesh;
  readonly material: THREE.ShaderMaterial;
  readonly bones: THREE.LineSegments;
  readonly joints: THREE.Points;
  private tris?: THREE.Mesh;
  private ids: number[];
  private glow: THREE.InstancedBufferAttribute;
  private ramp: THREE.InstancedBufferAttribute;
  private bias: THREE.InstancedBufferAttribute;
  private m4 = new THREE.Matrix4();
  readonly box = new THREE.Box3();

  constructor(readonly actor: Actor, private palette: Uint8Array, palTex: THREE.Texture) {
    this.ids = actor.order;
    const n = this.ids.length;
    this.material = new THREE.ShaderMaterial({
      vertexShader: VERT, fragmentShader: FRAG,
      uniforms: { uPal: { value: palTex }, uSmooth: { value: 0 }, uLight: { value: LIGHT }, uDim: { value: 0 } },
    });
    const geo = SPHERE.clone();
    this.ramp = new THREE.InstancedBufferAttribute(new Float32Array(n), 1);
    this.bias = new THREE.InstancedBufferAttribute(new Float32Array(n), 1);
    this.glow = new THREE.InstancedBufferAttribute(new Float32Array(n), 1);
    geo.setAttribute('aRamp', this.ramp); geo.setAttribute('aBias', this.bias); geo.setAttribute('aGlow', this.glow);
    this.mesh = new THREE.InstancedMesh(geo, this.material, Math.max(1, n));
    this.mesh.count = n;
    this.mesh.frustumCulled = false;
    this.group.add(this.mesh);

    const lineGeo = new THREE.BufferGeometry();
    lineGeo.setAttribute('position', new THREE.BufferAttribute(new Float32Array(n * 6), 3));
    this.bones = new THREE.LineSegments(lineGeo, new THREE.LineBasicMaterial({ color: 0x7fc0b0, depthTest: false, transparent: true, opacity: 0.95 }));
    this.bones.renderOrder = 10; this.bones.frustumCulled = false; this.bones.visible = false;
    const ptGeo = new THREE.BufferGeometry();
    ptGeo.setAttribute('position', new THREE.BufferAttribute(new Float32Array(n * 3), 3));
    this.joints = new THREE.Points(ptGeo, new THREE.PointsMaterial({ color: 0xffffff, size: 5, sizeAttenuation: false, depthTest: false, transparent: true }));
    this.joints.renderOrder = 11; this.joints.frustumCulled = false; this.joints.visible = false;
    this.group.add(this.bones, this.joints);

    if (actor.tris.length) {
      const g = new THREE.BufferGeometry();
      g.setAttribute('position', new THREE.BufferAttribute(new Float32Array(actor.tris.length * 9), 3));
      g.setAttribute('color', new THREE.BufferAttribute(new Float32Array(actor.tris.length * 9), 3));
      this.tris = new THREE.Mesh(g, new THREE.MeshBasicMaterial({ vertexColors: true, side: THREE.DoubleSide }));
      this.tris.frustumCulled = false;
      this.group.add(this.tris);
    }
  }

  set smooth(v: boolean) { this.material.uniforms.uSmooth.value = v ? 1 : 0; }
  set skeleton(v: boolean) { this.bones.visible = this.joints.visible = v; this.material.uniforms.uDim.value = v ? 0.55 : 0; }

  highlight(partId: number | null) {
    const a = this.glow.array as Float32Array;
    for (let i = 0; i < this.ids.length; i++) a[i] = this.ids[i] === partId ? 1 : 0;
    this.glow.needsUpdate = true;
  }

  /** Push a solved pose to the GPU. Game space is y-down / z-forward; we flip y and z (a 180° turn about x). */
  update(pose: Pose, solved: Map<number, Solved>) {
    const m = this.m4, e = m.elements;
    const bones = this.bones.geometry.getAttribute('position') as THREE.BufferAttribute;
    const joints = this.joints.geometry.getAttribute('position') as THREE.BufferAttribute;
    const ramp = this.ramp.array as Float32Array, bias = this.bias.array as Float32Array;
    this.box.makeEmpty();
    for (let i = 0; i < this.ids.length; i++) {
      const id = this.ids[i], s = solved.get(id)!;
      const R = s.R, sx = Math.max(0.6, s.radii[0]), sy = Math.max(0.6, s.radii[1]), sz = Math.max(0.6, s.radii[2]);
      e[0] = R[0] * sx; e[4] = R[1] * sy; e[8] = R[2] * sz; e[12] = s.C[0];
      e[1] = -R[3] * sx; e[5] = -R[4] * sy; e[9] = -R[5] * sz; e[13] = -s.C[1];
      e[2] = -R[6] * sx; e[6] = -R[7] * sy; e[10] = -R[8] * sz; e[14] = -s.C[2];
      e[3] = 0; e[7] = 0; e[11] = 0; e[15] = 1;
      this.mesh.setMatrixAt(i, m);
      const [r, b] = COLOUR_RAMP[s.colour & 15];
      ramp[i] = r; bias[i] = b;
      const rad = Math.max(sx, sy, sz);
      this.box.expandByPoint(new THREE.Vector3(s.C[0] - rad, -s.C[1] - rad, -s.C[2] - rad));
      this.box.expandByPoint(new THREE.Vector3(s.C[0] + rad, -s.C[1] + rad, -s.C[2] + rad));
      joints.setXYZ(i, s.T[0], -s.T[1], -s.T[2]);
      const parent = solved.get(this.actor.parts.get(id)!.parent) ?? s;
      bones.setXYZ(i * 2, parent.T[0], -parent.T[1], -parent.T[2]);
      bones.setXYZ(i * 2 + 1, s.T[0], -s.T[1], -s.T[2]);
    }
    this.mesh.instanceMatrix.needsUpdate = true;
    this.ramp.needsUpdate = this.bias.needsUpdate = true;
    bones.needsUpdate = joints.needsUpdate = true;

    if (this.tris) {
      const pos = this.tris.geometry.getAttribute('position') as THREE.BufferAttribute;
      const col = this.tris.geometry.getAttribute('color') as THREE.BufferAttribute;
      const c = new THREE.Color();
      this.actor.tris.forEach((t, i) => {
        const p = t.points.map(id => pointWorld(this.actor, pose, solved, id));
        if (p.some(x => !x)) { for (let k = 0; k < 3; k++) pos.setXYZ(i * 3 + k, 0, 0, 0); return; }
        const v = p.map(x => new THREE.Vector3(x![0], -x![1], -x![2]));
        const nrm = new THREE.Vector3().subVectors(v[1], v[0]).cross(new THREE.Vector3().subVectors(v[2], v[0])).normalize();
        const light = 0.35 + 0.65 * Math.abs(nrm.dot(LIGHT));
        const idx = shadeIndex(t.front & 15, Math.round(light * 127));
        c.setRGB(this.palette[idx * 3] / 255, this.palette[idx * 3 + 1] / 255, this.palette[idx * 3 + 2] / 255, THREE.SRGBColorSpace);
        for (let k = 0; k < 3; k++) { pos.setXYZ(i * 3 + k, v[k].x, v[k].y, v[k].z); col.setXYZ(i * 3 + k, c.r, c.g, c.b); }
      });
      pos.needsUpdate = col.needsUpdate = true;
    }
  }

  /** Part under a ray, or null. */
  pick(raycaster: THREE.Raycaster): number | null {
    const hit = raycaster.intersectObject(this.mesh, false)[0];
    return hit && hit.instanceId !== undefined ? this.ids[hit.instanceId] : null;
  }

  dispose() {
    this.mesh.geometry.dispose(); this.material.dispose();
    this.bones.geometry.dispose(); (this.bones.material as THREE.Material).dispose();
    this.joints.geometry.dispose(); (this.joints.material as THREE.Material).dispose();
    if (this.tris) { this.tris.geometry.dispose(); (this.tris.material as THREE.Material).dispose(); }
    this.mesh.dispose();
  }
}
