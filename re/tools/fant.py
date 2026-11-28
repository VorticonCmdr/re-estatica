import struct, sys
EV="NO_EVENT ROTATE OFFSET COLOUR VECTOR1 VECTOR2 VECTOR3 ADD_PART ADD_THING TYPE ADD_PART_TO_THING PSEUDO_ACTION PSEUDO_KEY DISP_PNT FLAGS MOVE_ACT RAND_ACT RAND_INFO ROTATE_THING MOVE_THING START_POSITION THING_FLAGS SCRIPT_MOVE SCRIPT_TURN SPAWN_ACTION PSEUDO_SCENE PSEUDO_SCRIPT NEXT_SCENE ANCHOR_PART LOOSEN_JOINT UNLOOSEN_JOINT POSITION 2_PART_LIMB FIX_PART UNFIX_PART UNMAKE_LIMB REORIENT_THING PSEUDO_ADJUNCT PSEUDO_ADJUNCT_2 ABSOLUTE_POS ABSOLUTE_ROT ADD_POINT OFFSET_POINT ADD_TRIANGLE COLOUR_TRIANGLE TRIANGLE_FLAGS INTERACT PSEUDO_ACTION_2 POINT_TO_POINT HELD_OFFSET HELD_ROTATE BACKGROUND PSEUDO_SCENE_2 PSEUDO_REP REP_ENTRY ACTOR_REP DEF_ROTATE DEF_OFFSET DEF_VECTOR1 DEF_VECTOR2 DEF_COLOUR DEF_FLAGS DEF_POSITION CUT_PART HELD_OFF_LEFT HELD_ROT_LEFT THING_CODE".split()
class R:
    def __init__(s,d,p=0): s.d=d; s.p=p
    def be16(s): v,=struct.unpack_from('>h',s.d,s.p); s.p+=2; return v
    def le16(s): v,=struct.unpack_from('<h',s.d,s.p); s.p+=2; return v
    def u8(s): v=s.d[s.p]; s.p+=1; return v
    def names(s):
        out=[]
        while s.d[s.p]!=0:
            e=s.d.index(b'\0',s.p); out.append(s.d[s.p:e].decode('latin1')); s.p=e+1
        s.p+=1; return out
    def events(s):
        out=[]
        while True:
            t,i,a,b,c=struct.unpack_from('>5h',s.d,s.p); s.p+=10
            ex=None
            if t==27 and i!=0:
                e=s.d.index(b'\0',s.p); ex=s.d[s.p:e]; s.p=e+1
            if t==0: break
            out.append((t,i,a,b,c,ex))
        return out
def parse(d,p=0):
    r=R(d,p); f={}
    assert d[p:p+4]==b'FANT',d[p:p+8]; r.p+=4
    f['ver']=r.be16(); f['skip']=r.be16(); r.p+=26
    if f['skip']==0:
        for k in 'part actor action scene point tri code rep sound maparea'.split(): f[k+'names']=r.names()
    f['action']=r.events(); f['actor']=r.events(); f['scene']=r.events()
    n=r.be16(); codes=[]
    for _ in range(n):
        idx=r.be16(); toks=[]
        while True:
            t=r.be16()&0xffff
            if t==0: break
            toks.append(t)
            if t&0xf000==0xe000:
                l=((t&0xfff)+1)//2*2
                toks.append(d[r.p:r.p+l]); r.p+=l
        nl=r.be16(); lines=[]
        for _ in range(nl):
            e=d.index(b'\0',r.p); lines.append(d[r.p:e].decode('latin1')); r.p=e+1
        codes.append((idx,toks,lines))
    f['codes']=codes
    f['rep']=r.events()
    snd=[]
    while r.u8():
        idx=r.le16(); fl=r.le16()&0xffff; u1=r.le16(); ln,=struct.unpack_from('<i',d,r.p); r.p+=4; u=r.le16()
        snd.append((idx,fl,u1,ln,u,r.p)); r.p+=ln
    f['sounds']=snd
    f['skipfield']=r.be16()
    f['end']=r.p
    if f['skipfield']:
        f['sectormap_off']=r.p; r.p+=128*128*2
        n,=struct.unpack_from('>i',d,r.p); r.p+=4; f['nsections']=n; f['sections_off']=r.p; r.p+=n*10
        nc=r.le16(); f['cams']=[struct.unpack_from('<7h',d,r.p+i*14) for i in range(nc)]; r.p+=nc*14
        ma=[]
        while r.u8():
            idx=r.le16(); nv=r.le16(); ma.append((idx,[r.le16() for _ in range(min(nv,10))]))
        f['mapareas']=ma
        f['end']=r.p
    return f
def fmt(ev): return ' '.join(f"{EV[t] if 0<=t<len(EV) else t}[{i}]({a},{b},{c}){' '+repr(ex) if ex else ''}" for t,i,a,b,c,ex in ev)
if __name__=='__main__':
    d=open(sys.argv[1],'rb').read()
    f=parse(d)
    for k,v in f.items():
        if k.endswith('names'): print(k,len(v),v[:12])
        elif isinstance(v,list): print(k,len(v),str(v[:6])[:600])
        else: print(k,v)
    print('filelen',len(d))
