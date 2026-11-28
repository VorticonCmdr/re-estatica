import { h, kv, mono, panel, put } from './dom.ts';
import type { Ctx, Item, Section } from './types.ts';

interface Line { key: string; en?: string; de?: string; fr?: string; script?: number; }
let cache: Line[] | undefined;
function lines(ctx: Ctx): Line[] {
  if (cache) return cache;
  const g = ctx.game;
  const map = new Map<string, Line>();
  const get = (key: string) => { let l = map.get(key.toLowerCase()); if (!l) { l = { key }; map.set(key.toLowerCase(), l); } return l; };
  for (const c of g.main.codes) {
    const subs: string[] = [];
    // Source form is `Subtitle <row>` with the quoted text following, often on the next line.
    for (const m of c.lines.join('\n').matchAll(/Subtitle\s+(?:-?\d+\s+)?"([^"]*)"/g)) subs.push(m[1]);
    if (subs.length) { const l = get(g.name('code', c.nameIdx)); l.en = subs.join('\n'); l.script = c.nameIdx; }
  }
  for (const s of g.subtitles('GERMAN.TXT')) get(s.key).de = s.text;
  for (const s of g.subtitles('FRENCH.TXT')) get(s.key).fr = s.text;
  cache = [...map.values()].filter(l => l.en || l.de || l.fr).sort((a, b) => a.key.localeCompare(b.key, undefined, { numeric: true }));
  return cache;
}

export const textsSection: Section = {
  id: 'texts', label: 'Subtitles', icon: 'text',
  blurb: 'Every spoken line: English lives in the scripts, German and French in translation tables.',
  items(ctx) {
    return lines(ctx).map(l => ({ id: l.key, title: l.key, subtitle: (l.en ?? l.de ?? l.fr ?? '').replace(/\n/g, ' '), keywords: [l.en, l.de, l.fr].join(' '), meta: [l.en && 'EN', l.de && 'DE', l.fr && 'FR'].filter(Boolean).join(' ') }) satisfies Item);
  },
  render(ctx, item, stageEl, insp) {
    if (!item) return;
    const l = lines(ctx).find(x => x.key === item.id)!;
    const q = (text: string | undefined, lang: string) => text ? h('div', { class: 'quote' }, h('blockquote', null, text), h('cite', null, lang)) : null;
    stageEl.appendChild(h('div', { class: 'doc' }, h('h1', null, l.key), h('p', { class: 'sub' }, 'Subtitle line'), h('div', { style: 'max-width:760px;margin-top:28px' },
      q(l.en, 'English'), q(l.de, 'Deutsch'), q(l.fr, 'Français'))));
    put(insp, panel('Line', kv([
      ['Key', mono(l.key)],
      ['Script', l.script !== undefined ? h('a', { class: 'chip', href: ctx.href('scripts', String(l.script)) }, ctx.game.name('code', l.script)) : '—'],
      ['Languages', [l.en && 'English', l.de && 'German', l.fr && 'French'].filter(Boolean).join(', ')]]),
      h('p', { class: 'note' }, 'Translations are matched to scripts by name at run time (GERMAN.TXT / FRENCH.TXT).')));
  },
};
