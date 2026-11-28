#!/usr/bin/env python3
"""Render a Mode-X page from a saved batch_execute result that read the 4 planes (48000 bytes each, plane 0..3 in
order) plus a 768-byte 6-bit palette (base64 string or file). usage: vramshot.py RESULT.txt PAGE PAL_B64_OR_FILE OUT.png
PAGE = 0/1/2 (plane offset PAGE*0x4b00). Writes also OUT.raw (64000 palette indices)."""
import sys, json, base64, zlib, struct, os
j = json.loads(open(sys.argv[1]).read())
if isinstance(j, list): j = json.loads(j[0]['text'])
planes = [base64.b64decode(r['data']) for r in j['results'] if r.get('op') == 'mem_read' and len(base64.b64decode(r['data'])) == 48000]
assert len(planes) == 4, len(planes)
page = int(sys.argv[2]) * 0x4b00
pal = sys.argv[3]
pal = open(pal, 'rb').read() if os.path.exists(pal) else base64.b64decode(pal)
idx = bytearray(64000)
for y in range(200):
    for x in range(320):
        idx[y * 320 + x] = planes[x & 3][page + y * 80 + (x >> 2)]
open(sys.argv[4][:-4] + '.raw', 'wb').write(idx)
rows = b''.join(b'\0' + bytes(c for i in idx[y*320:(y+1)*320] for c in (pal[3*i]*255//63, pal[3*i+1]*255//63, pal[3*i+2]*255//63)) for y in range(200))
def chunk(t, d): return struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d) & 0xffffffff)
open(sys.argv[4], 'wb').write(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', 320, 200, 8, 2, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(rows, 9)) + chunk(b'IEND', b''))
