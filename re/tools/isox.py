import sys, os, struct
iso, out = sys.argv[1], sys.argv[2]
f = open(iso,'rb')
def rd(lba, size):
    f.seek(lba*2048); return f.read(size)
def walk(lba, size, path):
    d = rd(lba, size); i = 0
    while i < len(d):
        l = d[i]
        if l == 0:
            i = (i//2048+1)*2048; continue
        ext, = struct.unpack_from('<I', d, i+2); sz, = struct.unpack_from('<I', d, i+10)
        flags = d[i+25]; nl = d[i+32]; name = d[i+33:i+33+nl]
        i += l
        if name in (b'\0', b'\1'): continue
        name = name.decode('latin1').split(';')[0]
        p = os.path.join(path, name)
        if flags & 2:
            os.makedirs(os.path.join(out,p), exist_ok=True); walk(ext, sz, p)
        else:
            print(f'{sz:10d} {ext:7d} {p}')
            open(os.path.join(out,p),'wb').write(rd(ext, sz))
f.seek(0x8000+156); r = f.read(34)
walk(struct.unpack_from('<I', r, 2)[0], struct.unpack_from('<I', r, 10)[0], '')
