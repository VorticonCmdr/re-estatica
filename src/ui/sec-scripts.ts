import type { Game } from '../lib/game.ts';
import { h, hex, kv, mono, panel, put } from './dom.ts';
import type { Ctx, Item, Section } from './types.ts';

const KEYWORDS = new Set(['IF', 'ELSE', 'ELSEIF', 'ENDIF', 'NOT', 'AND', 'OR']);
const SCENE_FN = /Scene|Started|Finished|Playing|Flag/;
const ACTOR_FN = /Actor|Hidden|Visible|Dead|HitP|Hit$|GetHit|ForceAction|InRightHand|InLeftHand|PartIs/;

interface Names { scene: Map<string, number>; actor: Map<string, number>; code: Map<string, number>; rep: Map<string, number>; }
let names: Names | undefined;
function nameMaps(g: Game): Names {
  if (!names) {
    const mk = (kind: 'scene' | 'actor' | 'code' | 'rep') => new Map(g.names(kind).map((n, i) => [n.toLowerCase(), i] as [string, number]));
    names = { scene: mk('scene'), actor: mk('actor'), code: mk('code'), rep: mk('rep') };
  }
  return names;
}

export interface Ref { section: string; id: string; label: string; }

/** Resolve a quoted name in a script to the asset it most likely refers to. */
export function resolveRef(ctx: Ctx, fn: string, text: string, argIndex: number): Ref | undefined {
  const n = nameMaps(ctx.game), key = text.toLowerCase();
  const has = (sec: 'scenes' | 'actors' | 'scripts', map: Map<string, number>, chunk?: 'scene' | 'actor') => {
    const i = map.get(key);
    if (i === undefined) return undefined;
    if (chunk && ctx.game.chunkOffset(chunk, i) < 0) return undefined;
    return { section: sec, id: String(i), label: text } as Ref;
  };
  if (fn === 'Subtitle' || fn === 'PutGraphic' || fn === 'ClearGraphic') return undefined;
  if (fn.includes('Code')) return has('scripts', n.code);
  if (fn === 'MakeRep' || fn === 'RepIs') return argIndex === 0 ? has('actors', n.actor, 'actor') : undefined;
  if (ACTOR_FN.test(fn)) return has('actors', n.actor, 'actor') ?? has('scenes', n.scene, 'scene');
  if (SCENE_FN.test(fn)) return has('scenes', n.scene, 'scene') ?? has('actors', n.actor, 'actor');
  return has('scenes', n.scene, 'scene') ?? has('actors', n.actor, 'actor') ?? has('scripts', n.code);
}

export function highlight(ctx: Ctx, lines: string[], refs?: Map<string, Ref>): HTMLElement {
  const code = h('div', { class: 'code' });
  let fn = '', arg = 0;
  for (const line of lines) {
    const ln = h('span', { class: 'ln' });
    const re = /("[^"]*"?)|(-?\b\d+\b)|([A-Za-z_][A-Za-z_0-9]*)|(\s+)|(.)/g;
    let m: RegExpExecArray | null;
    while ((m = re.exec(line))) {
      if (m[1]) {
        const text = m[1].replace(/^"|"$/g, '');
        const ref = resolveRef(ctx, fn, text, arg++);
        if (ref) {
          refs?.set(ref.section + '/' + ref.id, ref);
          ln.appendChild(h('span', { class: 'tk-str' }, '"', h('a', { href: ctx.href(ref.section, ref.id), title: `Open in ${ref.section}` }, text), '"'));
        } else ln.appendChild(h('span', { class: 'tk-str' }, m[1]));
      } else if (m[2]) {
        if (fn === 'StartTune') {
          refs?.set('music/' + m[2], { section: 'music', id: m[2], label: 'Tune ' + m[2] });
          ln.appendChild(h('a', { class: 'tk-num', href: ctx.href('music', m[2]) }, m[2]));
        } else ln.appendChild(h('span', { class: 'tk-num' }, m[2]));
      } else if (m[3]) {
        const kw = KEYWORDS.has(m[3]);
        if (!kw) { fn = m[3]; arg = 0; }
        ln.appendChild(h('span', { class: kw ? 'tk-kw' : 'tk-fn' }, m[3]));
      } else ln.appendChild(document.createTextNode(m[0]));
    }
    if (!line) ln.appendChild(document.createTextNode(' '));
    code.appendChild(ln);
  }
  return code;
}

let usedBy: Map<number, Ref[]> | undefined;
function codeUsers(ctx: Ctx): Map<number, Ref[]> {
  if (usedBy) return usedBy;
  usedBy = new Map();
  const push = (code: number, ref: Ref) => { if (code < 0) return; const l = usedBy!.get(code) ?? []; l.push(ref); usedBy!.set(code, l); };
  const g = ctx.game, n = nameMaps(g);
  for (const c of g.main.codes) {
    for (const line of c.lines) for (const m of line.matchAll(/Execute(?:Actor)?Code\s+"([^"]+)"/g)) {
      const target = n.code.get(m[1].toLowerCase());
      if (target !== undefined) push(target, { section: 'scripts', id: String(c.nameIdx), label: g.name('code', c.nameIdx) });
    }
  }
  for (const i of g.indices('actor')) {
    const ev = g.actorEvents(i).find(e => e.t === 66);
    if (!ev) continue;
    for (const [v, what] of [[ev.a, 'on hit'], [ev.b, 'on get-hit'], [ev.c, 'on start']] as [number, string][]) {
      if (v > 0) push(v - 1, { section: 'actors', id: String(i), label: `${g.name('actor', i)} (${what})` });
    }
  }
  return usedBy;
}

export const scriptsSection: Section = {
  id: 'scripts', label: 'Scripts', icon: 'script',
  blurb: 'Game logic in the engine’s own little language, kept on the disc as source and as tokens.',
  items(ctx) {
    return ctx.game.main.codes.map(c => ({
      id: String(c.nameIdx), title: ctx.game.name('code', c.nameIdx),
      subtitle: c.lines.find(l => l.trim())?.trim() ?? '(empty)', keywords: c.lines.join(' '), meta: c.lines.length > 1 ? `${c.lines.length} ln` : '',
    }) satisfies Item).sort((a, b) => a.title.localeCompare(b.title, undefined, { numeric: true }));
  },
  render(ctx, item, stageEl, insp) {
    if (!item) return;
    const idx = Number(item.id);
    const code = ctx.game.main.codes.find(c => c.nameIdx === idx)!;
    const refs = new Map<string, Ref>();
    const lines = code.lines.length ? code.lines : ['(this script is empty)'];
    stageEl.appendChild(h('div', { class: 'doc' },
      h('h1', null, item.title),
      h('p', { class: 'sub' }, `Script #${idx} · ${code.lines.length} line${code.lines.length === 1 ? '' : 's'} · ${code.tokens.length} tokens`),
      highlight(ctx, lines, refs)));
    const chip = (r: Ref) => h('a', { class: 'chip', href: ctx.href(r.section, r.id), title: r.section }, r.label);
    const users = codeUsers(ctx).get(idx) ?? [];
    put(insp, 
      panel('Script', kv([['Name', item.title], ['Index', mono(idx)], ['Lines', mono(code.lines.length)], ['Tokens', mono(code.tokens.length)]])),
      refs.size ? panel('References', h('div', { class: 'chips' }, [...refs.values()].map(chip))) : null,
      users.length ? panel('Used by', h('div', { class: 'chips' }, users.slice(0, 40).map(chip))) : null,
      panel('Compiled tokens', h('code', { style: 'display:block;white-space:pre-wrap;word-break:break-all;color:var(--text-2);line-height:1.7' }, code.tokens.map(t => hex(t).slice(2)).join(' ') || '—'),
        h('p', { class: 'note' }, '0x0NNN keyword · 0x4/2/8NNN name reference · 0xENNN string · 0xFNNN number')));
  },
};
