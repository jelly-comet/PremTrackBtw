"""How many known development throws the page's own list holds, without the added ones: check.py SHOWN_FOLDER KIND MAP..."""
import sys
from common import *
for m in sys.argv[3:]:
    kind=sys.argv[2];F=Found(m,kind);n=len(F.way)
    A=np.fromfile(f'{sys.argv[1]}/{m}-{kind}.bin',T);k=lambda a:np.stack([a[c].astype(np.float64) for c in('spot','way','yaw','pitch')],-1)
    where={tuple(r):i for i,r in enumerate(k(F.raw))} if n<3e7 else {}
    ix=np.array([where[tuple(r)] for r in k(A)]);G=known(real(m,kind));f=holds(F,ix,G)
    print(m,kind,'shown',len(ix),'still',round(float((F.group[ix]<3).mean()),2),'holds',int(f.sum()),'of',len(G))
