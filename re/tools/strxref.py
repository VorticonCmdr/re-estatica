#!/usr/bin/env python3
"""List printable strings in the DATA object of the flat image together with code addresses
that reference them (imm32 / disp32 equal to the string address). usage: strxref.py flat.bin"""
import sys, struct, re
img = open(sys.argv[1], 'rb').read(); base = 0x10000
code = img[:0x2d013]
refs = {}
for j in range(len(code) - 3):
    v = struct.unpack_from('<I', code, j)[0]
    if 0x40000 <= v < 0x48000: refs.setdefault(v, []).append(base + j)
data = img[0x30000:0x38000]
for m in re.finditer(rb'[\x20-\x7e\t\n\r]{4,}\x00', data):
    va = 0x40000 + m.start()
    r = refs.get(va, [])
    print(f'{va:#07x} {",".join(hex(x) for x in r[:6]):40s} {m.group()[:-1].decode()!r}')
