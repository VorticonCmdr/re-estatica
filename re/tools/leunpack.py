#!/usr/bin/env python3
"""Unpack a DOS4GW "LE" executable into a flat 32-bit image with fixups applied.

usage: python3 -I leunpack.py ECST8MEG.EXE out_prefix

Writes:
  <out>.bin   flat image covering all objects, starting at the lowest object reloc base
  <out>.txt   object table / entry point summary (base, size, flags of each object)
Each object is placed at its own "reloc base" from the object table (Watcom: code 0x10000,
data follows page-aligned), so addresses in the image are the linker's addresses.
All internal 32-bit offset fixups (type 7) and 32-bit relative (8) are applied against those
bases; 16-bit selector fixups (type 2) are left as-is and listed.
"""
import struct, sys

exe = open(sys.argv[1], 'rb').read()
out = sys.argv[2]
le = struct.unpack_from('<I', exe, 0x3c)[0]
assert exe[le:le + 2] == b'LE', 'not LE'
H = lambda o, f='<I': struct.unpack_from(f, exe, le + o)[0]
page_size = H(0x28); last_page = H(0x2c)
npages = H(0x14)
eip_obj, eip = H(0x18), H(0x1c)
esp_obj, esp = H(0x20), H(0x24)
obj_tab, nobj = H(0x40), H(0x44)
page_map = H(0x48)
fixpage = H(0x68); fixrec = H(0x6c)
data_pages = H(0x80)

objs = []
for i in range(nobj):
    vs, base, fl, pmi, pc, _ = struct.unpack_from('<6I', exe, le + obj_tab + i * 24)
    objs.append(dict(vsize=vs, base=base, flags=fl, pmi=pmi, pc=pc))

def page_file_off(p):  # p is 1-based logical page number from page map
    e = exe[le + page_map + (p - 1) * 4: le + page_map + (p - 1) * 4 + 4]
    num = (e[0] << 16) | (e[1] << 8) | e[2]
    return data_pages + (num - 1) * page_size, e[3]

lo = min(o['base'] for o in objs)
hi = max(o['base'] + ((o['vsize'] + page_size - 1) // page_size) * page_size for o in objs)
img = bytearray(hi - lo)
for o in objs:
    for k in range(o['pc']):
        p = o['pmi'] + k
        off, fl = page_file_off(p)
        size = last_page if p == npages else page_size
        dst = o['base'] - lo + k * page_size
        img[dst:dst + size] = exe[off:off + size]

sel_fix = []
counts = {}
for oi, o in enumerate(objs):
    for k in range(o['pc']):
        p = o['pmi'] + k
        a = H(fixpage + (p - 1) * 4); b = H(fixpage + p * 4)
        r = le + fixrec + a; end = le + fixrec + b
        page_va = o['base'] + k * page_size
        while r < end:
            st = exe[r]; fl = exe[r + 1]; r += 2
            if st & 0x20:
                cnt = exe[r]; r += 1; srcs = None
            else:
                srcs = [struct.unpack_from('<h', exe, r)[0]]; r += 2
            assert fl & 3 == 0, f'non-internal fixup {fl:#x}'
            if fl & 0x40:
                tobj = struct.unpack_from('<H', exe, r)[0]; r += 2
            else:
                tobj = exe[r]; r += 1
            typ = st & 0xf
            if typ == 2:
                toff = 0
            elif fl & 0x10:
                toff = struct.unpack_from('<I', exe, r)[0]; r += 4
            else:
                toff = struct.unpack_from('<H', exe, r)[0]; r += 2
            if srcs is None:
                srcs = list(struct.unpack_from('<%dh' % cnt, exe, r)); r += 2 * cnt
            tgt = objs[tobj - 1]['base'] + toff
            for s in srcs:
                va = page_va + s
                d = va - lo
                counts[typ] = counts.get(typ, 0) + 1
                if d < 0 or d + 4 > len(img):
                    continue
                if typ == 7:
                    struct.pack_into('<I', img, d, tgt & 0xffffffff)
                elif typ == 8:
                    struct.pack_into('<i', img, d, tgt - (va + 4))
                elif typ == 5:
                    struct.pack_into('<H', img, d, tgt & 0xffff)
                elif typ == 6:
                    struct.pack_into('<IH', img, d, tgt & 0xffffffff, tobj)
                elif typ == 2:
                    sel_fix.append((va, tobj))
                    struct.pack_into('<H', img, d, tobj)
                else:
                    raise SystemExit(f'unhandled fixup type {typ}')

open(out + '.bin', 'wb').write(img)
with open(out + '.txt', 'w') as f:
    f.write(f'image base {lo:#x} size {len(img):#x}\n')
    for i, o in enumerate(objs):
        f.write(f"object {i+1}: base {o['base']:#x} vsize {o['vsize']:#x} flags {o['flags']:#x} pages {o['pc']} (map idx {o['pmi']})\n")
    f.write(f'entry {eip_obj}:{eip:#x} -> {objs[eip_obj-1]["base"]+eip:#x}\n')
    f.write(f'stack {esp_obj}:{esp:#x} -> {objs[esp_obj-1]["base"]+esp:#x}\n')
    f.write(f'fixup counts by type: {counts}\n')
    f.write(f'selector fixups: {len(sel_fix)} {[hex(v) for v,_ in sel_fix[:20]]}\n')
print(open(out + '.txt').read())
