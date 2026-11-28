#!/usr/bin/env python3
"""Sparse live-memory image from saved DOSBox-MCP batch_execute results (rev 4).

usage:
  livemem.py pack OUT.npz RESULT.txt [RESULT.txt ...]   -> merges every mem_read result (addr,data) into OUT (a .pkl)
  livemem.py world IMG.pkl                               -> decodes the world thing list, scenes in play, globals
Addresses in the image are DOSBox linear; DATA VA = linear - 0x19EFA0 (see 00-setup.md)."""
import sys, json, base64, struct, pickle
D = 0x19EFA0

def load_results(path):
    t = open(path).read()
    j = json.loads(t)
    if isinstance(j, list):
        j = json.loads(j[0]['text'])
    out = []
    for r in j.get('results', [j]):
        if r.get('op', 'mem_read') == 'mem_read' and 'data' in r:
            out.append((r['addr'], base64.b64decode(r['data'])))
    return out

class Mem:
    def __init__(self, chunks): self.chunks = sorted(chunks)
    def get(self, a, n):
        for base, d in self.chunks:
            if base <= a and a + n <= base + len(d):
                return d[a - base:a - base + n]
        raise KeyError(hex(a))
    def u32(self, va): return struct.unpack('<I', self.get(va + D, 4))[0]
    def i16(self, va, n=1):
        v = struct.unpack('<%dh' % n, self.get(va + D, 2 * n)); return v if n > 1 else v[0]
    def u16(self, va): return struct.unpack('<H', self.get(va + D, 2))[0]
    def lin_u32(self, a): return struct.unpack('<I', self.get(a, 4))[0]

def thing_line(m, p):
    va = p - D
    g = lambda o, n=1: m.i16(va + o, n)
    u = lambda o: m.u16(va + o)
    ai = m.lin_u32(p + 0xa0)
    afl = u(0xac)
    scene = m.lin_u32(p + 0x128)
    hold = []
    try:
        parts = m.lin_u32(p + 0x54)
        for k in (0, 1):
            pp = m.lin_u32(parts + 4 * k)
            if pp:
                h = m.lin_u32(pp + 0x138)
                hold.append(m.i16(h - D) if h else -1)
    except KeyError:
        pass
    sid = -1
    if scene:
        try: sid = m.i16(scene - D)
        except KeyError: pass
    return ('id %3d flags %04x mode %2d pos %s ang %s slot %4d ai %06x dur %4d t %5d aflags %04x hp %d/%d e2 %d e4 %d '
            'ea %d holder %x rep %d scene %d hands %s 132=%d 134=%d 92=%d R94=%d known=%x' % (
        g(0), u(2), g(0x7c), g(0x7e, 3), tuple(hex(x & 0xffff) for x in g(0x8a, 3)), g(0x90), ai, u(0xa4), u(0xa6), afl,
        g(0xe6), g(0xe8), g(0xe2), g(0xe4), g(0xea), m.lin_u32(p + 0xec), g(0x11c), sid, hold, g(0x132), g(0x134), g(0x92), g(0x94), m.u16(0xc7e64 + 2 * g(0))))

def main():
    if sys.argv[1] == 'pack':
        chunks = []
        for f in sys.argv[3:]:
            chunks += load_results(f)
        pickle.dump(chunks, open(sys.argv[2], 'wb'))
        print(len(chunks), 'chunks', sum(len(d) for _, d in chunks), 'bytes')
        return
    m = Mem(pickle.load(open(sys.argv[2], 'rb')))
    hero = m.u32(0x452a4)
    print('hero %x view %d ticks %d page %d female %d control %d' % (hero, m.i16(0xcc234), m.u32(0x47b60),
          m.get(0x450c8 + D, 1)[0], m.u32(0x45304), m.i16(0x451c4)))
    p = m.u32(0xb86ec)
    while p:
        print(('H ' if p == hero else '  ') + thing_line(m, p))
        p = m.lin_u32(p + 0x4c)
    s = m.u32(0xb86c0)
    while s:
        sid = m.i16(s - D)
        print('playing scene %d cam %d end %d during %d state %x' % (sid, m.i16(s - D + 2), m.i16(s - D + 0x98),
              m.i16(s - D + 0x9a), m.u16(0xc8a1c + 2 * sid)))
        s = m.lin_u32(s + 0x9c)

if __name__ == '__main__':
    main()
