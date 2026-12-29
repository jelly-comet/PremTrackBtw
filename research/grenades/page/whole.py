"""How many known development throws the whole found list holds, by way: whole.py MAP KIND"""
import sys
from collections import Counter
from common import *
m,kind=sys.argv[1:3];G=known(real(m,kind));h=np.zeros(len(G),bool);n=0
while True:
    F=Found(m,kind,all=True,rows=slice(n,n+10**7));h|=holds(F,None,G);n+=10**7
    if n>=F.count: break
print(m,kind,F.count,'throws; known',len(G),'found',int(h.sum()),'| missed by way',dict(Counter(g['k'] for g,x in zip(G,h) if not x)),flush=True)
