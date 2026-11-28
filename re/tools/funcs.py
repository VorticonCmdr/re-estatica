#!/usr/bin/env python3
"""Find Watcom function starts in the flat image: 'push imm; call __CHK(0x35137)' prologues,
plus direct call targets. Prints addr, kind, number of callers."""
import struct, sys
img = open(sys.argv[1], 'rb').read(); base = 0x10000; CHK = 0x35137
code = img[:0x2d013]
starts = {}
for j in range(len(code) - 10):
    if code[j] == 0x68 and code[j + 5] == 0xe8:
        t = base + j + 10 + struct.unpack_from('<i', code, j + 6)[0]
        if t == CHK: starts[base + j] = 'chk'
    if code[j] == 0x6a and code[j + 2] == 0xe8:
        t = base + j + 7 + struct.unpack_from('<i', code, j + 3)[0]
        if t == CHK: starts[base + j] = 'chk'
callers = {}
for j in range(len(code) - 5):
    if code[j] == 0xe8:
        t = base + j + 5 + struct.unpack_from('<i', code, j + 1)[0]
        if base <= t < base + len(code): callers.setdefault(t, []).append(base + j)
for t in callers:
    if t not in starts and len(callers[t]) >= 2: starts[t] = 'call'
for a in sorted(starts):
    print(f'{a:06x} {starts[a]} {len(callers.get(a, []))}')
