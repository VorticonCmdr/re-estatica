/**
 * "Sound Images Generation 2" sequences (Tony Williams, 1992-94) as shipped in FILES/ECSTATIC.
 *
 *   u32 BE   payload length
 *   u8       1
 *   u16 LE   → pointer cell → descriptor: [ppq = 96][tempo bpm][track count][u16 LE track offsets…]
 *   tracks   parallel MIDI-like streams of  <varlen delta> <event>
 *
 * Events:  00-7F vv     note on (key, velocity)        92 pp   program
 *          8c           select MIDI channel c           95 vv   pitch bend (0x40 = centre)
 *          90 kk        note off (key)                  96 vv   volume
 *          99           note off (most recent key)      9B vv   pan
 *          91 / 98      end of track (stop / loop)      9D cc vv controller
 */
export interface Note { t: number; d: number; ch: number; key: number; vel: number; track: number; }
export interface Control { t: number; ch: number; kind: 'program' | 'bend' | 'volume' | 'pan' | 'cc'; a: number; b: number; }
export interface TrackInfo { index: number; channels: number[]; programs: number[]; notes: number; ticks: number; ends: 'loop' | 'stop' | 'eof'; }
export interface Tune {
  ppq: number; tempo: number; ticks: number; seconds: number; loops: boolean;
  notes: Note[]; controls: Control[]; tracks: TrackInfo[]; bytes: number;
  unknown: Map<number, number>;
}

const ARITY: Record<number, number> = { 0x90: 1, 0x92: 1, 0x93: 1, 0x94: 0, 0x95: 1, 0x96: 1, 0x97: 1, 0x99: 0, 0x9a: 1, 0x9b: 1, 0x9c: 0, 0x9d: 2, 0x9e: 0, 0x9f: 0 };

export function parseTune(chunk: Uint8Array): Tune {
  const d = chunk.subarray(4);
  const ptr = d[1] | (d[2] << 8);
  const desc = d[ptr] | (d[ptr + 1] << 8);
  const ppq = d[desc] || 96, tempo = d[desc + 1] || 100, n = d[desc + 2];
  const tune: Tune = { ppq, tempo, ticks: 0, seconds: 0, loops: false, notes: [], controls: [], tracks: [], bytes: chunk.length, unknown: new Map() };
  for (let k = 0; k < n; k++) {
    let p = d[desc + 3 + k * 2] | (d[desc + 4 + k * 2] << 8);
    let t = 0, ch = 0;
    const info: TrackInfo = { index: k, channels: [], programs: [], notes: 0, ticks: 0, ends: 'eof' };
    const open = new Map<number, Note>();
    let last: Note | undefined;
    const close = (note: Note | undefined) => { if (note && note.d < 0) { note.d = Math.max(1, t - note.t); open.delete(note.key); } };
    while (p < ptr) {
      let delta = 0, b: number;
      do { b = d[p++]; delta = (delta << 7) | (b & 0x7f); } while (b >= 0x80 && p < ptr);
      t += delta;
      b = d[p++];
      if (b < 0x80) {
        const vel = d[p++];
        close(open.get(b));
        if (vel > 0) {
          const note: Note = { t, d: -1, ch, key: b, vel, track: k };
          tune.notes.push(note); open.set(b, note); last = note; info.notes++;
        }
      } else if (b < 0x90) { ch = b & 15; if (!info.channels.includes(ch)) info.channels.push(ch); }
      else if (b === 0x98 || b === 0x91) { info.ends = b === 0x98 ? 'loop' : 'stop'; break; }
      else if (b === 0x90) close(open.get(d[p++]));
      else if (b === 0x99) close(last);
      else if (b in ARITY) {
        const a = d[p], v = d[p + 1];
        p += ARITY[b];
        if (b === 0x92) { tune.controls.push({ t, ch, kind: 'program', a, b: 0 }); if (!info.programs.includes(a)) info.programs.push(a); }
        else if (b === 0x95) tune.controls.push({ t, ch, kind: 'bend', a, b: 0 });
        else if (b === 0x96) tune.controls.push({ t, ch, kind: 'volume', a, b: 0 });
        else if (b === 0x9b) tune.controls.push({ t, ch, kind: 'pan', a, b: 0 });
        else if (b === 0x9d) tune.controls.push({ t, ch, kind: 'cc', a, b: v });
        else tune.unknown.set(b, (tune.unknown.get(b) ?? 0) + 1);
      } else { tune.unknown.set(b, (tune.unknown.get(b) ?? 0) + 1); break; }
    }
    for (const note of [...open.values()]) close(note);
    info.ticks = t;
    if (info.ends === 'loop') tune.loops = true;
    tune.ticks = Math.max(tune.ticks, t);
    tune.tracks.push(info);
  }
  tune.notes.sort((a, b) => a.t - b.t);
  tune.controls.sort((a, b) => a.t - b.t);
  tune.seconds = tune.ticks * tickSeconds(tune);
  return tune;
}
export const tickSeconds = (t: Tune) => 60 / (t.tempo * t.ppq);

// ───────────────────────────── a small General-MIDI-flavoured synth ─────────────────────────────
interface Patch { wave: OscillatorType; wave2?: OscillatorType; detune?: number; octave2?: number; attack: number; decay: number; sustain: number; release: number; cutoff: number; gain?: number; }
const FAMILIES: Patch[] = [
  { wave: 'triangle', wave2: 'sine', octave2: 1, attack: 0.004, decay: 1.4, sustain: 0.0, release: 0.25, cutoff: 5200 },           // piano
  { wave: 'sine', wave2: 'sine', octave2: 2, attack: 0.002, decay: 0.9, sustain: 0.0, release: 0.3, cutoff: 8000 },                // chromatic percussion
  { wave: 'square', wave2: 'sine', octave2: 1, attack: 0.012, decay: 0.2, sustain: 0.85, release: 0.09, cutoff: 2600, gain: 0.6 }, // organ
  { wave: 'sawtooth', attack: 0.004, decay: 1.0, sustain: 0.08, release: 0.2, cutoff: 2800, gain: 0.8 },                            // guitar
  { wave: 'triangle', wave2: 'sawtooth', attack: 0.006, decay: 0.5, sustain: 0.45, release: 0.12, cutoff: 900, gain: 1.2 },         // bass
  { wave: 'sawtooth', wave2: 'sawtooth', detune: 9, attack: 0.11, decay: 0.3, sustain: 0.8, release: 0.35, cutoff: 3200, gain: 0.6 }, // strings
  { wave: 'sawtooth', wave2: 'triangle', detune: 11, attack: 0.22, decay: 0.4, sustain: 0.8, release: 0.5, cutoff: 2100, gain: 0.65 }, // ensemble / choir
  { wave: 'sawtooth', wave2: 'square', detune: 4, attack: 0.045, decay: 0.25, sustain: 0.75, release: 0.16, cutoff: 2300, gain: 0.6 }, // brass
  { wave: 'square', attack: 0.035, decay: 0.2, sustain: 0.75, release: 0.12, cutoff: 2600, gain: 0.5 },                             // reed
  { wave: 'sine', wave2: 'triangle', octave2: 1, attack: 0.05, decay: 0.2, sustain: 0.85, release: 0.15, cutoff: 5000, gain: 0.8 },  // pipe
  { wave: 'sawtooth', wave2: 'square', detune: 6, attack: 0.012, decay: 0.3, sustain: 0.7, release: 0.15, cutoff: 3200, gain: 0.5 }, // synth lead
  { wave: 'sawtooth', wave2: 'sawtooth', detune: 14, attack: 0.5, decay: 0.6, sustain: 0.8, release: 0.9, cutoff: 1500, gain: 0.6 }, // synth pad
  { wave: 'triangle', wave2: 'sine', detune: 17, octave2: 1, attack: 0.6, decay: 0.8, sustain: 0.75, release: 1.1, cutoff: 2600, gain: 0.8 }, // synth fx
  { wave: 'sawtooth', attack: 0.006, decay: 0.8, sustain: 0.1, release: 0.25, cutoff: 3000, gain: 0.7 },                            // ethnic
  { wave: 'sine', wave2: 'triangle', attack: 0.002, decay: 0.45, sustain: 0.0, release: 0.2, cutoff: 4000, gain: 1.1 },             // percussive
  { wave: 'triangle', wave2: 'sawtooth', detune: 30, attack: 0.3, decay: 1.0, sustain: 0.5, release: 0.8, cutoff: 1200, gain: 0.6 }, // sound effects
];
function patchFor(program: number): Patch {
  if (program === 47) return { wave: 'sine', wave2: 'triangle', attack: 0.003, decay: 0.9, sustain: 0, release: 0.4, cutoff: 900, gain: 1.6 };   // timpani
  if (program === 45 || program === 46) return { ...FAMILIES[3], decay: 0.5 };                                                                   // pizzicato, harp
  return FAMILIES[(program >> 3) & 15];
}

interface Voice { key: number; oscs: OscillatorNode[]; env: GainNode; patch: Patch; end: number; }
interface Channel { program: number; bend: number; gain: GainNode; pan: StereoPannerNode; voices: Voice[]; }

export class Synth {
  private channels: Channel[] = [];
  readonly out: GainNode;
  private noise: AudioBuffer;
  muted = new Set<number>();

  constructor(readonly ac: BaseAudioContext, destination: AudioNode) {
    this.out = ac.createGain();
    this.out.gain.value = 0.2;
    const comp = ac.createDynamicsCompressor();
    comp.threshold.value = -14; comp.ratio.value = 4; comp.attack.value = 0.004; comp.release.value = 0.2;
    this.out.connect(comp); comp.connect(destination);
    // cheap hall: exponentially decaying noise as an impulse response
    const len = Math.floor(ac.sampleRate * 2.4), ir = ac.createBuffer(2, len, ac.sampleRate);
    for (let c = 0; c < 2; c++) { const x = ir.getChannelData(c); for (let i = 0; i < len; i++) x[i] = (Math.random() * 2 - 1) * Math.pow(1 - i / len, 3.2); }
    const verb = ac.createConvolver(); verb.buffer = ir;
    const send = ac.createGain(); send.gain.value = 0.28;
    this.out.connect(send); send.connect(verb); verb.connect(comp);
    this.noise = ac.createBuffer(1, ac.sampleRate, ac.sampleRate);
    const nd = this.noise.getChannelData(0);
    for (let i = 0; i < nd.length; i++) nd[i] = Math.random() * 2 - 1;
    for (let i = 0; i < 16; i++) {
      const gain = ac.createGain(), pan = ac.createStereoPanner();
      gain.gain.value = 100 / 127;
      gain.connect(pan); pan.connect(this.out);
      this.channels.push({ program: 0, bend: 0, gain, pan, voices: [] });
    }
  }

  control(c: Control, time: number) {
    const ch = this.channels[c.ch & 15];
    const t = Math.max(time, this.ac.currentTime);
    if (c.kind === 'program') ch.program = c.a;
    else if (c.kind === 'volume' || (c.kind === 'cc' && c.a === 7)) ch.gain.gain.setTargetAtTime((c.kind === 'cc' ? c.b : c.a) / 127, t, 0.01);
    else if (c.kind === 'pan' || (c.kind === 'cc' && c.a === 10)) ch.pan.pan.setTargetAtTime(Math.max(-1, Math.min(1, ((c.kind === 'cc' ? c.b : c.a) - 64) / 63)), t, 0.01);
    else if (c.kind === 'bend') {
      ch.bend = ((c.a - 64) / 64) * 200;
      for (const v of ch.voices) if (v.end > t) for (const o of v.oscs) o.detune.setTargetAtTime(ch.bend + ((o as any)._detune ?? 0), t, 0.012);
    }
  }

  note(n: { ch: number; key: number; vel: number }, time: number, duration: number) {
    if (this.muted.has(n.ch)) return;
    const ch = this.channels[n.ch & 15], ac = this.ac;
    const t = Math.max(time, ac.currentTime);
    const vel = Math.pow(n.vel / 127, 1.6);
    if (n.ch === 9) return this.drum(n.key, vel, t, ch);
    const patch = patchFor(ch.program);
    const env = ac.createGain();
    const filter = ac.createBiquadFilter();
    filter.type = 'lowpass'; filter.Q.value = 0.7;
    const freq = 440 * Math.pow(2, (n.key - 69) / 12);
    filter.frequency.value = Math.min(16000, patch.cutoff * (0.55 + vel * 0.9) + freq * 1.5);
    const peak = vel * (patch.gain ?? 1) * 0.55;
    const off = t + duration;
    env.gain.setValueAtTime(0, t);
    env.gain.linearRampToValueAtTime(peak, t + patch.attack);
    env.gain.setTargetAtTime(peak * patch.sustain, t + patch.attack, Math.max(0.02, patch.decay / 3));
    env.gain.cancelScheduledValues(off);
    env.gain.setTargetAtTime(0, off, Math.max(0.01, patch.release / 3));
    const stop = off + patch.release * 2 + 0.05;
    const oscs: OscillatorNode[] = [];
    const add = (wave: OscillatorType, mult: number, detune: number, level: number) => {
      const o = ac.createOscillator();
      o.type = wave; o.frequency.value = freq * mult;
      (o as any)._detune = detune; o.detune.value = ch.bend + detune;
      const g = ac.createGain(); g.gain.value = level;
      o.connect(g); g.connect(filter);
      o.start(t); o.stop(stop); oscs.push(o);
    };
    add(patch.wave, 1, -(patch.detune ?? 0) / 2, patch.wave2 ? 0.6 : 1);
    if (patch.wave2) add(patch.wave2, Math.pow(2, patch.octave2 ?? 0), (patch.detune ?? 0) / 2, patch.octave2 ? 0.3 : 0.6);
    filter.connect(env); env.connect(ch.gain);
    ch.voices = ch.voices.filter(v => v.end > t);
    ch.voices.push({ key: n.key, oscs, env, patch, end: stop });
  }

  private drum(key: number, vel: number, t: number, ch: Channel) {
    const ac = this.ac;
    const tone = (f0: number, f1: number, dur: number, level: number, type: OscillatorType = 'sine') => {
      const o = ac.createOscillator(), g = ac.createGain();
      o.type = type; o.frequency.setValueAtTime(f0, t); o.frequency.exponentialRampToValueAtTime(Math.max(20, f1), t + dur);
      g.gain.setValueAtTime(level * vel, t); g.gain.exponentialRampToValueAtTime(0.0008, t + dur);
      o.connect(g); g.connect(ch.gain); o.start(t); o.stop(t + dur + 0.02);
    };
    const hiss = (dur: number, level: number, hp: number, lp = 16000) => {
      const s = ac.createBufferSource(); s.buffer = this.noise; s.loop = true;
      const f = ac.createBiquadFilter(); f.type = 'highpass'; f.frequency.value = hp;
      const l = ac.createBiquadFilter(); l.type = 'lowpass'; l.frequency.value = lp;
      const g = ac.createGain();
      g.gain.setValueAtTime(level * vel, t); g.gain.exponentialRampToValueAtTime(0.0008, t + dur);
      s.connect(f); f.connect(l); l.connect(g); g.connect(ch.gain); s.start(t, Math.random() * 0.5); s.stop(t + dur + 0.02);
    };
    if (key === 35 || key === 36) { tone(150, 42, 0.32, 1.5); hiss(0.02, 0.3, 800, 4000); }
    else if (key === 38 || key === 40) { tone(210, 130, 0.14, 0.7, 'triangle'); hiss(0.2, 0.75, 1400, 9000); }
    else if (key === 37 || key === 39) hiss(0.07, 0.7, 1800, 6000);
    else if (key === 42 || key === 44) hiss(0.05, 0.45, 7000);
    else if (key === 46) hiss(0.32, 0.45, 6500);
    else if (key === 49 || key === 57 || key === 52 || key === 55) hiss(1.3, 0.5, 4500);
    else if (key === 51 || key === 53 || key === 59) { hiss(0.6, 0.3, 6000); tone(5200, 5000, 0.4, 0.08, 'square'); }
    else if (key >= 41 && key <= 50) { const f = 70 + (key - 41) * 16; tone(f * 1.6, f, 0.35, 1.1); }
    else if (key === 54 || key === 69 || key === 70) hiss(0.12, 0.35, 8000);
    else if (key >= 60 && key <= 66) { const f = 180 + (key - 60) * 45; tone(f * 1.3, f, 0.18, 0.8); }
    else if (key === 56 || key === 67 || key === 68 || key >= 76) tone(key === 56 ? 800 : 1200 + (key % 5) * 150, 780, 0.12, 0.5, 'square');
    else hiss(0.08, 0.4, 3000);
  }

  silence() {
    const t = this.ac.currentTime;
    for (const ch of this.channels) {
      for (const v of ch.voices) { try { v.env.gain.cancelScheduledValues(t); v.env.gain.setTargetAtTime(0, t, 0.015); for (const o of v.oscs) o.stop(t + 0.12); } catch { /* already stopped */ } }
      ch.voices = [];
    }
  }
  reset() { for (const ch of this.channels) { ch.program = 0; ch.bend = 0; ch.gain.gain.value = 100 / 127; ch.pan.pan.value = 0; } }
}

/** Real-time transport with look-ahead scheduling, seeking and looping. */
export class TunePlayer {
  playing = false;
  loop = true;
  speed = 1;
  onend?: () => void;
  private synth?: Synth;
  private timer = 0;
  private origin = 0;       // ac time corresponding to tune position 0
  private ni = 0; private ci = 0;
  private pos = 0;          // seconds at pause
  muted = new Set<number>();

  constructor(private ac: AudioContext, public tune: Tune) {}
  private get tick() { return tickSeconds(this.tune) / this.speed; }
  get duration() { return this.tune.ticks * this.tick; }
  get position() { return this.playing ? Math.min(this.duration, this.ac.currentTime - this.origin) : this.pos; }

  play(from = this.pos) {
    this.stopVoices();
    const synth = this.synth ??= new Synth(this.ac, this.ac.destination);
    synth.muted = this.muted; synth.reset();
    if (from >= this.duration - 0.01) from = 0;
    const fromTick = from / this.tick;
    const { notes, controls } = this.tune;
    this.ci = 0;
    while (this.ci < controls.length && controls[this.ci].t < fromTick) synth.control(controls[this.ci++], 0);   // catch up channel state
    this.ni = 0;
    while (this.ni < notes.length && notes[this.ni].t < fromTick) this.ni++;
    this.origin = this.ac.currentTime + 0.06 - from;
    this.playing = true;
    const pump = () => {
      const horizon = this.ac.currentTime + 0.25 - this.origin;
      const tick = this.tick;
      while (this.ci < controls.length && controls[this.ci].t * tick < horizon) { const c = controls[this.ci++]; synth.control(c, this.origin + c.t * tick); }
      while (this.ni < notes.length && notes[this.ni].t * tick < horizon) { const n = notes[this.ni++]; synth.note(n, this.origin + n.t * tick, n.d * tick); }
      if (this.ac.currentTime - this.origin >= this.duration) {
        if (this.loop) { this.pos = 0; this.play(0); } else { this.pause(); this.pos = 0; this.onend?.(); }
      }
    };
    pump();
    this.timer = window.setInterval(pump, 60);
  }
  pause() { this.pos = this.position; this.stopVoices(); }
  seek(seconds: number) { const was = this.playing; this.stopVoices(); this.pos = Math.max(0, Math.min(this.duration, seconds)); if (was) this.play(this.pos); }
  setSpeed(s: number) { const frac = this.duration ? this.position / this.duration : 0; const was = this.playing; this.stopVoices(); this.speed = s; this.pos = frac * this.duration; if (was) this.play(this.pos); }
  private stopVoices() { clearInterval(this.timer); this.playing = false; this.synth?.silence(); }
  dispose() { this.stopVoices(); }
}

/** Offline bounce through the same synth → interleaved stereo samples. */
export async function renderTune(tune: Tune, rate = 44100): Promise<{ left: Float32Array; right: Float32Array; rate: number }> {
  const tick = tickSeconds(tune);
  const seconds = Math.min(600, tune.seconds + 3);
  const ac = new OfflineAudioContext(2, Math.ceil(seconds * rate), rate);
  const synth = new Synth(ac, ac.destination);
  let ci = 0;
  for (const n of tune.notes) {
    while (ci < tune.controls.length && tune.controls[ci].t <= n.t) { const c = tune.controls[ci++]; synth.control(c, c.t * tick); }
    synth.note(n, n.t * tick, n.d * tick);
  }
  const buf = await ac.startRendering();
  return { left: buf.getChannelData(0), right: buf.getChannelData(1), rate };
}

export const GM_NAMES = ('Acoustic Grand Piano,Bright Piano,Electric Grand,Honky-tonk,Electric Piano 1,Electric Piano 2,Harpsichord,Clavinet,Celesta,Glockenspiel,Music Box,Vibraphone,Marimba,Xylophone,Tubular Bells,Dulcimer,' +
  'Drawbar Organ,Percussive Organ,Rock Organ,Church Organ,Reed Organ,Accordion,Harmonica,Tango Accordion,Nylon Guitar,Steel Guitar,Jazz Guitar,Clean Guitar,Muted Guitar,Overdrive Guitar,Distortion Guitar,Guitar Harmonics,' +
  'Acoustic Bass,Finger Bass,Pick Bass,Fretless Bass,Slap Bass 1,Slap Bass 2,Synth Bass 1,Synth Bass 2,Violin,Viola,Cello,Contrabass,Tremolo Strings,Pizzicato Strings,Harp,Timpani,' +
  'String Ensemble 1,String Ensemble 2,Synth Strings 1,Synth Strings 2,Choir Aahs,Voice Oohs,Synth Voice,Orchestra Hit,Trumpet,Trombone,Tuba,Muted Trumpet,French Horn,Brass Section,Synth Brass 1,Synth Brass 2,' +
  'Soprano Sax,Alto Sax,Tenor Sax,Baritone Sax,Oboe,English Horn,Bassoon,Clarinet,Piccolo,Flute,Recorder,Pan Flute,Blown Bottle,Shakuhachi,Whistle,Ocarina,' +
  'Square Lead,Saw Lead,Calliope,Chiff Lead,Charang,Voice Lead,Fifths Lead,Bass + Lead,New Age Pad,Warm Pad,Polysynth,Choir Pad,Bowed Pad,Metallic Pad,Halo Pad,Sweep Pad,' +
  'Rain,Soundtrack,Crystal,Atmosphere,Brightness,Goblins,Echoes,Sci-Fi,Sitar,Banjo,Shamisen,Koto,Kalimba,Bagpipe,Fiddle,Shanai,' +
  'Tinkle Bell,Agogo,Steel Drums,Woodblock,Taiko,Melodic Tom,Synth Drum,Reverse Cymbal,Fret Noise,Breath Noise,Seashore,Bird Tweet,Telephone,Helicopter,Applause,Gunshot').split(',');
