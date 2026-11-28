import * as THREE from 'three';
import { basePose, buildScene, placeInWorld, sampleTrack, sampleTracks, solvePose, type Pose, type Scene, type SceneTrack, type Vec3 } from '../lib/actor.ts';
import { Player, pcmToBuffer, audio } from '../lib/audio.ts';
import { FrameGate, ORIGINAL_FPS, TICKS_PER_SECOND, sharedPalette } from './actor-stage.ts';
import { getActor } from './cast.ts';
import { button, fmtBytes, h, hex, icons, kv, mono, panel, persisted, put, segmented, toggle } from './dom.ts';
import { openEvents } from './events.ts';
import { Rig } from './rig.ts';
import { ThreeStage } from './three-stage.ts';
import type { Ctx, Item, Section } from './types.ts';

const scenes = new Map<number, Scene>();
function getScene(ctx: Ctx, idx: number): Scene {
  let s = scenes.get(idx);
  if (!s) { s = buildScene(idx, ctx.game.name('scene', idx), ctx.game.sceneEvents(idx)); scenes.set(idx, s); }
  return s;
}
const prefs = { loop: persisted('scene.loop', true), speed: persisted('scene.speed', '1'), sound: persisted('scene.sound', true), smooth: persisted('actor.smooth', false), stepped: persisted('anim.stepped', false) };

interface Cast { track: SceneTrack; rig: Rig; base: Pose; pose: Pose; }

export const scenesSection: Section = {
  id: 'scenes', label: 'Scenes', icon: 'scene',
  blurb: 'Scripted set-pieces: several actors key-framed together, with sound and script cues.',
  count: ctx => ctx.game.indices('scene').length,
  items(ctx) {
    const g = ctx.game;
    return g.indices('scene').map(i => {
      const s = getScene(ctx, i);
      const who = [...new Set(s.tracks.map(t => g.name('actor', t.actor)))];
      return { id: String(i), title: s.name, subtitle: who.join(', ') || '—', meta: s.length > 2 ? `${(s.length / TICKS_PER_SECOND).toFixed(1)}s` : 'still', keywords: who.join(' ') } satisfies Item;
    }).sort((a, b) => a.title.localeCompare(b.title, undefined, { numeric: true }));
  },
  render(ctx, item, stageEl, insp) {
    if (!item) return;
    const g = ctx.game, idx = Number(item.id);
    const scene = getScene(ctx, idx);
    const three = new ThreeStage(stageEl);
    const cast: Cast[] = [];
    for (const track of scene.tracks) {
      if (g.chunkOffset('actor', track.actor) < 0) continue;
      const actor = getActor(g, track.actor);
      if (!actor.parts.size) continue;
      const rig = new Rig(actor, g.palette, sharedPalette(g));
      rig.smooth = prefs.smooth.get();
      three.scene.add(rig.group);
      cast.push({ track, rig, base: basePose(actor), pose: new Map() });
    }
    let time = 0, playing = true, speed = Number(prefs.speed.get()), loop = prefs.loop.get(), sound = prefs.sound.get();
    const voices: Player[] = [];
    const gate = new FrameGate(); gate.on = prefs.stepped.get();
    const box = new THREE.Box3();
    const apply = (t: number, accumulate?: THREE.Box3) => {
      for (const c of cast) {
        const pose = sampleTracks(c.base, c.track.tracks, t, 0, c.pose);
        const solved = solvePose(c.rig.actor, pose);
        const pos: number[] = [...c.rig.actor.startPosition], turn: number[] = [0, 0, 0];
        sampleTrack(c.track.move, t, 0, pos, pos, false);
        sampleTrack(c.track.turn, t, 0, turn, turn, true);
        placeInWorld(solved, pos as Vec3, turn as Vec3);
        c.rig.update(pose, solved);
        accumulate?.union(c.rig.box);
      }
    };
    // Frame the main group only: props parked elsewhere on the map would shrink everyone to a speck.
    const all: THREE.Box3[] = cast.map(() => new THREE.Box3());
    for (const f of [0, 0.25, 0.5, 0.75, 1]) { apply(scene.length * f); cast.forEach((c, i) => all[i].union(c.rig.box)); }
    if (all.length) {
      const seed = all[0].getCenter(new THREE.Vector3());
      all.forEach((b, i) => { if (i === 0 || b.getCenter(new THREE.Vector3()).distanceTo(seed) < 2600) box.union(b); });
    }
    apply(0);
    three.frame(box, { azimuth: -0.6, elevation: 0.22 });
    const fire = (from: number, to: number) => {
      if (!sound) return;
      for (const c of cast) for (const cue of c.track.cues) {
        if (cue.kind !== 5 || cue.frame < from || cue.frame >= to) continue;
        const s = g.sound(cue.value);
        if (!s) continue;
        const p = new Player(); p.buffer = pcmToBuffer(s.pcm, s.rate); p.play(); voices.push(p);
        if (voices.length > 6) voices.shift()!.stop();
      }
    };

    // ── transport ──
    const playBtn = h('button', { class: 'btn primary big', title: 'Play / pause (Space)', html: icons.pause });
    const fill = h('i', { class: 'fill' }), head = h('i', { class: 'head' });
    const scrub = h('div', { class: 'scrub' }, fill);
    const cueMarks: [number, string, number][] = [];
    for (const c of cast) for (const cue of c.track.cues) if (cue.kind === 5 || cue.kind === 4) cueMarks.push([cue.frame, cue.kind === 5 ? `♪ ${g.name('sound', cue.value)}` : `ƒ ${g.name('code', cue.value - 1)}`, cue.kind]);
    for (const [f, label, kind] of cueMarks) scrub.appendChild(h('i', { class: 'key', title: `${label} @ ${f}`, style: `left:${(f / scene.length) * 100}%;background:${kind === 5 ? 'var(--teal)' : 'rgba(255,244,228,.35)'}` }));
    scrub.appendChild(head);
    const lbl = h('span', { class: 'lbl', style: 'min-width:112px' });
    const sync = () => {
      const f = time / scene.length;
      fill.style.width = head.style.left = `${f * 100}%`;
      lbl.textContent = `${Math.floor(time)} / ${scene.length} · ${(time / TICKS_PER_SECOND).toFixed(1)}s`;
      playBtn.innerHTML = playing ? icons.pause : icons.play;
    };
    three.onFrame = dt => {
      if (!playing) return;
      const prev = time;
      time += dt * speed * TICKS_PER_SECOND;
      fire(prev, time);
      if (time >= scene.length) { if (loop) { time = 0; } else { time = scene.length; playing = false; } }
      if (gate.step(dt)) apply(time);
      sync();
    };
    const seek = (t: number) => { time = Math.max(0, Math.min(scene.length, t)); apply(time); sync(); };
    playBtn.onclick = () => { playing = !playing; if (playing) { audio(); if (time >= scene.length) time = 0; } sync(); };
    const scrubTo = (e: PointerEvent) => { const r = scrub.getBoundingClientRect(); playing = false; seek(((e.clientX - r.left) / r.width) * scene.length); };
    scrub.onpointerdown = e => { scrub.setPointerCapture(e.pointerId); scrubTo(e); scrub.onpointermove = scrubTo; };
    scrub.onpointerup = () => { scrub.onpointermove = null; };
    stageEl.appendChild(h('div', { class: 'dock', style: 'flex-direction:column;align-items:stretch;gap:6px;width:min(700px, calc(100% - 32px))' },
      h('div', { class: 'timeline' }, playBtn, scrub, lbl),
      h('div', { style: 'display:flex;align-items:center;gap:8px;justify-content:center;flex-wrap:wrap' },
        segmented([{ value: '0.25', label: '¼×' }, { value: '0.5', label: '½×' }, { value: '1', label: '1×' }, { value: '2', label: '2×' }], prefs.speed.get(), v => { prefs.speed.set(v); speed = Number(v); }),
        toggle('18 fps', null, gate.on, v => { gate.on = v; prefs.stepped.set(v); apply(time); },
          `18 fps (original): step the poses at the original ${ORIGINAL_FPS.toFixed(1)} frames per second instead of interpolating smoothly`),
        toggle('', 'loop', loop, v => { loop = v; prefs.loop.set(v); }, 'Loop'),
        toggle('Sound cues', 'sound', sound, v => { sound = v; prefs.sound.set(v); if (v) audio(); }, 'Play the sound effects triggered by the scene'),
        h('span', { class: 'sep' }),
        segmented([{ value: 'vga', label: 'VGA' }, { value: 'smooth', label: 'Smooth' }], prefs.smooth.get() ? 'smooth' : 'vga', v => { prefs.smooth.set(v === 'smooth'); for (const c of cast) c.rig.smooth = v === 'smooth'; }),
        button(null, 'fit', () => three.frame(box, { azimuth: -0.6, elevation: 0.22 }), { title: 'Reset camera (F)' }))));
    if (!cast.length) stageEl.appendChild(h('div', { class: 'hud' }, h('span', { class: 'chip' }, 'This scene has no drawable actors')));
    sync();

    // ── inspector ──
    const events = g.sceneEvents(idx);
    put(insp,
      panel('Scene', kv([
        ['Name', scene.name], ['Index', mono(idx)], ['Length', `${scene.length} ticks ≈ ${(scene.length / TICKS_PER_SECOND).toFixed(1)} s`],
        ['Actors', mono(scene.tracks.length)], ['Events', mono(scene.eventCount.toLocaleString())],
        ['Header', mono(`${scene.header.join(', ')} · ${scene.header2[0]}`)],
        scene.links.length ? ['Links', scene.links.join(', ')] : null as never,
        ['Archive', mono(`${hex(g.chunkOffset('scene', idx), 8)} · ${fmtBytes(g.chunkSize('scene', idx))}`)],
      ].filter(Boolean) as [string, Node | string][]), h('div', { style: 'margin-top:10px' }, button('Raw events', 'script', () => openEvents(g, scene.name, events), { title: 'Decoded FANT event listing' }))),
      panel('Cast', h('div', { class: 'tree' }, scene.tracks.map(t => h('button', { type: 'button', onclick: () => ctx.go('actors', String(t.actor)) },
        h('span', null, g.name('actor', t.actor)), h('small', null, `${t.keyFrames.length} keys · ${t.tracks.length} ch`))))),
      cueMarks.length ? panel(`Cues · ${cueMarks.length}`, h('div', { class: 'tree' }, cast.flatMap(c => c.track.cues.filter(q => q.kind === 4 || q.kind === 5).map(q => h('button', { type: 'button', title: 'Jump to this frame', onclick: () => { playing = false; seek(q.frame); } },
        h('span', { style: `color:${q.kind === 5 ? 'var(--teal)' : 'var(--accent-2)'}` }, q.kind === 5 ? '♪' : 'ƒ'),
        h('span', null, q.kind === 5 ? g.name('sound', q.value) : g.name('code', q.value - 1)), h('small', null, `@${q.frame}`)))).slice(0, 200)),
        h('p', { class: 'note' }, '♪ plays a sound · ƒ runs a script. Click to jump.')) : null);
    ctx.onKey(e => {
      if (e.key === ' ') { playBtn.click(); return true; }
      if (e.key === 'f') { three.frame(box, { azimuth: -0.6, elevation: 0.22 }); return true; }
      if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') { playing = false; seek(time + (e.key === 'ArrowRight' ? 1 : -1) * (e.shiftKey ? 10 : 1)); return true; }
      return false;
    });
    return () => { for (const v of voices) v.stop(); for (const c of cast) c.rig.dispose(); three.dispose(); };
  },
};
