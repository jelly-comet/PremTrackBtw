"""How many known development throws the whole found list holds, by way: whole.py MAP KIND"""
import sys
from collections import Counter
from common import *
m,kind=sys.argv[1:3];G=known(real(m,kind));F=Found(m,kind,all=True);h=holds(F,np.arange(len(F.way)),G)
print(m,kind,F.count,'throws; known',len(G),'found',int(h.sum()),'| missed by way',dict(Counter(g['k'] for g,x in zip(G,h) if not x)),flush=True)
