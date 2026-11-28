// Audio output for the engine: AudioWorklet + ring buffer fed from the main thread,
// falling back to a ScriptProcessorNode where worklets are unavailable (e.g. plain-http LAN
// origins, which are not secure contexts).

/** Pull `frames` interleaved stereo f32 samples at `rate` Hz. */
export type Pull = (frames: number, rate: number) => Float32Array;

const RING_FRAMES = 16384;            // worklet ring capacity (~340 ms @ 48 kHz)
const TARGET_AHEAD_S = 0.075;         // keep ~75 ms queued ahead of the playhead
const QUANTUM = 128;

const WORKLET_SRC = `
class EcsOut extends AudioWorkletProcessor {
  constructor() {
    super();
    this.ring = new Float32Array(${RING_FRAMES} * 2);
    this.r = 0; this.n = 0; // read index (frames), frames queued
    this.port.onmessage = (e) => {
      const d = e.data;
      if (d === 'flush') { this.r = 0; this.n = 0; return; }
      const frames = d.length >> 1, cap = ${RING_FRAMES};
      for (let i = 0; i < frames; i++) {
        if (this.n === cap) { this.r = (this.r + 1) % cap; this.n--; } // overflow: drop oldest
        const w = ((this.r + this.n) % cap) * 2;
        this.ring[w] = d[2 * i]; this.ring[w + 1] = d[2 * i + 1];
        this.n++;
      }
    };
  }
  process(_inputs, outputs) {
    const out = outputs[0], L = out[0], R = out[1] || out[0], cap = ${RING_FRAMES};
    for (let i = 0; i < L.length; i++) {
      if (this.n > 0) {
        const k = this.r * 2;
        L[i] = this.ring[k]; R[i] = this.ring[k + 1];
        this.r = (this.r + 1) % cap; this.n--;
      } else { L[i] = 0; R[i] = 0; }
    }
    return true;
  }
}
registerProcessor('ecs-out', EcsOut);
`;

export type AudioState = 'idle' | 'starting' | 'running' | 'suspended' | 'unavailable';

export class AudioOut {
  ctx?: AudioContext;
  mode: 'worklet' | 'script' | 'none' = 'none';
  state: AudioState = 'idle';
  private gain?: GainNode;
  private node?: AudioWorkletNode;
  private proc?: ScriptProcessorNode;
  private sent = 0;          // frames posted to the worklet
  private t0 = 0;            // ctx.currentTime when posting started
  private muted = false;
  private wantRunning = true;

  constructor(private pull: Pull, private onChange: () => void = () => {}) {}

  get rate() { return this.ctx?.sampleRate ?? 0; }
  /** Seconds of audio queued ahead of the playhead (worklet mode). */
  get ahead() {
    if (!this.ctx || this.mode !== 'worklet') return 0;
    return Math.max(0, this.sent / this.ctx.sampleRate - (this.ctx.currentTime - this.t0));
  }

  /** Must be called synchronously from a user-gesture handler (autoplay policies, iOS unlock). */
  start() {
    if (this.ctx) { if (this.wantRunning && this.ctx.state !== 'running') void this.ctx.resume(); return; }
    const AC: typeof AudioContext | undefined = window.AudioContext ?? (window as any).webkitAudioContext;
    if (!AC) { this.set('unavailable'); return; }
    const ctx = this.ctx = new AC({ latencyHint: 'interactive' });
    this.gain = ctx.createGain();
    this.gain.gain.value = this.muted ? 0 : 1;
    this.gain.connect(ctx.destination);
    void ctx.resume();
    ctx.onstatechange = () => this.sync();
    this.set('starting');
    if (ctx.audioWorklet && typeof AudioWorkletNode !== 'undefined') {
      const url = URL.createObjectURL(new Blob([WORKLET_SRC], { type: 'text/javascript' }));
      ctx.audioWorklet.addModule(url).then(() => {
        this.node = new AudioWorkletNode(ctx, 'ecs-out', { numberOfInputs: 0, numberOfOutputs: 1, outputChannelCount: [2] });
        this.node.connect(this.gain!);
        this.mode = 'worklet';
        this.reset();
        this.sync();
      }).catch(err => { console.warn('[audio] worklet failed, using ScriptProcessor', err); this.useScript(); })
        .finally(() => URL.revokeObjectURL(url));
    } else this.useScript();
  }

  private useScript() {
    const ctx = this.ctx!;
    const p = this.proc = ctx.createScriptProcessor(2048, 0, 2);
    p.onaudioprocess = e => {
      const out = e.outputBuffer, n = out.length;
      const L = out.getChannelData(0), R = out.getChannelData(1);
      if (!this.wantRunning) { L.fill(0); R.fill(0); return; }
      const s = this.pull(n, ctx.sampleRate);
      for (let i = 0; i < n; i++) { L[i] = s[2 * i]; R[i] = s[2 * i + 1]; }
    };
    p.connect(this.gain!);
    this.mode = 'script';
    this.sync();
  }

  private reset() {
    this.node?.port.postMessage('flush');
    this.sent = 0;
    this.t0 = this.ctx!.currentTime;
  }

  /** Top up the worklet ring. Call once per animation frame. */
  pump() {
    const ctx = this.ctx;
    if (!ctx || this.mode !== 'worklet' || ctx.state !== 'running') return;
    const rate = ctx.sampleRate;
    const played = (ctx.currentTime - this.t0) * rate;
    let ahead = this.sent - played;
    if (ahead < 0) { this.sent = Math.ceil(played); ahead = 0; } // underrun: ring is empty
    let need = Math.ceil((TARGET_AHEAD_S * rate - ahead) / QUANTUM) * QUANTUM;
    while (need > 0) {
      const n = Math.min(need, 4096);
      const buf = this.pull(n, rate);
      this.node!.port.postMessage(buf, [buf.buffer]);
      this.sent += n; need -= n;
    }
  }

  setMuted(m: boolean) {
    this.muted = m;
    if (this.ctx && this.gain) this.gain.gain.setTargetAtTime(m ? 0 : 1, this.ctx.currentTime, 0.015);
  }

  /** Pause / resume output (tab hidden, game stopped). */
  setRunning(on: boolean) {
    this.wantRunning = on;
    if (!this.ctx) return;
    if (on) void this.ctx.resume(); else void this.ctx.suspend();
  }

  private sync() {
    if (!this.ctx) return;
    const s = this.ctx.state;
    this.set(s === 'running' && this.mode !== 'none' ? 'running' : s === 'running' ? 'starting' : 'suspended');
  }
  private set(s: AudioState) { if (s !== this.state) { this.state = s; this.onChange(); } }
}
