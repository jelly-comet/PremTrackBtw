"""The throws the app's finder ships with (crates/cli/line-ups): app.py MAP OUTDIR [throws a place]

Unlike pick.py's lists this one may be shipped: which throws are kept goes by
weights learned only from demos with a clear licence (`learn.py --app`), and no
player's own throws are added or marked. The throws come from the search
(`examples/find.rs`), the names and closed views from the map.

The file, all little-endian and packed with zstd: "LUP1", the checksum of the
map's shapes, the names of places (a count, then each with its length), the
standing places, and for smokes, flashes and fires each a column at a time."""
import sys,os,struct,subprocess,numpy as np
from common import *
m,out=sys.argv[1:3]
MOST={'smoke':21,'flash':12,'fire':15}   # a landing place, as on the page
if __name__=='__main__':
    parts=[];spots={};names={'-':0};nm=lambda s:names.setdefault(s,len(names))
    for kind in KINDS:
        F=Found(m,kind);k,score=choose(F,m,kind,MOST[kind],f'weights-app-{kind}.json');score=score[k]-np.median(score[k]);A=F.raw[k];S=F.spot(k);E=F.end[k]
        if '--measure' in sys.argv:
            G=known(real(m,kind));print(m,kind,len(k),'kept, development known held: %d of %d'%(holds(F,k,G).sum(),len(G)),flush=True)
        ln=tool(m,'names',E);C,own=does(m,kind,E,S[:,:3])
        parts.append((A,S,[nm(x) for x in ln],own,C,np.clip(np.round(score*10),-127,127).astype('i1')))
        del F
    P=np.unique(np.concatenate([p[1] for p in parts]).round(2),axis=0);sn=[nm(x) for x in tool(m,'names',P[:,:3])]
    at={tuple(p):i for i,p in enumerate(P)}
    body=[struct.pack('<I',len(P)),*(np.round(P[:,c]*100).astype('<i4').tobytes() for c in range(3)),P[:,3].astype('u1').tobytes(),bytes(sn)]
    for A,S,ln,own,C,score in parts:
        s=np.array([at[tuple(p)] for p in S.round(2)]);o=np.lexsort((A['pitch'],A['yaw'],A['way'],s));A=A[o]
        pick=lambda v:[v[i] for i in o]
        views=[[(int(t.split(':')[0]),*(nm(p) for p in t.split(':')[1:])) for t in c] for c in pick(C)];flat=[t for c in views for t in c]
        body+=[struct.pack('<I',len(A)),s[o].astype('<u2').tobytes(),A['way'].astype('u1').tobytes(),(np.round(A['yaw'].astype(float)*100).astype(int)%36000).astype('<u2').tobytes(),A['pitch'].astype('<i2').tobytes(),
            *(A[c].astype('<i2').tobytes() for c in 'xyz'),A['ticks'].astype('<u2').tobytes(),A['bounces'].astype('u1').tobytes(),A['loose'].astype('u1').tobytes(),bytes(pick(ln)),bytes(pick(own)),score[o].tobytes(),
            bytes(len(c) for c in views),struct.pack('<I',len(flat)),*(bytes(t[c] for t in flat) for c in range(len(flat[0]) if flat else 0))]
    assert len(P)<65536 and len(names)<256
    crc=subprocess.run([D+'bin/shape_sum',D+'csgo','de_'+m],capture_output=True,text=True,check=True).stdout
    head=b'LUP1'+struct.pack('<IB',int(crc),len(names))+b''.join(bytes([len(n)])+n.encode() for n in names)
    f=f'{out}/de_{m}.zst'
    subprocess.run(['zstd','-q','-f','-19','-o',f],input=head+b''.join(body),check=True)
    print(m,sum(len(p[0]) for p in parts),'throws,',len(P),'places,',os.path.getsize(f)//1024,'KB',flush=True)
