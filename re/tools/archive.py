"""Helpers to iterate the FILES/ECSTATIC archive chunks (OFFSETS table) with fant.py."""
import struct, sys, os
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import fant
ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'work', 'iso')
def load():
    offs = open(os.path.join(ROOT, 'OFFSETS.'), 'rb').read()
    offs = struct.unpack('>%dI' % (len(offs) // 4), offs)
    data = open(os.path.join(ROOT, 'FILES', 'ECSTATIC.'), 'rb').read()
    return offs, data
def chunks(lo, hi):
    offs, data = load()
    for slot in range(lo, hi):
        o = offs[slot]
        if o == 0 or o >= len(data) or data[o:o+4] != b'FANT':
            continue
        yield slot, fant.parse(data, o)
def main_fan():
    d = open(os.path.join(ROOT, 'CODE', 'ECSTATIC.FAN'), 'rb').read()
    return fant.parse(d, 0)
