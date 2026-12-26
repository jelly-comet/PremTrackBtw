import numpy as np,sys,pickle
from sklearn.metrics import roc_auc_score as auc
F=sys.argv[1];Z=np.load(F);m=Z['meta'];n=np.load(F+'.net.npz');info=pickle.load(open(F+'.info','rb'))[0];te=m[:,4]==2;ba=Z['base'][te];y=m[te,2]
ser=np.array([i[1][2] for i in info])[m[te,0].astype(int)];ev=np.array([i[1][1] for i in info])[m[te,0].astype(int)]
l=lambda p:-(y*np.log(p)+(1-y)*np.log(1-p));a,b=[n[k][te].clip(1e-4,1-1e-4) for k in('nopos','pos')];d=l(a)-l(b);u,i=np.unique(ser,return_inverse=True);R=np.random.default_rng(0).integers(0,len(u),(2000,len(u)));e=(ba[:,0]==5)&(ba[:,1]==5)&(ba[:,2]==0)
for nm,q in(('all',np.ones(len(d),bool)),('5v5',e)):
    x=np.bincount(i,d*q,len(u));c=np.bincount(i,q*1.,len(u));print('net gain',nm,round(d[q].mean(),4),np.percentile(x[R].sum(1)/c[R].sum(1),[2.5,97.5]).round(4),'share',q.mean().round(3),'matches better %.2f'%(x>0).mean())
for v in np.unique(ev): print(v,(ev==v).sum(),d[ev==v].mean().round(4))
