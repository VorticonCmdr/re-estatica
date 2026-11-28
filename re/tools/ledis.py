#!/usr/bin/env python3
"""Disassemble the flat ECST8MEG image. usage: dis.py ADDR [END|+N]   (hex addresses)
Annotates string references and named symbols from re/work/syms.txt ("addr name" lines)."""
import sys, struct, re, os
from capstone import Cs, CS_ARCH_X86, CS_MODE_32
here = os.path.dirname(os.path.abspath(__file__))
W = os.path.join(here, '..', 'work')
img = open(os.path.join(W, 'ecst8.bin'), 'rb').read(); base = 0x10000
syms = {}
for fn in ('syms.txt',):
    p = os.path.join(W, fn)
    if os.path.exists(p):
        for l in open(p):
            l = l.split('#')[0].split()
            if len(l) >= 2: syms[int(l[0], 16)] = l[1]
def cstr(va):
    o = va - base
    if not (0x30000 <= o < 0x40000): return None
    e = img.find(b'\0', o, o + 80)
    s = img[o:e]
    if e > o + 2 and all(32 <= c < 127 or c in (9, 10) for c in s): return s.decode()
md = Cs(CS_ARCH_X86, CS_MODE_32); md.skipdata = True
a = int(sys.argv[1], 16)
if len(sys.argv) > 2:
    e = sys.argv[2]; end = a + int(e[1:], 16) if e.startswith('+') else int(e, 16)
else: end = a + 0x200
stop_ret = len(sys.argv) <= 2
for ins in md.disasm(img[a - base:end - base], a):
    ann = []
    for m in re.finditer(r'0x[0-9a-f]+', ins.op_str):
        v = int(m.group(), 16)
        if v in syms: ann.append(syms[v])
        s = cstr(v)
        if s: ann.append(repr(s))
    if ins.address in syms: print(f'\n{syms[ins.address]}:')
    print(f'{ins.address:06x}  {ins.mnemonic:6s} {ins.op_str:40s} {" ".join(ann)}')
    if stop_ret and ins.mnemonic == 'ret': break
