/** Minimal ISO-9660 reader – just enough to walk the Ecstatica CD image in the browser. */
export interface IsoEntry {
  path: string;      // e.g. "VIEWS/0002.RAW"
  name: string;
  dir: boolean;
  offset: number;    // byte offset inside the image
  size: number;
}

export class Iso {
  readonly entries: IsoEntry[] = [];
  private byPath = new Map<string, IsoEntry>();
  volumeId = '';

  constructor(readonly bytes: Uint8Array) {
    const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const pvd = 16 * 2048;
    if (bytes.length < pvd + 2048 || ascii(bytes, pvd + 1, 5) !== 'CD001') {
      throw new Error('Not an ISO-9660 image (missing CD001 signature)');
    }
    this.volumeId = ascii(bytes, pvd + 40, 32).replace(/[^\x21-\x7e]+/g, ' ').trim();
    const root = pvd + 156;
    this.walk(dv, dv.getUint32(root + 2, true), dv.getUint32(root + 10, true), '');
    this.entries.sort((a, b) => a.path.localeCompare(b.path));
  }

  private walk(dv: DataView, lba: number, size: number, prefix: string) {
    const start = lba * 2048;
    let i = 0;
    while (i < size) {
      const len = this.bytes[start + i];
      if (len === 0) { i = (Math.floor(i / 2048) + 1) * 2048; continue; }
      const p = start + i;
      const ext = dv.getUint32(p + 2, true);
      const sz = dv.getUint32(p + 10, true);
      const flags = this.bytes[p + 25];
      const nl = this.bytes[p + 32];
      i += len;
      if (nl === 1 && this.bytes[p + 33] <= 1) continue; // "." and ".."
      let name = ascii(this.bytes, p + 33, nl).split(';')[0];
      if (name.endsWith('.')) name = name.slice(0, -1);
      const path = prefix + name;
      const dir = (flags & 2) !== 0;
      const e: IsoEntry = { path, name, dir, offset: ext * 2048, size: sz };
      this.entries.push(e);
      this.byPath.set(path.toUpperCase(), e);
      if (dir) this.walk(dv, ext, sz, path + '/');
    }
  }

  has(path: string) { return this.byPath.has(path.toUpperCase()); }
  entry(path: string) { return this.byPath.get(path.toUpperCase()); }

  /** Zero-copy view of a file. */
  file(path: string): Uint8Array {
    const e = this.byPath.get(path.toUpperCase());
    if (!e || e.dir) throw new Error(`File not found in image: ${path}`);
    return this.bytes.subarray(e.offset, e.offset + e.size);
  }

  list(dirPath: string): IsoEntry[] {
    const pre = dirPath ? dirPath.toUpperCase() + '/' : '';
    return this.entries.filter(e => e.path.toUpperCase().startsWith(pre) && !e.path.slice(pre.length).includes('/'));
  }
}

export function ascii(b: Uint8Array, off: number, len: number): string {
  let s = '';
  for (let i = 0; i < len; i++) s += String.fromCharCode(b[off + i]);
  return s;
}
