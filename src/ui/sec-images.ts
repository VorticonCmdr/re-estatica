import { decodeMhwanh, decodeView, depthToImageData, indexedToImageData, type View } from '../lib/images.ts';
import { button, canvasToBlob, download, fmtBytes, h, hex, kv, mono, panel, segmented, swatch, persisted, put } from './dom.ts';
import { PixelStage, paintThumb } from './pixelstage.ts';
import type { Ctx, Item, Section } from './types.ts';

function zoomDock(stage: PixelStage, extra: (HTMLElement | null)[], name: () => string) {
  const lbl = h('span', { class: 'lbl' }, '100%');
  stage.onZoom = s => { lbl.textContent = `${Math.round(s * 100)}%`; };
  stage.onZoom(stage.scale);
  return h('div', { class: 'dock' }, ...extra.filter(Boolean) as HTMLElement[], extra.some(Boolean) ? h('span', { class: 'sep' }) : null,
    button(null, 'fit', () => stage.fit(), { title: 'Fit to window (F)' }), lbl,
    button('1:1', null, () => stage.actual(), { title: 'Actual pixels (0)' }),
    h('span', { class: 'sep' }),
    button('PNG', 'download', async () => download(await canvasToBlob(stage.canvas), name()), { title: 'Download as PNG' }));
}

function paletteStrip(palette: Uint8Array, used?: Set<number>) {
  const c = h('canvas', { width: 256, height: 16, style: 'width:100%;height:auto;image-rendering:pixelated;border-radius:6px;display:block' });
  const g = c.getContext('2d')!;
  for (let i = 0; i < 256; i++) {
    g.fillStyle = `rgb(${palette[i * 3]},${palette[i * 3 + 1]},${palette[i * 3 + 2]})`;
    g.globalAlpha = !used || used.has(i) ? 1 : 0.18;
    g.fillRect((i % 32) * 8, Math.floor(i / 32) * 2, 8, 2);
  }
  return c;
}

// ───────────────────────────── still images ─────────────────────────────
export const imagesSection: Section = {
  id: 'images', label: 'Images', icon: 'image',
  blurb: 'Title cards and end screens — 8-bit “mhwanh” stills with their own palettes.',
  items(ctx) {
    return ctx.game.imagePaths().map(path => {
      const img = decodeMhwanh(ctx.game.iso.file(path));
      return {
        id: path, title: path.split('/').pop()!, subtitle: `${img.width} × ${img.height}`, group: path.includes('/') ? path.split('/')[0] : 'Disc root',
        thumb: c => paintThumb(c, indexedToImageData(img.pixels, img.palette, img.width, img.height)),
      } satisfies Item;
    });
  },
  render(ctx, item, stageEl, insp) {
    if (!item) return;
    const bytes = ctx.game.iso.file(item.id);
    const img = decodeMhwanh(bytes);
    const stage = new PixelStage(stageEl, img.width, img.height);
    stage.g.putImageData(indexedToImageData(img.pixels, img.palette, img.width, img.height), 0, 0);
    const hud = h('div', { class: 'hud' });
    stageEl.appendChild(hud);
    stage.onHover = (x, y, inside) => {
      hud.replaceChildren();
      if (!inside) return;
      const i = img.pixels[y * img.width + x];
      const rgb: [number, number, number] = [img.palette[i * 3], img.palette[i * 3 + 1], img.palette[i * 3 + 2]];
      hud.append(h('span', { class: 'chip' }, `${x}, ${y}`), h('span', { class: 'chip' }, swatch(rgb), `index ${i} · rgb(${rgb.join(', ')})`));
    };
    stageEl.appendChild(zoomDock(stage, [], () => item.title.replace(/\.raw$/i, '') + '.png'));
    const used = new Set<number>(img.pixels);
    put(insp, 
      panel('Image', kv([['File', mono(item.id)], ['Size', `${img.width} × ${img.height} px`], ['Format', 'mhwanh · 8-bit indexed'], ['Bytes', fmtBytes(bytes.length)], ['Colours used', `${used.size} / 256`]])),
      panel('Palette', paletteStrip(img.palette, used), h('p', { class: 'note' }, 'Dimmed entries are not referenced by this picture.')),
      panel('Layout', kv([['Header', mono('32 bytes')], ['Palette', mono('768 bytes @ 0x20')], ['Pixels', mono(`${img.width * img.height} bytes @ 0x320`)]])));
    ctx.onKey(e => { if (e.key === 'f') { stage.fit(); return true; } if (e.key === '0') { stage.actual(); return true; } return false; });
    return () => stage.dispose();
  },
};

// ───────────────────────────── pre-rendered views ─────────────────────────────
const viewCache = new Map<string, View>();
export function getView(ctx: Ctx, path: string): View {
  let v = viewCache.get(path);
  if (!v) {
    v = decodeView(ctx.game.iso.file(path));
    if (viewCache.size > 48) viewCache.delete(viewCache.keys().next().value!);
    viewCache.set(path, v);
  }
  return v;
}
export const viewNumber = (path: string) => parseInt(path.split('/').pop()!, 10);
export const viewPath = (n: number) => `VIEWS/${String(n).padStart(4, '0')}.RAW`;

type Mode = 'colour' | 'depth' | 'split';
const modePref = persisted<Mode>('view.mode', 'colour');

export const viewsSection: Section = {
  id: 'views', label: 'Views', icon: 'view',
  blurb: 'Pre-rendered 320×200 backdrops, each stored with a 16-bit depth buffer.',
  items(ctx) {
    return ctx.game.viewPaths().map(path => {
      const n = viewNumber(path);
      return {
        id: String(n), title: `View ${String(n).padStart(3, '0')}`, subtitle: fmtBytes(ctx.game.iso.entry(path)!.size), keywords: path,
        thumb: c => { const v = getView(ctx, path); paintThumb(c, indexedToImageData(v.colour, ctx.game.palette, 320, 200)); },
      } satisfies Item;
    });
  },
  render(ctx, item, stageEl, insp) {
    if (!item) return;
    const path = viewPath(Number(item.id));
    const v = getView(ctx, path);
    const colour = indexedToImageData(v.colour, ctx.game.palette, 320, 200);
    const depth = depthToImageData(v.depth, 320, 200, 'heat');
    const stage = new PixelStage(stageEl, 320, 200);
    let mode: Mode = modePref.get();
    let split = 160;
    const paint = () => {
      if (mode === 'colour') stage.g.putImageData(colour, 0, 0);
      else if (mode === 'depth') stage.g.putImageData(depth, 0, 0);
      else {
        stage.g.putImageData(colour, 0, 0);
        stage.g.putImageData(depth, 0, 0, split, 0, 320 - split, 200);
        stage.g.fillStyle = 'rgba(255,255,255,.9)'; stage.g.fillRect(split, 0, 1, 200);
      }
    };
    paint();
    const hud = h('div', { class: 'hud' });
    stageEl.appendChild(hud);
    stage.onHover = (x, y, inside) => {
      hud.replaceChildren();
      if (!inside) return;
      if (mode === 'split') { split = Math.max(1, Math.min(319, x)); paint(); }
      const i = v.colour[y * 320 + x], z = v.depth[y * 320 + x];
      const p = ctx.game.palette;
      hud.append(h('span', { class: 'chip' }, `${x}, ${y}`), h('span', { class: 'chip' }, swatch([p[i * 3], p[i * 3 + 1], p[i * 3 + 2]]), `index ${i}`), h('span', { class: 'chip' }, `depth ${z}`));
    };
    const seg = segmented<Mode>([{ value: 'colour', label: 'Colour', title: 'Colour (1)' }, { value: 'depth', label: 'Depth', title: 'Depth buffer (2)' }, { value: 'split', label: 'Split', title: 'Wipe between both (3)' }], mode,
      m => { mode = m; modePref.set(m); paint(); });
    stageEl.appendChild(zoomDock(stage, [seg], () => `view-${item.id}${mode === 'colour' ? '' : '-' + mode}.png`));

    let zmin = 65535, zmax = 0;
    for (const z of v.depth) { if (z && z < zmin) zmin = z; if (z > zmax) zmax = z; }
    const n = Number(item.id);
    const cam = ctx.game.main.world?.cameras[n];
    const deg = (a: number) => ((a / 65536) * 360).toFixed(1) + '°';
    put(insp, 
      panel('View', kv([['File', mono(path)], ['Size', '320 × 200 px'], ['Palette', 'global (TITLE_S.RAW)'], ['Depth range', mono(`${zmin} … ${zmax}`)]])),
      cam ? panel(`Camera ${n}`, kv([['Position', mono(`${cam.x}, ${cam.y}, ${cam.z}`)], ['Pitch', mono(deg(cam.ax))], ['Yaw', mono(deg(cam.ay))], ['Roll', mono(deg(cam.az))], ['Focal', mono(cam.f)]]),
        h('div', { style: 'margin-top:10px' }, button('Locate on world map', 'world', () => ctx.go('world', String(n)))),
        h('p', { class: 'note' }, 'Camera table entry with the same number, from CODE/ECSTATIC.FAN.')) : null,
      panel('Compression', kv([
        ['Colour plane', `${fmtBytes(v.colourBytes)} → 64 KB`], ['Depth plane', `${fmtBytes(v.depthBytes)} → 128 KB`],
        ['Trailer', fmtBytes(v.tailBytes)], ['Ratio', `${((v.colourBytes + v.depthBytes) / 192000 * 100).toFixed(0)} %`], ['Header', mono(hex(v.colourBytes, 8))]]),
        h('p', { class: 'note' }, 'Both planes use a run-length scheme with 4-bit delta runs; depth words are stored shifted right by two.')));
    ctx.onKey(e => {
      if (e.key === 'f') { stage.fit(); return true; }
      if (e.key === '0') { stage.actual(); return true; }
      const m = ({ '1': 'colour', '2': 'depth', '3': 'split' } as Record<string, Mode>)[e.key];
      if (m) { seg.set(m); return true; }
      return false;
    });
    return () => stage.dispose();
  },
};
