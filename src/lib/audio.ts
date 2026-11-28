/** Tiny audio helpers: one shared AudioContext, PCM → AudioBuffer, WAV export. */
let ctx: AudioContext | undefined;
export function audio(): AudioContext {
  if (!ctx) ctx = new AudioContext();
  if (ctx.state === 'suspended') void ctx.resume();
  return ctx;
}

export function pcmToBuffer(pcm: Int8Array, rate: number): AudioBuffer {
  const ac = audio();
  const buf = ac.createBuffer(1, Math.max(1, pcm.length), rate);
  const ch = buf.getChannelData(0);
  for (let i = 0; i < pcm.length; i++) ch[i] = pcm[i] / 128;
  return buf;
}

export function wavFromPcm8(pcm: Int8Array, rate: number): Blob {
  const out = new Uint8Array(44 + pcm.length);
  const dv = new DataView(out.buffer);
  const w = (o: number, s: string) => { for (let i = 0; i < s.length; i++) out[o + i] = s.charCodeAt(i); };
  w(0, 'RIFF'); dv.setUint32(4, 36 + pcm.length, true); w(8, 'WAVEfmt ');
  dv.setUint32(16, 16, true); dv.setUint16(20, 1, true); dv.setUint16(22, 1, true);
  dv.setUint32(24, rate, true); dv.setUint32(28, rate, true); dv.setUint16(32, 1, true); dv.setUint16(34, 8, true);
  w(36, 'data'); dv.setUint32(40, pcm.length, true);
  for (let i = 0; i < pcm.length; i++) out[44 + i] = pcm[i] + 128;   // WAV 8-bit is unsigned
  return new Blob([out], { type: 'audio/wav' });
}

export function wavFromFloat(samples: Float32Array, rate: number): Blob {
  const out = new Uint8Array(44 + samples.length * 2);
  const dv = new DataView(out.buffer);
  const w = (o: number, s: string) => { for (let i = 0; i < s.length; i++) out[o + i] = s.charCodeAt(i); };
  w(0, 'RIFF'); dv.setUint32(4, 36 + samples.length * 2, true); w(8, 'WAVEfmt ');
  dv.setUint32(16, 16, true); dv.setUint16(20, 1, true); dv.setUint16(22, 1, true);
  dv.setUint32(24, rate, true); dv.setUint32(28, rate * 2, true); dv.setUint16(32, 2, true); dv.setUint16(34, 16, true);
  w(36, 'data'); dv.setUint32(40, samples.length * 2, true);
  for (let i = 0; i < samples.length; i++) dv.setInt16(44 + i * 2, Math.max(-1, Math.min(1, samples[i])) * 32767, true);
  return new Blob([out], { type: 'audio/wav' });
}

export function wavFromStereo(left: Float32Array, right: Float32Array, rate: number): Blob {
  const n = left.length;
  const out = new Uint8Array(44 + n * 4);
  const dv = new DataView(out.buffer);
  const w = (o: number, s: string) => { for (let i = 0; i < s.length; i++) out[o + i] = s.charCodeAt(i); };
  w(0, 'RIFF'); dv.setUint32(4, 36 + n * 4, true); w(8, 'WAVEfmt ');
  dv.setUint32(16, 16, true); dv.setUint16(20, 1, true); dv.setUint16(22, 2, true);
  dv.setUint32(24, rate, true); dv.setUint32(28, rate * 4, true); dv.setUint16(32, 4, true); dv.setUint16(34, 16, true);
  w(36, 'data'); dv.setUint32(40, n * 4, true);
  for (let i = 0; i < n; i++) {
    dv.setInt16(44 + i * 4, Math.max(-1, Math.min(1, left[i])) * 32767, true);
    dv.setInt16(46 + i * 4, Math.max(-1, Math.min(1, right[i])) * 32767, true);
  }
  return new Blob([out], { type: 'audio/wav' });
}

/** A single "now playing" voice so that browsing never stacks sounds. */
export class Player {
  private src?: AudioBufferSourceNode;
  private startedAt = 0;
  private offset = 0;
  buffer?: AudioBuffer;
  loop = false;
  onend?: () => void;

  get playing() { return !!this.src; }
  get position() {
    if (!this.buffer) return 0;
    if (!this.src) return this.offset;
    const t = this.offset + (audio().currentTime - this.startedAt);
    return this.loop ? t % this.buffer.duration : Math.min(t, this.buffer.duration);
  }
  play(from = 0) {
    if (!this.buffer) return;
    this.stop();
    const ac = audio();
    const src = ac.createBufferSource();
    src.buffer = this.buffer; src.loop = this.loop;
    src.connect(ac.destination);
    this.offset = Math.max(0, Math.min(from, this.buffer.duration - 0.001));
    this.startedAt = ac.currentTime;
    src.onended = () => { if (this.src === src) { this.src = undefined; this.offset = 0; this.onend?.(); } };
    src.start(0, this.offset);
    this.src = src;
  }
  pause() { const p = this.position; this.stop(); this.offset = p; }
  stop() {
    const s = this.src;
    this.src = undefined; this.offset = 0;
    if (s) { s.onended = null; try { s.stop(); } catch { /* already stopped */ } }
  }
}
