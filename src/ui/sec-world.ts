import { indexedToImageData } from '../lib/images.ts';
import { button, h, kv, mono, panel, put, segmented, persisted } from './dom.ts';
import { PixelStage, paintThumb } from './pixelstage.ts';
import { getView, viewPath } from './sec-images.ts';
import type { Ctx, Item, Section } from './types.ts';

const N = 128, S = 8;                      // sectors per side, pixels per sector
interface World { height: Uint8Array; kind: Uint8Array; layers: Uint8Array; top: Uint8Array; cams: Map<number, number[]>; all: number[][]; }
let world: World | undefined;

/** The map is a 128×128 grid of sectors (512 world units each); every sector owns a short run of 10-byte records. */
function getWorld(ctx: Ctx): World {
  if (world) return world;
  const w = ctx.game.main.world!;
  const height = new Uint8Array(N * N), kind = new Uint8Array(N * N), layers = new Uint8Array(N * N), top = new Uint8Array(N * N);
  const cams = new Map<number, number[]>();
  const all: number[][] = [];
  for (let i = 0; i < N * N; i++) {
    const start = w.sectorMap[i];
    const next = i + 1 < N * N ? w.sectorMap[i + 1] : w.sectionCount;
    const count = Math.max(1, Math.min(9, next - start));
    height[i] = w.sections[start * 10]; kind[i] = w.sections[start * 10 + 4]; layers[i] = count;
    const here: number[] = [];
    for (let k = 0; k < count; k++) {
      const c = w.sections[(start + k) * 10 + 2];
      if (c > 0 && !here.includes(c)) { here.push(c); const l = cams.get(c) ?? []; l.push(i); cams.set(c, l); }
    }
    top[i] = here[0] ?? 0;
    all.push(here);
  }
  return (world = { height, kind, layers, top, cams, all });
}
const sectorOf = (v: number) => (v + 32768) / 512;
type Mode = 'relief' | 'cameras' | 'terrain';
const modePref = persisted<Mode>('world.mode', 'cameras');

function paintMap(g: CanvasRenderingContext2D, ctx: Ctx, w: World, mode: Mode, selected: number, hover: number) {
  const img = g.createImageData(N * S, N * S);
  const px = new Uint32Array(img.data.buffer);
  const H = (x: number, y: number) => w.height[Math.max(0, Math.min(N - 1, y)) * N + Math.max(0, Math.min(N - 1, x))];
  for (let y = 0; y < N; y++) for (let x = 0; x < N; x++) {
    const i = y * N + x, hgt = w.height[i];
    const shade = Math.max(0.35, Math.min(1.45, 1 + ((H(x - 1, y) - H(x + 1, y)) + (H(x, y - 1) - H(x, y + 1))) / 90));
    let r: number, gg: number, b: number;
    const t = hgt / 255;
    if (mode === 'terrain') { const hue = (w.kind[i] * 47) % 360; [r, gg, b] = hsl(hue, w.kind[i] === 3 ? 0.08 : 0.5, 0.22 + 0.3 * t); }
    else { r = 38 + 120 * t; gg = 52 + 96 * t; b = 40 + 70 * t; }
    const cam = w.top[i];
    if (mode === 'cameras' && cam) { const [cr, cg, cb] = hsl((cam * 47) % 360, 0.55, 0.52); r = r * 0.45 + cr * 0.55; gg = gg * 0.45 + cg * 0.55; b = b * 0.45 + cb * 0.55; }
    const inSel = selected > 0 && w.all[i].includes(selected), inHover = hover > 0 && hover !== selected && w.all[i].includes(hover);
    r *= shade; gg *= shade; b *= shade;
    if (inSel) { r = r * 0.25 + 240 * 0.75; gg = gg * 0.25 + 194 * 0.75; b = b * 0.25 + 127 * 0.75; }
    else if (inHover) { r = r * 0.55 + 255 * 0.45; gg = gg * 0.55 + 255 * 0.45; b = b * 0.55 + 255 * 0.45; }
    else if (selected > 0 && mode !== 'relief') { r *= 0.72; gg *= 0.72; b *= 0.72; }
    const c = 0xff000000 | (Math.min(255, b) << 16) | (Math.min(255, gg) << 8) | Math.min(255, r);
    for (let dy = 0; dy < S; dy++) px.fill(c, (y * S + dy) * N * S + x * S, (y * S + dy) * N * S + x * S + S);
  }
  g.putImageData(img, 0, 0);
  const cams = ctx.game.main.world!.cameras;
  for (const id of w.cams.keys()) {
    const c = cams[id]; if (!c) continue;
    const x = sectorOf(c.x) * S, y = sectorOf(c.z) * S;
    g.fillStyle = id === selected ? '#fff' : 'rgba(255,255,255,0.55)';
    g.fillRect(x - 1.5, y - 1.5, 3, 3);
  }
  const c = cams[selected];
  if (c) {
    const x = sectorOf(c.x) * S, y = sectorOf(c.z) * S, yaw = (c.ay / 65536) * Math.PI * 2, fov = Math.atan(160 / Math.max(64, c.f)) * 1.4;
    g.fillStyle = 'rgba(255,255,255,0.16)'; g.strokeStyle = '#fff'; g.lineWidth = 1.5;
    g.beginPath(); g.moveTo(x, y);
    const dir = Math.atan2(Math.cos(yaw), -Math.sin(yaw));   // forward = (−sin yaw, cos yaw) in the x/z plane
    g.arc(x, y, 90, dir - fov, dir + fov); g.closePath(); g.fill(); g.stroke();
    g.fillStyle = '#e3a34f'; g.beginPath(); g.arc(x, y, 5, 0, Math.PI * 2); g.fill(); g.stroke();
  }
}
function hsl(hd: number, s: number, l: number): [number, number, number] {
  const a = s * Math.min(l, 1 - l);
  const f = (n: number) => { const k = (n + hd / 30) % 12; return 255 * (l - a * Math.max(-1, Math.min(k - 3, 9 - k, 1))); };
  return [f(0), f(8), f(4)];
}

export const worldSection: Section = {
  id: 'world', label: 'World map', icon: 'world',
  blurb: 'The 128×128 sector grid: terrain heights and which fixed camera watches each patch of ground.',
  count: ctx => getWorld(ctx).cams.size,
  items(ctx) {
    const w = getWorld(ctx);
    return [...w.cams.keys()].sort((a, b) => a - b).map(id => {
      const path = viewPath(id), has = ctx.game.iso.has(path);
      return { id: String(id), title: `Camera ${String(id).padStart(3, '0')}`, subtitle: `${w.cams.get(id)!.length} sectors${has ? '' : ' · no backdrop on disc'}`,
        thumb: has ? (c: HTMLCanvasElement) => paintThumb(c, indexedToImageData(getView(ctx, path).colour, ctx.game.palette, 320, 200)) : undefined } satisfies Item;
    });
  },
  render(ctx, item, stageEl, insp) {
    if (!item) return;
    const w = getWorld(ctx), id = Number(item.id);
    const stage = new PixelStage(stageEl, N * S, N * S);
    let mode = modePref.get(), hover = 0;
    const repaint = () => paintMap(stage.g, ctx, w, mode, id, hover);
    repaint();
    const hud = h('div', { class: 'hud' });
    stageEl.appendChild(hud);
    let lastSector = -1;
    stage.onHover = (x, y, inside) => {
      const sx = Math.floor(x / S), sy = Math.floor(y / S), i = inside ? sy * N + sx : -1;
      if (i === lastSector) return;
      lastSector = i;
      hud.replaceChildren();
      const hv = i >= 0 ? w.top[i] : 0;
      if (hv !== hover) { hover = hv; repaint(); }
      stage.el.style.cursor = hv ? 'pointer' : '';
      if (i < 0) return;
      hud.append(h('span', { class: 'chip' }, `sector ${sx}, ${sy}`), h('span', { class: 'chip' }, `x ${sx * 512 - 32768} · z ${sy * 512 - 32768}`), h('span', { class: 'chip' }, `height ${w.height[i]}`),
        w.all[i].length ? h('span', { class: 'chip' }, `camera ${w.all[i].join(', ')}`) : null as never);
    };
    let downAt: [number, number] | null = null;
    stage.el.addEventListener('pointerdown', e => { downAt = [e.clientX, e.clientY]; });
    stage.el.addEventListener('pointerup', e => { if (downAt && Math.hypot(e.clientX - downAt[0], e.clientY - downAt[1]) < 4 && hover && hover !== id) ctx.go('world', String(hover)); });
    const seg = segmented<Mode>([{ value: 'cameras', label: 'Cameras', title: 'Colour by camera (1)' }, { value: 'relief', label: 'Relief', title: 'Terrain height only (2)' }, { value: 'terrain', label: 'Type', title: 'Sector type byte (3)' }], mode,
      m => { mode = m; modePref.set(m); repaint(); });
    const lbl = h('span', { class: 'lbl' });
    stage.onZoom = s => { lbl.textContent = `${Math.round(s * 100)}%`; };
    stage.onZoom(stage.scale);
    stageEl.appendChild(h('div', { class: 'dock' }, seg, h('span', { class: 'sep' }), button(null, 'fit', () => stage.fit(), { title: 'Fit (F)' }), lbl));

    const cam = ctx.game.main.world!.cameras[id];
    const path = viewPath(id), has = ctx.game.iso.has(path);
    const preview = h('canvas', { width: 320, height: 200, style: 'width:100%;border-radius:8px;image-rendering:pixelated;display:block;cursor:pointer;box-shadow:0 0 0 1px var(--line)', title: 'Open this view', onclick: () => ctx.go('views', String(id)) });
    if (has) preview.getContext('2d')!.putImageData(indexedToImageData(getView(ctx, path).colour, ctx.game.palette, 320, 200), 0, 0);
    const deg = (a: number) => ((a / 65536) * 360).toFixed(1) + '°';
    const sectors = w.cams.get(id) ?? [];
    let lo = 255, hi = 0; for (const i of sectors) { lo = Math.min(lo, w.height[i]); hi = Math.max(hi, w.height[i]); }
    put(insp,
      has ? panel('What this camera sees', preview, h('div', { style: 'margin-top:10px' }, button('Open view', 'view', () => ctx.go('views', String(id))))) : panel('What this camera sees', h('p', { class: 'note' }, 'No backdrop with this number exists on the disc.')),
      cam ? panel(`Camera ${id}`, kv([['Position', mono(`${cam.x}, ${cam.y}, ${cam.z}`)], ['Sector', mono(`${sectorOf(cam.x).toFixed(1)}, ${sectorOf(cam.z).toFixed(1)}`)], ['Pitch · yaw · roll', mono(`${deg(cam.ax)} ${deg(cam.ay)} ${deg(cam.az)}`)], ['Focal', mono(cam.f)]])) : null,
      panel('Coverage', kv([['Sectors', mono(sectors.length)], ['Ground height', sectors.length ? mono(`${lo} … ${hi}`) : '—'], ['Area', `${(sectors.length * 512 * 512 / 1e6).toFixed(1)} M units²`]]),
        h('p', { class: 'note' }, 'When the hero stands on a highlighted sector the game cuts to this camera. Click any coloured patch to jump to its camera.')),
      panel('Grid', kv([['Sectors', '128 × 128'], ['Sector size', '512 units'], ['Records', mono(ctx.game.main.world!.sectionCount.toLocaleString())], ['Cameras', mono(w.cams.size)], ['Named areas', mono(ctx.game.main.world!.mapAreas.length)]])));
    ctx.onKey(e => {
      if (e.key === 'f') { stage.fit(); return true; }
      const m = ({ '1': 'cameras', '2': 'relief', '3': 'terrain' } as Record<string, Mode>)[e.key];
      if (m) { seg.set(m); return true; }
      return false;
    });
    return () => stage.dispose();
  },
};
