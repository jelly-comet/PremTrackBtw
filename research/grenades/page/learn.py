"""Learns what makes a throw likely to be used: learn.py KIND MAP...; writes weights-KIND.json here.

It only sees a throw's kind (how far, how steep, how long, from what hold, whether the
target is in sight), never where on a map it is. Checked on each map with the weights of the others."""
import sys,os,json,numpy as np
from common import *
kind,maps=sys.argv[1],sys.argv[2:]; rng=np.random.default_rng(1); data={}
for m in maps:
    F=Found(m,kind);see=F.sees(m);G=known(real(m,kind)); allt=cKDTree(F.end); X,Y,W=[],[],[]
    for g in G:
        o=np.array(allt.query_ball_point(g['c'][3:],40),int)
        if not len(o): continue
        h=o[np.isin(F.way[o],TECH.get(g['k'],()))&(np.linalg.norm(F.hand[o]-g['c'][:3],axis=1)<64)]
        if not len(h): continue
        o=rng.choice(o,min(len(o),400),replace=False);h=rng.choice(h,min(len(h),10),replace=False)
        X+=[feats(F,see,h),feats(F,see,o)];Y+=[np.ones(len(h)),np.zeros(len(o))];W+=[np.ones(len(h))/len(h),np.ones(len(o))/len(o)]
    data[m]=(np.concatenate(X),np.concatenate(Y),np.concatenate(W)); print(m,len(F.way),'steady throws,',len(G),'known, found in the full steady list',holds(F,np.arange(len(F.way)),G).sum(),flush=True); del F
def fit(ms):
    X,Y,W=(np.concatenate([data[m][i] for m in ms]) for i in range(3)); mu,sd=X.mean(0),X.std(0)+1e-6;mu[0],sd[0]=0,1;Z=(X-mu)/sd;b=np.zeros(Z.shape[1])
    for _ in range(30):
        p=1/(1+np.exp(-Z@b));b+=np.linalg.solve((Z*(W*p*(1-p))[:,None]).T@Z+np.eye(len(b)),Z.T@(W*(Y-p))-b)
    b=b/sd;b[0]=0;return b
for m in maps:
    F=Found(m,kind);see=F.sees(m);G=known(real(m,kind)); b=fit([x for x in maps if x!=m] or maps); s=np.concatenate([feats(F,see,np.arange(i,min(i+10**6,len(F.way))))@b for i in range(0,len(F.way),10**6)])
    for n in(20,60,100): ix=best(F,s,n); print('  ',m,'top',n,'holds',holds(F,ix,G).sum(),'of',len(G),'in',len(ix),flush=True)
json.dump([round(float(x),4) for x in fit(maps)],open(os.path.join(os.path.dirname(os.path.abspath(__file__)),f'weights-{kind}.json'),'w'))
