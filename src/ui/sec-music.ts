import { audio, wavFromStereo } from '../lib/audio.ts';
import { GM_NAMES, TunePlayer, parseTune, renderTune, tickSeconds, type Tune } from '../lib/music.ts';
import { button, clear, download, fmtBytes, fmtTime, h, hex, icons, kv, mono, panel, persisted, put, segmented, toggle } from './dom.ts';
import type { Ctx, Item, Section } from './types.ts';

const TUNES = 75;
const DEVICES = [
  { id: 0, label: 'GM / SCC-1', note: 'Roland SCC-1 driver (SCC0.BIN) — General MIDI programs.' },
  { id: 1, label: 'Sound Blaster', note: 'OPL FM driver (SBL0.BIN) — arranged for nine FM voices.' },
  { id: 2, label: 'AWE32', note: 'Sound Blaster AWE32 driver (AWE0.BIN).' },
  { id: 3, label: 'GUS', note: 'Gravis UltraSound driver (GUS0.BIN, patches via ULTRAMID).' },
  { id: 4, label: 'MT-32', note: 'Roland LAPC-1 / MT-32 driver (LAP0.BIN) — program numbers are MT-32 patches.' },
];
const HUES = [36, 168, 12, 205, 280, 95, 330, 52, 190, 0, 140, 250, 20, 220, 300, 70];
const chColour = (ch: number, alpha = 1) => ch === 9 ? `hsla(0, 0%, 78%, ${alpha})` : `hsla(${HUES[ch & 15]}, 72%, 62%, ${alpha})`;
const devPref = persisted('music.device', 0);
const loopPref = persisted('music.loop', true);

const tunes = new Map<number, Tune>();
function getTune(ctx: Ctx, slot: number): Tune | undefined {
  if (ctx.game.chunkOffset('music', slot) < 0) return undefined;
  let t = tunes.get(slot);
  if (!t) { t = parseTune(ctx.game.chunkBytes('music', slot)); tunes.set(slot, t); }
  return t;
}
let users: Map<number, number[]> | undefined;
function tuneUsers(ctx: Ctx) {
  if (!users) {
    users = new Map();
    for (const c of ctx.game.main.codes) for (const line of c.lines) for (const m of line.matchAll(/StartTune\s+(\d+)/g)) {
      const l = users.get(Number(m[1])) ?? []; if (!l.includes(c.nameIdx)) l.push(c.nameIdx); users.set(Number(m[1]), l);
    }
  }
  return users;
}
const firstDevice = (ctx: Ctx, n: number) => DEVICES.find(d => ctx.game.chunkOffset('music', d.id * TUNES + n - 1) >= 0)?.id ?? -1;

function drawRoll(canvas: HTMLCanvasElement, tune: Tune, progress: number, muted: Set<number>) {
  const dpr = Math.min(2, window.devicePixelRatio || 1);
  const W = Math.max(50, Math.round(canvas.clientWidth * dpr)), H = Math.max(50, Math.round(canvas.clientHeight * dpr));
  if (canvas.width !== W || canvas.height !== H) { canvas.width = W; canvas.height = H; }
  const g = canvas.getContext('2d')!;
  g.clearRect(0, 0, W, H);
  let lo = 127, hi = 0;
  for (const n of tune.notes) { if (n.ch === 9) continue; if (n.key < lo) lo = n.key; if (n.key > hi) hi = n.key; }
  if (lo > hi) { lo = 48; hi = 72; }
  lo -= 2; hi += 2;
  const hasDrums = tune.notes.some(n => n.ch === 9);
  const drumH = hasDrums ? Math.round(34 * dpr) : 0;
  const top = 10 * dpr, rollH = H - top - drumH - 8 * dpr;
  const rowH = rollH / (hi - lo + 1);
  const x = (t: number) => (t / Math.max(1, tune.ticks)) * W;
  // octave stripes + beat grid
  for (let k = lo; k <= hi; k++) {
    if ([1, 3, 6, 8, 10].includes(k % 12)) { g.fillStyle = 'rgba(255,244,228,0.022)'; g.fillRect(0, top + (hi - k) * rowH, W, rowH); }
    if (k % 12 === 0) { g.fillStyle = 'rgba(255,244,228,0.07)'; g.fillRect(0, top + (hi - k + 1) * rowH - 0.5, W, 1); }
  }
  const bar = tune.ppq * 4;
  const step = bar * Math.max(1, Math.ceil((tune.ticks / bar) / 64));
  g.fillStyle = 'rgba(255,244,228,0.05)';
  for (let t = 0; t <= tune.ticks; t += step) g.fillRect(Math.round(x(t)), 0, 1, H);
  for (const n of tune.notes) {
    const a = muted.has(n.ch) ? 0.12 : 0.35 + 0.65 * (n.vel / 127);
    g.fillStyle = chColour(n.ch, a);
    if (n.ch === 9) {
      const y = H - drumH + ((n.key * 7) % (drumH - 8 * dpr));
      g.fillRect(x(n.t), y, Math.max(2 * dpr, 2), 3 * dpr);
    } else {
      const w = Math.max(2 * dpr, x(n.t + n.d) - x(n.t) - 1);
      g.beginPath(); g.roundRect(x(n.t), top + (hi - n.key) * rowH + 0.5, w, Math.max(2, rowH - 1), Math.min(3 * dpr, rowH / 2)); g.fill();
    }
  }
  if (hasDrums) { g.fillStyle = 'rgba(255,244,228,0.08)'; g.fillRect(0, H - drumH - 4 * dpr, W, 1); }
  const px = Math.round(progress * W);
  g.fillStyle = 'rgba(227,163,79,0.10)'; g.fillRect(0, 0, px, H);
  g.fillStyle = '#f0c27f'; g.fillRect(px - 1, 0, 2, H);
}

export const musicSection: Section = {
  id: 'music', label: 'Music', icon: 'music',
  blurb: '75 tunes × 5 sound cards, as “Sound Images” sequences — played here by a built-in synth.',
  count: () => TUNES,
  items(ctx) {
    const out: Item[] = [];
    for (let n = 1; n <= TUNES; n++) {
      const d = firstDevice(ctx, n);
      if (d < 0) continue;
      const t = getTune(ctx, d * TUNES + n - 1)!;
      const by = (tuneUsers(ctx).get(n) ?? []).map(c => ctx.game.name('code', c));
      out.push({ id: String(n), title: `Tune ${String(n).padStart(2, '0')}`, subtitle: `${t.tracks.length} tracks · ${t.tempo} bpm${t.loops ? ' · loop' : ''}`, meta: fmtTime(t.seconds), keywords: by.join(' '), group: t.seconds >= 30 ? 'Themes' : 'Stingers & jingles' });
    }
    return out.sort((a, b) => (a.group! > b.group! ? -1 : a.group! < b.group! ? 1 : Number(a.id) - Number(b.id)));
  },
  render(ctx, item, stageEl, insp) {
    if (!item) return;
    const n = Number(item.id);
    const available = DEVICES.filter(d => ctx.game.chunkOffset('music', d.id * TUNES + n - 1) >= 0);
    let device = available.some(d => d.id === devPref.get()) ? devPref.get() : available[0].id;
    let tune = getTune(ctx, device * TUNES + n - 1)!;
    let player = new TunePlayer(audio(), tune);
    const muted = new Set<number>();
    player.muted = muted; player.loop = loopPref.get();

    const canvas = h('canvas');
    const roll = h('div', { class: 'wave', style: 'height:min(46vh, 420px);cursor:pointer', title: 'Click to seek' }, canvas);
    const title = h('h1', null, item.title);
    const sub = h('div', { class: 'sub' });
    const time = h('span', { class: 'time' });
    const playBtn = h('button', { class: 'btn primary big', title: 'Play / pause (Space)', html: icons.play });
    let raf = 0;
    const paint = () => {
      drawRoll(canvas, tune, player.duration ? player.position / player.duration : 0, muted);
      time.textContent = `${fmtTime(player.position)} / ${fmtTime(player.duration)}`;
      playBtn.innerHTML = player.playing ? icons.pause : icons.play;
    };
    const loop = () => { paint(); raf = player.playing ? requestAnimationFrame(loop) : 0; };
    const kick = () => { if (!raf) loop(); };
    const togglePlay = () => { if (player.playing) player.pause(); else { audio(); player.play(); } paint(); kick(); };
    playBtn.onclick = togglePlay;
    roll.onpointerdown = e => { const r = roll.getBoundingClientRect(); const was = player.playing; player.seek(((e.clientX - r.left) / r.width) * player.duration); if (!was) { audio(); player.play(); } kick(); };

    const mixer = h('div', { class: 'tree' });
    const paintInspector = () => {
      clear(insp); clear(mixer);
      const chans = new Map<number, { notes: number; programs: Set<number> }>();
      for (const note of tune.notes) { const c = chans.get(note.ch) ?? { notes: 0, programs: new Set<number>() }; c.notes++; chans.set(note.ch, c); }
      for (const c of tune.controls) if (c.kind === 'program') chans.get(c.ch)?.programs.add(c.a);
      for (const [ch, info] of [...chans].sort((a, b) => a[0] - b[0])) {
        const name = ch === 9 && device !== 1 ? 'Percussion' : [...info.programs].map(p => device === 0 || device === 2 || device === 3 ? GM_NAMES[p] ?? `#${p}` : `patch ${p}`).join(', ') || '—';
        const b = h('button', { type: 'button', title: 'Click to mute / unmute', style: muted.has(ch) ? 'opacity:.4' : '', onclick: () => { if (muted.has(ch)) muted.delete(ch); else muted.add(ch); if (player.playing) player.seek(player.position); paintInspector(); paint(); } },
          h('span', { class: 'swatch', style: `background:${chColour(ch)}` }), h('span', null, `${ch + 1} · ${name}`), h('small', null, String(info.notes)));
        mixer.appendChild(b);
      }
      const by = tuneUsers(ctx).get(n) ?? [];
      const slot = device * TUNES + n - 1;
      put(insp,
        panel('Tune', kv([
          ['Number', mono(n)], ['Length', `${fmtTime(tune.seconds)} · ${tune.ticks} ticks`], ['Tempo', `${tune.tempo} bpm @ ${tune.ppq} ppq`],
          ['Tracks', mono(tune.tracks.length)], ['Notes', mono(tune.notes.length.toLocaleString())], ['Ending', tune.loops ? 'loops' : 'plays once'],
          ['Started by', by.length ? h('div', { class: 'chips' }, by.slice(0, 24).map(c => h('a', { class: 'chip', href: ctx.href('scripts', String(c)) }, ctx.game.name('code', c)))) : '—'],
        ])),
        panel(`Channels · ${chans.size}`, mixer, h('p', { class: 'note' }, 'Click a channel to mute it.')),
        panel('Sequence data', kv([
          ['Device', DEVICES[device].label], ['Slot', mono(`${slot} = ${device} × 75 + ${n - 1}`)], ['Chunk', mono(hex(ctx.game.chunkOffset('music', slot), 8))], ['Size', fmtBytes(tune.bytes)],
          ['Unknown ops', tune.unknown.size ? mono([...tune.unknown].map(([k, v]) => `${k.toString(16)}×${v}`).join(' ')) : 'none'],
        ]), h('p', { class: 'note' }, DEVICES[device].note + ' The original drivers are 16-bit x86 code; playback here is an approximation by a small Web Audio synth, and tempo is inferred.')));
    };
    const setDevice = (d: number) => {
      const frac = player.duration ? player.position / player.duration : 0, was = player.playing;
      player.dispose();
      device = d; devPref.set(d);
      tune = getTune(ctx, device * TUNES + n - 1)!;
      player = new TunePlayer(audio(), tune); player.muted = muted; player.loop = loopPref.get();
      player.seek(frac * player.duration);
      if (was) player.play();
      sub.textContent = `${DEVICES[device].label} arrangement · ${tune.tracks.length} tracks · ${tune.notes.length.toLocaleString()} notes`;
      paintInspector(); paint(); kick();
    };
    const wavBtn = button('WAV', 'download', async () => {
      wavBtn.setAttribute('disabled', ''); ctx.toast('Rendering tune…');
      try { const r = await renderTune(tune); download(wavFromStereo(r.left, r.right, r.rate), `ecstatica-tune-${String(n).padStart(2, '0')}-${DEVICES[device].label.toLowerCase().replace(/\W+/g, '-')}.wav`); }
      finally { wavBtn.removeAttribute('disabled'); }
    }, { title: 'Render through the built-in synth and download' });
    stageEl.appendChild(h('div', { class: 'audio' }, title, sub, roll,
      h('div', { class: 'transport' },
        toggle('Loop', 'loop', loopPref.get(), v => { loopPref.set(v); player.loop = v; }),
        playBtn, time,
        segmented(available.map(d => ({ value: String(d.id), label: d.label, title: d.note })), String(device), v => setDevice(Number(v))),
        wavBtn)));
    const ro = new ResizeObserver(paint); ro.observe(roll);
    setDevice(device);
    ctx.onKey(e => {
      if (e.key === ' ') { togglePlay(); return true; }
      if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') { player.seek(player.position + (e.key === 'ArrowRight' ? 5 : -5)); paint(); return true; }
      return false;
    });
    void tickSeconds;
    return () => { cancelAnimationFrame(raf); ro.disconnect(); player.dispose(); };
  },
};
