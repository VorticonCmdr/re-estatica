import { decodeDos } from '../lib/game.ts';
import { button, download, fmtBytes, h, hex, kv, mono, panel, segmented, put } from './dom.ts';
import type { Item, Section } from './types.ts';

const KIND: [RegExp, string][] = [
  [/^VIEWS\//, 'Backdrop view (RLE colour + depth)'], [/\.RAW$/, '“mhwanh” palettised image'], [/\.FAN$/, 'FANT container (names, scripts, world)'],
  [/^FILES\//, 'FANT chunk archive'], [/^OFF/, 'Archive offset table (3525 × u32 BE)'], [/\.EXE$/, 'DOS executable'], [/\.BAT$/, 'DOS batch file'],
  [/\.TXT$/, 'Subtitle translation table'], [/\.INI$/, 'Configuration text'], [/^MUSIC\/.*\.BIN$/, 'Sound Images driver / sample bank'],
  [/\.8$/, '8-bit PCM sample'], [/SHADEMAP/, 'Ellipsoid shading map (128×128×3)'], [/CONFIG/, 'Install configuration'],
];
const isText = (p: string) => /\.(TXT|BAT|INI)$/i.test(p);

function hexView(bytes: Uint8Array): HTMLElement {
  const ROW = 20, rows = Math.ceil(bytes.length / 16);
  const inner = h('div', { class: 'inner', style: `height:${rows * ROW + 40}px` });
  const view = h('div', { class: 'hexview' }, inner);
  const esc = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;');
  const paint = () => {
    const first = Math.max(0, Math.floor(view.scrollTop / ROW) - 10), last = Math.min(rows, first + Math.ceil(view.clientHeight / ROW) + 20);
    let html = '';
    for (let r = first; r < last; r++) {
      const o = r * 16;
      let hx = '', as = '';
      for (let i = 0; i < 16; i++) {
        if (o + i < bytes.length) {
          const b = bytes[o + i];
          const s = b.toString(16).padStart(2, '0');
          hx += (b === 0 ? `<span class="z">${s}</span>` : s) + (i === 7 ? '  ' : ' ');
          as += b >= 32 && b < 127 ? esc(String.fromCharCode(b)) : '·';
        } else hx += '   ' + (i === 7 ? ' ' : '');
      }
      html += `<div class="hexrow" style="top:${r * ROW + 16}px"><span class="o">${o.toString(16).padStart(8, '0')}</span>   ${hx}  <span class="a">${as}</span></div>`;
    }
    inner.innerHTML = html;
  };
  view.addEventListener('scroll', () => requestAnimationFrame(paint), { passive: true });
  new ResizeObserver(paint).observe(view);
  return view;
}

export const filesSection: Section = {
  id: 'files', label: 'Disc files', icon: 'files',
  blurb: 'The raw ISO-9660 directory, with a hex viewer for every file.',
  items(ctx) {
    return ctx.game.iso.entries.filter(e => !e.dir).map(e => ({
      id: e.path, title: e.name, subtitle: e.path.includes('/') ? e.path.split('/')[0] + '/' : '', meta: fmtBytes(e.size), group: e.path.includes('/') ? e.path.split('/')[0] : 'Root',
    }) satisfies Item).sort((a, b) => (a.group === 'Root' ? '' : a.group!).localeCompare(b.group === 'Root' ? '' : b.group!) || a.title.localeCompare(b.title));
  },
  render(ctx, item, stageEl, insp) {
    if (!item) return;
    const e = ctx.game.iso.entry(item.id)!;
    const bytes = ctx.game.iso.file(item.id);
    const host = h('div', { style: 'position:absolute;inset:0' });
    stageEl.appendChild(host);
    const show = (mode: 'hex' | 'text') => {
      host.replaceChildren(mode === 'hex' ? hexView(bytes) : h('div', { class: 'doc' }, h('pre', { style: 'font:12.5px/1.6 var(--mono);white-space:pre-wrap;margin:0;color:var(--text-2)' }, decodeDos(bytes))));
    };
    const text = isText(item.id);
    show(text ? 'text' : 'hex');
    stageEl.appendChild(h('div', { class: 'dock' },
      text ? segmented([{ value: 'text', label: 'Text' }, { value: 'hex', label: 'Hex' }], 'text', show) : null,
      button('Download', 'download', () => download(new Blob([bytes as BlobPart]), e.name), { title: 'Save the original bytes' })));
    const kind = KIND.find(([re]) => re.test(item.id.toUpperCase()))?.[1] ?? 'Unknown';
    put(insp, panel('File', kv([['Path', mono(e.path)], ['Type', kind], ['Size', `${fmtBytes(e.size)} (${e.size.toLocaleString()} bytes)`], ['Sector', mono(e.offset / 2048)], ['Offset', mono(hex(e.offset, 8))]])));
  },
};
