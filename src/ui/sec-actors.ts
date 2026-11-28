import { FLAG_LIMB, type Actor, type Part } from '../lib/actor.ts';
import { ActorStage, ORIGINAL_FPS, TICKS_PER_SECOND, paintActorThumb } from './actor-stage.ts';
import { actionUsers, bestActorFor, getAction, getActor, repertoires } from './cast.ts';
import { button, clear, fmtBytes, h, hex, icons, kv, mono, panel, persisted, put, segmented, swatch, toggle } from './dom.ts';
import { COLOUR_RAMP, shadeIndex } from '../lib/actor.ts';
import { openEvents } from './events.ts';
import type { Ctx, Item, Section } from './types.ts';

const prefs = {
  smooth: persisted('actor.smooth', false), skeleton: persisted('actor.skeleton', false), ik: persisted('actor.ik', true),
  loop: persisted('actor.loop', true), speed: persisted('actor.speed', '1'), spin: persisted('actor.spin', false),
  stepped: persisted('anim.stepped', false),
};
const lastAction = new Map<number, number>();   // actor → animation chosen in the actor view
const lastActor = new Map<number, number>();    // action → actor chosen in the animation view

const deg = (a: number) => ((a / 65536) * 360).toFixed(1) + '°';
const vec = (v: number[]) => v.map(x => Math.round(x)).join(', ');

function mount(ctx: Ctx, stageEl: HTMLElement, insp: HTMLElement, mode: 'actor' | 'animation', actorIdx: number, actionIdx: number | null) {
  const g = ctx.game;
  const stage = new ActorStage(stageEl, g);
  let actor: Actor = getActor(g, actorIdx);
  stage.ik = prefs.ik.get(); stage.loop = prefs.loop.get(); stage.speed = Number(prefs.speed.get()); stage.turntable = prefs.spin.get(); stage.gate.on = prefs.stepped.get();
  stage.setActor(actor);
  stage.smooth = prefs.smooth.get(); stage.skeleton = prefs.skeleton.get();

  // ── timeline ──
  const playBtn = h('button', { class: 'btn primary big', title: 'Play / pause (Space)', html: icons.pause });
  const fill = h('i', { class: 'fill' }), head = h('i', { class: 'head' });
  const scrub = h('div', { class: 'scrub', title: 'Drag to scrub · ← → step keys' }, fill, head);
  const timeLbl = h('span', { class: 'lbl', style: 'min-width:92px' });
  const timeline = h('div', { class: 'timeline' }, playBtn, scrub, timeLbl);
  const syncTime = () => {
    const f = stage.time / 65536;
    fill.style.width = head.style.left = `${f * 100}%`;
    timeLbl.textContent = stage.action ? `${(f * stage.seconds).toFixed(2)} / ${stage.seconds.toFixed(2)} s` : '';
    playBtn.innerHTML = stage.playing ? icons.pause : icons.play;
  };
  stage.onTime = syncTime;
  const setKeys = () => {
    for (const k of [...scrub.querySelectorAll('.key')]) k.remove();
    for (const t of stage.action?.keyTimes ?? []) scrub.insertBefore(h('i', { class: 'key', style: `left:${(t / 65536) * 100}%` }), head);
    timeline.style.display = stage.action ? '' : 'none';
  };
  playBtn.onclick = () => { stage.playing = !stage.playing; if (stage.playing && stage.time >= 65535) stage.time = 0; syncTime(); };
  const scrubTo = (e: PointerEvent) => { const r = scrub.getBoundingClientRect(); stage.playing = false; stage.seek(((e.clientX - r.left) / r.width) * 65536); };
  scrub.onpointerdown = e => { scrub.setPointerCapture(e.pointerId); scrubTo(e); scrub.onpointermove = scrubTo; };
  scrub.onpointerup = () => { scrub.onpointermove = null; };
  const stepKey = (dir: number) => {
    const keys = stage.action?.keyTimes ?? [];
    if (!keys.length) return;
    stage.playing = false;
    const t = dir > 0 ? keys.find(k => k > stage.time + 1) ?? keys[0] : [...keys].reverse().find(k => k < stage.time - 1) ?? keys[keys.length - 1];
    stage.seek(t);
  };

  // ── selectors ──
  const select = h('select', { class: 'sel', style: 'flex:1;min-width:110px;max-width:none', title: mode === 'actor' ? 'Animation' : 'Actor to animate' }) as HTMLSelectElement;
  const opt = (value: number | string, label: string) => h('option', { value: String(value) }, label);
  const fillSelect = () => {
    clear(select);
    if (mode === 'actor') {
      select.appendChild(opt('', 'Rest pose'));
      const own = repertoires(g).get(actor.rep) ?? [];
      if (own.length) select.appendChild(h('optgroup', { label: `Repertoire “${g.name('rep', actor.rep)}”` }, own.map(a => opt(a, g.name('action', a)))));
      select.appendChild(h('optgroup', { label: 'All animations' }, g.indices('action').filter(a => !own.includes(a)).map(a => opt(a, g.name('action', a)))));
      select.value = actionIdx == null ? '' : String(actionIdx);
    } else {
      const owners = actionUsers(g).get(actionIdx!) ?? [];
      if (owners.length) select.appendChild(h('optgroup', { label: 'Has it in its repertoire' }, owners.map(a => opt(a, g.name('actor', a)))));
      select.appendChild(h('optgroup', { label: 'All actors' }, g.indices('actor').filter(a => !owners.includes(a)).map(a => opt(a, g.name('actor', a)))));
      select.value = String(actor.index);
    }
  };
  const applyAction = () => {
    stage.setAction(actionIdx == null ? undefined : getAction(g, actionIdx));
    stage.playing = true;
    setKeys(); syncTime(); paintInspector();
  };
  select.onchange = () => {
    if (mode === 'actor') {
      actionIdx = select.value === '' ? null : Number(select.value);
      if (actionIdx == null) lastAction.delete(actor.index); else lastAction.set(actor.index, actionIdx);
      applyAction();
    } else {
      actor = getActor(g, Number(select.value));
      lastActor.set(actionIdx!, actor.index);
      stage.setActor(actor, { keepCamera: true }); stage.applyLook(); stage.select(null);
      paintInspector();
    }
    select.blur();
  };

  const tSkeleton = toggle('', 'bone', prefs.skeleton.get(), v => { prefs.skeleton.set(v); stage.skeleton = v; }, 'Show the joint hierarchy (B)');
  const tIk = toggle('IK', null, prefs.ik.get(), v => { prefs.ik.set(v); stage.ik = v; stage.invalidate(); }, 'Solve arms and legs with inverse kinematics, like the game (I)');
  const tSmooth = segmented([{ value: 'vga', label: 'VGA', title: 'Original 32-step palette ramps' }, { value: 'smooth', label: 'Smooth', title: 'Interpolated shading' }], prefs.smooth.get() ? 'smooth' : 'vga',
    v => { prefs.smooth.set(v === 'smooth'); stage.smooth = v === 'smooth'; });
  const tSpin = toggle('', 'rotate', prefs.spin.get(), v => { prefs.spin.set(v); stage.turntable = v; }, 'Turntable (T)');
  const speed = segmented([{ value: '0.25', label: '¼×' }, { value: '0.5', label: '½×' }, { value: '1', label: '1×' }, { value: '2', label: '2×' }], prefs.speed.get(), v => { prefs.speed.set(v); stage.speed = Number(v); });
  const tStep = toggle('18 fps', null, prefs.stepped.get(), v => { prefs.stepped.set(v); stage.gate.on = v; stage.invalidate(); },
    `18 fps (original): step the pose at the original ${ORIGINAL_FPS.toFixed(1)} frames per second instead of interpolating smoothly`);
  const tLoop = toggle('', 'loop', prefs.loop.get(), v => { prefs.loop.set(v); stage.loop = v; stage.invalidate(); }, 'Loop');
  const dock = h('div', { class: 'dock', style: 'flex-direction:column;align-items:stretch;gap:6px;width:min(700px, calc(100% - 32px))' },
    timeline,
    h('div', { style: 'display:flex;align-items:center;gap:8px;justify-content:center;flex-wrap:wrap' },
      select, speed, tStep, tLoop, h('span', { class: 'sep' }), tSmooth, tSkeleton, tIk, tSpin,
      button(null, 'fit', () => stage.resetCamera(), { title: 'Reset camera (F)' })));
  stageEl.appendChild(dock);
  const hud = h('div', { class: 'hud' });
  stageEl.appendChild(hud);

  // ── inspector ──
  const partPanel = h('div');
  const treeEl = h('div', { class: 'tree' });
  const treeButtons = new Map<number, HTMLElement>();
  const partColour = (p: Part) => { const i = shadeIndex(p.colour, 100); const pal = g.palette; return [pal[i * 3], pal[i * 3 + 1], pal[i * 3 + 2]] as [number, number, number]; };
  const selectPart = (id: number | null, scroll = false) => {
    stage.select(id);
    for (const [pid, b] of treeButtons) b.classList.toggle('on', pid === id);
    clear(partPanel); hud.replaceChildren();
    const p = id == null ? undefined : actor.parts.get(id);
    if (!p) return;
    if (scroll) treeButtons.get(p.id)?.scrollIntoView({ block: 'nearest' });
    hud.append(h('span', { class: 'chip' }, swatch(partColour(p)), p.name));
    const limb = actor.limbs.find(l => l.root === p.id || l.mid === p.id || l.end === p.id);
    const [ramp, bias] = COLOUR_RAMP[p.colour];
    partPanel.appendChild(panel(`Part · ${p.name}`, kv([
      ['Index', mono(p.id)], ['Parent', p.parent >= 0 ? actor.parts.get(p.parent)?.name ?? '—' : '— (root)'],
      ['Offset', mono(vec(p.offset))], ['Rotation', mono(p.rotate.map(deg).join(' '))],
      ['Half-axes', mono(vec(p.radii))], ['Centre', mono(vec(p.centre))],
      ['Colour', [swatch(partColour(p)), mono(`${p.colour} → ramp ${ramp}${bias ? ' −' + bias : ''}`)]],
      ['Flags', mono(hex(p.flags))],
      limb ? ['Limb', limb.root === p.id ? 'IK root' : limb.mid === p.id ? 'IK middle' : 'IK end effector'] : ['Limb', '—'],
      limb?.end === p.id ? ['IK target', mono(vec(p.position))] : ['Position', mono(vec(p.position))],
    ])));
  };
  stage.onPick = id => selectPart(id === stage.selected ? null : id, true);

  const paintInspector = () => {
    clear(insp); clear(treeEl); treeButtons.clear();
    const act = stage.action;
    const repName = actor.rep >= 0 ? g.name('rep', actor.rep) : '—';
    const codes = [['on hit', actor.codes[0]], ['on get-hit', actor.codes[1]], ['on start', actor.codes[2]]].filter(c => (c[1] as number) > 0) as [string, number][];
    const actorPanel = panel(mode === 'actor' ? 'Actor' : 'Shown on', kv([
      ['Name', mode === 'actor' ? actor.name : h('a', { class: 'chip', href: ctx.href('actors', String(actor.index)) }, actor.name)],
      ['Index', mono(actor.index)], ['Ellipsoids', mono(actor.parts.size)], ['IK limbs', mono(actor.limbs.length)],
      actor.tris.length ? ['Triangles', mono(`${actor.tris.length} (${actor.points.size} points)`)] : ['Triangles', '—'],
      ['Repertoire', `${repName} · ${(repertoires(g).get(actor.rep) ?? []).length} animations`],
      ['Start position', mono(vec(actor.startPosition))],
      codes.length ? ['Scripts', h('div', { class: 'chips' }, codes.map(([w, c]) => h('a', { class: 'chip', href: ctx.href('scripts', String(c - 1)), title: w }, g.name('code', c - 1))))] : ['Scripts', '—'],
      ['Archive', mono(`${hex(g.chunkOffset('actor', actor.index), 8)} · ${fmtBytes(g.chunkSize('actor', actor.index))}`)],
    ]), h('div', { style: 'margin-top:10px' }, button('Raw events', 'script', () => openEvents(g, actor.name, g.actorEvents(actor.index)), { title: 'Decoded FANT event listing' })));
    const actPanel = act ? panel('Animation', kv([
      ['Name', mode === 'animation' ? act.name : h('a', { class: 'chip', href: ctx.href('animations', String(act.index)) }, act.name)],
      ['Index', mono(act.index)], ['Length', `${act.duration} ticks ≈ ${(act.duration / TICKS_PER_SECOND).toFixed(2)} s`],
      ['Keyframes', mono(act.keyTimes.length)], ['Channels', mono(`${act.tracks.length} on ${act.parts.size} parts`)],
      ['Then plays', act.next >= 0 ? h('a', { class: 'chip', href: ctx.href('animations', String(act.next)) }, g.name('action', act.next)) : '—'],
      ['Root motion', act.rootMotion.length ? `${act.rootMotion.length} steps (not applied)` : 'none'],
      ['Cues', act.cues.length ? mono(act.cues.length) : '—'], ['Flags', mono(hex(act.flags))],
      (() => { const miss = [...act.parts].filter(p => !actor.parts.has(p)); return miss.length ? ['Unmatched', `${miss.length} channel part(s) missing on this actor`] : ['Unmatched', 'none']; })(),
    ]), h('p', { class: 'note' }, 'Keys are stored as fractions of the length; missing channels hold the rest pose.'),
      h('div', { style: 'margin-top:10px' }, button('Raw events', 'script', () => openEvents(g, act.name, g.actionEvents(act.index)), { title: 'Decoded FANT event listing' }))) : null;
    for (const id of actor.order) {
      const p = actor.parts.get(id)!;
      const b = h('button', { type: 'button', style: `padding-left:${8 + Math.min(p.depth, 9) * 12}px`, onclick: () => selectPart(stage.selected === id ? null : id), onmouseenter: () => { if (stage.selected == null) stage.rig.highlight(id); }, onmouseleave: () => stage.rig.highlight(stage.selected) },
        swatch(partColour(p)), h('span', null, p.name), p.flags & FLAG_LIMB ? h('small', null, 'IK') : act?.parts.has(id) ? h('small', null, '◆') : null);
      treeButtons.set(id, b); treeEl.appendChild(b);
    }
    put(insp, mode === 'actor' ? [actorPanel, actPanel] : [actPanel, actorPanel], partPanel, panel(`Skeleton · ${actor.parts.size} parts`, treeEl));
    selectPart(stage.selected != null && actor.parts.has(stage.selected) ? stage.selected : null);
  };

  fillSelect(); applyAction();
  ctx.onKey(e => {
    switch (e.key) {
      case ' ': playBtn.click(); return true;
      case 'ArrowRight': stepKey(1); return true;
      case 'ArrowLeft': stepKey(-1); return true;
      case 'f': stage.resetCamera(); return true;
      case 'b': tSkeleton.flip(); return true;
      case 'i': tIk.flip(); return true;
      case 't': tSpin.flip(); return true;
      case 'Escape': selectPart(null); return true;
    }
    return false;
  });
  return () => stage.dispose();
}

export const actorsSection: Section = {
  id: 'actors', label: 'Actors', icon: 'actor',
  blurb: 'Characters, creatures and props — each a hierarchy of shaded ellipsoids.',
  count: ctx => ctx.game.indices('actor').length,
  items(ctx) {
    const g = ctx.game;
    return g.indices('actor').map(i => {
      const a = getActor(g, i);
      return { id: String(i), title: a.name, subtitle: `${a.parts.size} ellipsoids${a.limbs.length ? ` · ${a.limbs.length} limbs` : ''}`, meta: `#${i}`, keywords: a.rep >= 0 ? g.name('rep', a.rep) : '', thumb: c => paintActorThumb(c, g, a) } satisfies Item;
    });
  },
  render(ctx, item, stageEl, insp) {
    if (!item) return;
    const idx = Number(item.id);
    return mount(ctx, stageEl, insp, 'actor', idx, lastAction.get(idx) ?? null);
  },
};

export const animationsSection: Section = {
  id: 'animations', label: 'Animations', icon: 'motion',
  blurb: 'Key-framed actions: walk cycles, attacks, deaths. Played here on a matching skeleton.',
  count: ctx => ctx.game.indices('action').length,
  items(ctx) {
    const g = ctx.game, users = actionUsers(g);
    return g.indices('action').map(i => {
      const a = getAction(g, i);
      const who = (users.get(i) ?? []).map(x => g.name('actor', x));
      return { id: String(i), title: a.name, subtitle: who.length ? who.slice(0, 3).join(', ') + (who.length > 3 ? ` +${who.length - 3}` : '') : 'scene / scripted use', meta: `${(a.duration / TICKS_PER_SECOND).toFixed(1)}s`, keywords: who.join(' ') } satisfies Item;
    }).sort((a, b) => a.title.replace(/^[+*]/, '').localeCompare(b.title.replace(/^[+*]/, ''), undefined, { numeric: true }));
  },
  render(ctx, item, stageEl, insp) {
    if (!item) return;
    const idx = Number(item.id);
    return mount(ctx, stageEl, insp, 'animation', lastActor.get(idx) ?? bestActorFor(ctx.game, idx), idx);
  },
};
