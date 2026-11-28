/** Image decoders: "mhwanh" palettised RAW stills and the RLE/delta packed backdrop views. */
export interface Indexed { width: number; height: number; pixels: Uint8Array; palette: Uint8Array; }

export function isMhwanh(b: Uint8Array) {
  return b.length > 800 && b[0] === 0x6d && b[1] === 0x68 && b[2] === 0x77 && b[3] === 0x61 && b[4] === 0x6e && b[5] === 0x68;
}

/** "mhwanh" – 32 byte header (BE width/height at 8/10), 768 byte RGB palette, 8-bit pixels. */
export function decodeMhwanh(b: Uint8Array): Indexed {
  const width = (b[8] << 8) | b[9];
  const height = (b[10] << 8) | b[11];
  return { width, height, palette: b.subarray(32, 800), pixels: b.subarray(800, 800 + width * height) };
}

export interface View {
  width: 320; height: 200;
  colour: Uint8Array;       // 64000 palette indices
  depth: Uint16Array;       // 64000 depth words
  colourBytes: number; depthBytes: number; tailBytes: number;
}

/** Colour plane: control byte = (count<<2)|mode. 0: 4-bit signed deltas, 2: literals, 1/3: run. */
function unpack8(b: Uint8Array, p: number, end: number, out: Uint8Array) {
  let o = 0, last = 0;
  while (p < end && o < out.length) {
    const c = b[p++];
    let n = c >> 2;
    const mode = c & 3;
    if (n === 0) break;
    if (mode === 0) {
      while (n > 0) {
        const v = b[p++];
        let d = v & 15; if (d & 8) d -= 16;
        last = (last + d) & 255; out[o++] = last; n--;
        if (n === 0) break;
        d = v >> 4; if (d & 8) d -= 16;
        last = (last + d) & 255; out[o++] = last; n--;
      }
    } else if (mode === 2) {
      for (let i = 0; i < n; i++) out[o++] = last = b[p++];
    } else {
      last = b[p++];
      out.fill(last, o, o + n); o += n;
    }
  }
  return o;
}

/** Depth plane: same idea on 16-bit words (stored >>2). 0: nibble deltas, 1: byte deltas, 2: literals, 3: run. */
function unpack16(b: Uint8Array, p: number, end: number, out: Uint16Array) {
  let o = 0, last = 0;
  while (p < end && o < out.length) {
    const c = b[p++];
    let n = c >> 2;
    const mode = c & 3;
    if (n === 0) break;
    if (mode === 0) {
      while (n > 0) {
        const v = b[p++];
        let d = v & 15; if (d & 8) d -= 16;
        last = (last + (d << 2)) & 0xffff; out[o++] = last; n--;
        if (n === 0) break;
        d = v >> 4; if (d & 8) d -= 16;
        last = (last + (d << 2)) & 0xffff; out[o++] = last; n--;
      }
    } else if (mode === 1) {
      for (let i = 0; i < n; i++) {
        let d = b[p++]; if (d & 0x80) d -= 256;
        last = (last + (d << 2)) & 0xffff; out[o++] = last;
      }
    } else if (mode === 2) {
      for (let i = 0; i < n; i++) { last = ((b[p] | (b[p + 1] << 8)) << 2) & 0xffff; p += 2; out[o++] = last; }
    } else {
      last = ((b[p] | (b[p + 1] << 8)) << 2) & 0xffff; p += 2;
      out.fill(last, o, o + n); o += n;
    }
  }
  return o;
}

export function decodeView(b: Uint8Array): View {
  const dv = new DataView(b.buffer, b.byteOffset, b.byteLength);
  const la = dv.getUint32(2, true), lb = dv.getUint32(6, true);
  const colour = new Uint8Array(64000);
  const depth = new Uint16Array(64000);
  unpack8(b, 10, 10 + la, colour);
  unpack16(b, 10 + la, 10 + la + lb, depth);
  return { width: 320, height: 200, colour, depth, colourBytes: la, depthBytes: lb, tailBytes: b.length - 10 - la - lb };
}

export function indexedToImageData(pixels: Uint8Array, palette: Uint8Array, width: number, height: number): ImageData {
  const img = new ImageData(width, height);
  const d = new Uint32Array(img.data.buffer);
  const lut = new Uint32Array(256);
  for (let i = 0; i < 256; i++) lut[i] = 0xff000000 | (palette[i * 3 + 2] << 16) | (palette[i * 3 + 1] << 8) | palette[i * 3];
  for (let i = 0; i < d.length; i++) d[i] = lut[pixels[i]];
  return img;
}

/** Perceptual "turbo-ish" ramp for depth display. */
export function depthToImageData(depth: Uint16Array, width: number, height: number, mode: 'grey' | 'heat' = 'heat'): ImageData {
  let min = 65535, max = 0;
  for (let i = 0; i < depth.length; i++) { const v = depth[i]; if (v === 0 || v === 0xffff) continue; if (v < min) min = v; if (v > max) max = v; }
  if (max <= min) { min = 0; max = 65535; }
  const img = new ImageData(width, height);
  const d = img.data;
  for (let i = 0; i < depth.length; i++) {
    const t = Math.min(1, Math.max(0, (depth[i] - min) / (max - min)));
    let r: number, g: number, b: number;
    if (mode === 'grey') { r = g = b = 255 * (1 - t); }
    else {
      // near = warm, far = cold
      const u = 1 - t;
      r = 255 * Math.min(1, Math.max(0, 1.6 * u - 0.25 + 0.25 * Math.sin(u * 9)));
      g = 255 * Math.min(1, Math.max(0, Math.sin(u * Math.PI) * 0.85 + 0.1 * u));
      b = 255 * Math.min(1, Math.max(0, 0.35 + 0.9 * (0.6 - u)));
    }
    d[i * 4] = r; d[i * 4 + 1] = g; d[i * 4 + 2] = b; d[i * 4 + 3] = 255;
  }
  return img;
}
