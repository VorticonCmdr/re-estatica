import { COLOUR_RAMP, shadeIndex } from '../lib/actor.ts';
import { h, kv, mono, panel } from './dom.ts';
import type { Section } from './types.ts';

export const paletteSection: Section = {
  id: 'palette', label: 'Palette & shading', icon: 'palette',
  blurb: 'The global 256-colour VGA palette, the 16 ellipsoid colours and the shade map.',
  render(ctx, _item, stageEl) {
    const pal = ctx.game.palette;
    const rgb = (i: number) => `rgb(${pal[i * 3]},${pal[i * 3 + 1]},${pal[i * 3 + 2]})`;
    const info = h('div', { class: 'hud', style: 'position:sticky;top:0;left:0;margin-bottom:10px;min-height:24px' });
    const grid = h('div', { style: 'display:grid;grid-template-columns:repeat(32,1fr);gap:2px;max-width:900px' });
    for (let i = 0; i < 256; i++) {
      grid.appendChild(h('div', { style: `aspect-ratio:1;border-radius:3px;background:${rgb(i)}`, title: `#${i}`,
        onmouseenter: () => { info.replaceChildren(h('span', { class: 'chip' }, `index ${i}`), h('span', { class: 'chip' }, rgb(i)), h('span', { class: 'chip' }, `ramp ${i >> 5} · shade ${i & 31}`)); } }));
    }
    const ramps = h('div', { style: 'display:grid;gap:6px;max-width:900px' });
    COLOUR_RAMP.forEach(([ramp, bias], c) => {
      const cv = h('canvas', { width: 128, height: 1, style: 'width:100%;height:22px;image-rendering:pixelated;border-radius:5px;display:block' });
      const g = cv.getContext('2d')!;
      for (let l = 0; l < 128; l++) { g.fillStyle = rgb(shadeIndex(c, l)); g.fillRect(l, 0, 1, 1); }
      ramps.appendChild(h('div', { style: 'display:grid;grid-template-columns:150px 1fr;align-items:center;gap:12px' },
        h('span', { style: 'color:var(--text-2)' }, mono(`colour ${String(c).padStart(2, ' ')}`), h('span', { style: 'color:var(--text-3)' }, `  ramp ${ramp}${bias ? ' −' + bias : ''}`)), cv));
    });
    const doc = h('div', { class: 'doc' },
      h('h1', null, 'Palette & shading'), h('p', { class: 'sub' }, 'One palette for the whole game, loaded from TITLE_S.RAW.'),
      info, grid,
      h('h1', { style: 'margin-top:40px;font-size:22px' }, 'Ellipsoid colours'),
      h('p', { class: 'sub' }, 'Each body part picks one of 16 colours; lightness 0…127 then selects a shade from a 32-step palette ramp.'),
      ramps);
    if (ctx.game.iso.has('SHADEMAP.DAT')) {
      const sm = ctx.game.iso.file('SHADEMAP.DAT');
      const row = h('div', { style: 'display:flex;gap:18px;flex-wrap:wrap' });
      for (let ch = 0; ch < 3; ch++) {
        const cv = h('canvas', { width: 128, height: 128, style: 'width:256px;height:256px;image-rendering:pixelated;border-radius:10px;box-shadow:0 0 0 1px var(--line)' });
        const img = new ImageData(128, 128);
        for (let i = 0; i < 128 * 128; i++) { const v = sm[i * 3 + ch]; img.data[i * 4] = img.data[i * 4 + 1] = img.data[i * 4 + 2] = v; img.data[i * 4 + 3] = 255; }
        cv.getContext('2d')!.putImageData(img, 0, 0);
        row.appendChild(h('figure', { style: 'margin:0' }, cv, h('figcaption', { style: 'color:var(--text-3);margin-top:6px;font-size:11.5px' }, `byte ${ch}`)));
      }
      doc.append(h('h1', { style: 'margin-top:40px;font-size:22px' }, 'SHADEMAP.DAT'),
        h('p', { class: 'sub' }, '128 × 128 entries of three bytes — the lookup the renderer uses to light a sphere without any per-pixel maths.'), row,
        kv([]));
    }
    stageEl.appendChild(doc);
    void panel;
  },
};
