import { E, EV, type FEvent } from '../lib/fant.ts';
import type { Game } from '../lib/game.ts';
import { h } from './dom.ts';

const PART_EVENTS = new Set<number>([E.ROTATE, E.OFFSET, E.POSITION, E.VECTOR1, E.VECTOR2, E.VECTOR3, E.COLOUR, E.TYPE, E.FLAGS, E.DISP_PNT, E.ADD_PART, E.INTERACT, E.ADD_POINT,
  E.DEF_ROTATE, E.DEF_OFFSET, E.DEF_VECTOR1, E.DEF_VECTOR2, E.DEF_COLOUR, E.DEF_FLAGS, E.DEF_POSITION, E.CUT_PART, E.ABSOLUTE_POS, E.ABSOLUTE_ROT, E.ANCHOR_PART]);
const HEADERS = new Set<number>([E.PSEUDO_ACTION, E.PSEUDO_ACTION_2, E.PSEUDO_SCENE, E.PSEUDO_SCENE_2, E.PSEUDO_SCRIPT, E.PSEUDO_REP, E.ADD_THING, E.ADD_PART, E.ADD_PART_TO_THING]);

function note(g: Game, e: FEvent): string {
  switch (e.t) {
    case E.ADD_PART: return `new part “${g.name('part', e.a)}” under “${g.name('part', e.i)}”`;
    case E.ADD_PART_TO_THING: return `root part “${g.name('part', e.a)}”`;
    case E.PSEUDO_SCRIPT: return `track for actor “${g.name('actor', e.c)}”, ${e.a} frames`;
    case E.PSEUDO_ACTION: return `length ${e.a} ticks`;
    case E.PSEUDO_ACTION_2: return e.a >= 0 ? `then “${g.name('action', e.a)}”` : '';
    case E.REP_ENTRY: return `slot ${e.a} → “${g.name('action', e.b)}”`;
    case E.ACTOR_REP: return `repertoire “${g.name('rep', e.a)}”`;
    case E.THING_CODE: return [e.a, e.b, e.c].map(c => c > 0 ? `“${g.name('code', c - 1)}”` : '–').join(' · ');
    case E.INTERACT: return e.a === 5 ? `sound “${g.name('sound', e.b)}”` : e.a === 4 ? `run “${g.name('code', e.b - 1)}”` : `kind ${e.a}`;
    case E.NEXT_SCENE: return e.s ? `“${e.s}”` : '';
    case E.ROTATE: case E.SCRIPT_TURN: case E.DEF_ROTATE: return [e.a, e.b, e.c].map(a => ((a / 65536) * 360).toFixed(1) + '°').join(' ');
  }
  return '';
}

/** Decoded event listing — the raw material every actor, animation and scene is made of. */
export function eventsTable(g: Game, events: FEvent[], limit = 4000): HTMLElement {
  const body = h('tbody');
  const shown = events.slice(0, limit);
  let html = '';
  const esc = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;');
  shown.forEach((e, i) => {
    const cls = e.t === E.PSEUDO_KEY ? 'key' : HEADERS.has(e.t) ? 'hdr' : '';
    const target = PART_EVENTS.has(e.t) ? g.name('part', e.i) : '';
    html += `<tr class="${cls}"><td>${i}</td><td class="ev">${EV[e.t] ?? e.t}</td><td>${e.i}</td><td>${esc(target)}</td><td>${e.a}</td><td>${e.b}</td><td>${e.c}</td><td>${esc(note(g, e))}</td></tr>`;
  });
  body.innerHTML = html;
  return h('div', null,
    h('table', { class: 'tbl' }, h('thead', null, h('tr', null, ['#', 'Event', 'Index', 'Part', 'v1', 'v2', 'v3', 'Meaning'].map(c => h('th', null, c)))), body),
    events.length > limit ? h('p', { class: 'note' }, `Showing the first ${limit.toLocaleString()} of ${events.length.toLocaleString()} events.`) : null);
}

export function openEvents(g: Game, title: string, events: FEvent[]) {
  const close = () => { scrim.remove(); window.removeEventListener('keydown', onKey, true); };
  const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); close(); } };
  const scrim = h('div', { class: 'scrim', style: 'padding-top:6vh', onmousedown: (e: MouseEvent) => { if (e.target === scrim) close(); } },
    h('div', { class: 'help', style: 'width:min(980px, calc(100vw - 48px));max-height:86vh;overflow:auto;padding-top:18px' },
      h('h2', null, title, h('small', { style: 'font:12px var(--mono);color:var(--text-3);margin-left:10px' }, `${events.length.toLocaleString()} events × 10 bytes`)),
      eventsTable(g, events)));
  window.addEventListener('keydown', onKey, true);
  document.body.appendChild(scrim);
}
