import { Player, pcmToBuffer, wavFromPcm8 } from '../lib/audio.ts';
import { button, download, fmtBytes, fmtTime, h, hex, kv, mono, panel, persisted, toggle, icons, put } from './dom.ts';
import type { Item, Section } from './types.ts';

const player = new Player();
const autoplay = persisted('sound.autoplay', true);
const loopPref = persisted('sound.loop', false);

export function drawWave(canvas: HTMLCanvasElement, pcm: Int8Array, progress = 0) {
  const dpr = Math.min(2, window.devicePixelRatio || 1);
  const w = Math.max(10, Math.round(canvas.clientWidth * dpr)), hh = Math.max(10, Math.round(canvas.clientHeight * dpr));
  if (canvas.width !== w || canvas.height !== hh) { canvas.width = w; canvas.height = hh; }
  const g = canvas.getContext('2d')!;
  g.clearRect(0, 0, w, hh);
  const mid = hh / 2;
  g.fillStyle = 'rgba(255,244,228,0.06)'; g.fillRect(0, mid - 0.5, w, 1);
  const bar = Math.max(2, Math.round(2 * dpr)), gap = Math.max(1, Math.round(dpr));
  const n = Math.floor(w / (bar + gap));
  const px = progress * w;
  for (let i = 0; i < n; i++) {
    const a = Math.floor((i / n) * pcm.length), b = Math.max(a + 1, Math.floor(((i + 1) / n) * pcm.length));
    let lo = 127, hi = -128;
    for (let j = a; j < b; j++) { const v = pcm[j]; if (v < lo) lo = v; if (v > hi) hi = v; }
    const y0 = mid - (hi / 128) * (mid - 8), y1 = mid - (lo / 128) * (mid - 8);
    const x = i * (bar + gap);
    g.fillStyle = x < px ? '#e3a34f' : 'rgba(236,230,218,0.42)';
    g.beginPath(); g.roundRect(x, y0 - 1, bar, Math.max(2, y1 - y0 + 2), bar / 2); g.fill();
  }
}

export const soundsSection: Section = {
  id: 'sounds', label: 'Sounds', icon: 'sound',
  blurb: 'Digitised effects and speech — signed 8-bit mono PCM.',
  count: ctx => ctx.game.indices('sound').length,
  items(ctx) {
    return ctx.game.indices('sound').map(i => {
      const s = ctx.game.sound(i);
      return { id: String(i), title: ctx.game.name('sound', i), subtitle: s ? `${(s.rate / 1000).toFixed(s.rate % 1000 ? 2 : 0)} kHz` : '', meta: s ? fmtTime(s.pcm.length / s.rate) : '' } satisfies Item;
    }).sort((a, b) => a.title.localeCompare(b.title, undefined, { numeric: true }));
  },
  render(ctx, item, stageEl, insp) {
    if (!item) return;
    const idx = Number(item.id);
    const s = ctx.game.sound(idx)!;
    const duration = s.pcm.length / s.rate;
    const canvas = h('canvas');
    const wave = h('div', { class: 'wave', title: 'Click to play from here' }, canvas);
    const time = h('span', { class: 'time' }, `0.00 / ${fmtTime(duration)}`);
    const playBtn = h('button', { class: 'btn primary big', title: 'Play / pause (Space)', html: icons.play });
    let raf = 0;
    const tick = () => {
      drawWave(canvas, s.pcm, player.position / duration);
      time.textContent = `${player.position.toFixed(2)} / ${fmtTime(duration)}`;
      playBtn.innerHTML = player.playing ? icons.pause : icons.play;
      raf = player.playing ? requestAnimationFrame(tick) : 0;
    };
    const play = (from = 0) => {
      player.buffer = pcmToBuffer(s.pcm, s.rate);
      player.loop = loopPref.get();
      player.onend = () => tick();
      player.play(from);
      if (!raf) tick();
    };
    const toggleTransport = () => { if (player.playing) { player.pause(); tick(); } else play(player.position >= duration - 0.01 ? 0 : player.position); };
    playBtn.onclick = toggleTransport;
    wave.onpointerdown = e => { const r = wave.getBoundingClientRect(); play(((e.clientX - r.left) / r.width) * duration); };
    stageEl.appendChild(h('div', { class: 'audio' },
      h('h1', null, item.title),
      h('div', { class: 'sub' }, `${s.rate} Hz · 8-bit mono · ${fmtTime(duration)}`),
      wave,
      h('div', { class: 'transport' },
        toggle('Loop', 'loop', loopPref.get(), v => { loopPref.set(v); player.loop = v; if (player.playing) play(player.position); }),
        playBtn, time,
        toggle('Autoplay', null, autoplay.get(), v => autoplay.set(v), 'Play automatically while browsing'),
        button('WAV', 'download', () => download(wavFromPcm8(s.pcm, s.rate), `${item.title}.wav`), { title: 'Download as WAV' }))));
    const ro = new ResizeObserver(() => drawWave(canvas, s.pcm, player.position / duration));
    ro.observe(wave);
    let peak = 0; for (const v of s.pcm) peak = Math.max(peak, Math.abs(v));
    put(insp, 
      panel('Sound', kv([['Name', item.title], ['Index', mono(idx)], ['Duration', fmtTime(duration)], ['Sample rate', `${s.rate} Hz`], ['Samples', mono(s.pcm.length)], ['Peak', `${Math.round((peak / 128) * 100)} %`]])),
      panel('Archive', kv([['Chunk', mono(hex(ctx.game.chunkOffset('sound', idx), 8))], ['Size', fmtBytes(ctx.game.chunkSize('sound', idx))], ['Flags', mono(hex(s.info.flags))], ['Volume', mono(s.info.volume)], ['Rate field', mono(s.info.rateField)]]),
        h('p', { class: 'note' }, 'Stored as a one-sound FANT chunk in FILES/ECSTATIC with a 32-byte “Sound Images” sample header.')));
    ctx.onKey(e => { if (e.key === ' ') { toggleTransport(); return true; } return false; });
    if (autoplay.get()) { try { play(0); } catch { /* autoplay may be blocked until first click */ } } else { player.stop(); requestAnimationFrame(() => drawWave(canvas, s.pcm, 0)); }
    return () => { cancelAnimationFrame(raf); ro.disconnect(); player.stop(); };
  },
};
