"""Decode a live thing record (base64 of >=0x140 bytes read at the thing pointer). usage: thing.py B64"""
import sys, base64, struct
b = base64.b64decode(sys.argv[1])
h = lambda o, n=3, f='h': struct.unpack_from('<%d%s' % (n, f), b, o)
print('id', h(0,1), 'flags %04x' % h(2,1,'H'), 'state(+7c)', h(0x7c,1), 'pos', h(0x7e), 'ang(x,y,z) %s' % [hex(a) for a in h(0x8a,3,'H')],
      'slot', h(0x90,1), 'action* %x' % h(0xa0,1,'I'), 'dur', h(0xa4,1,'H'), 't', h(0xa6,1,'H'), 'aflags %04x' % h(0xac,1,'H'),
      'hp', h(0xe6,1), 'maxhp', h(0xe8,1), 'timer(e2)', h(0xe2,1), 'rep', h(0x11c,1), 'lastMove', h(0x2c), 'lastRot', h(0x26))
