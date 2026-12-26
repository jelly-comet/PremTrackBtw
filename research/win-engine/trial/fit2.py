import numpy as np,sys,pickle,time,lightgbm as lgb
from sklearn.metrics import roc_auc_score as auc
Z=np.load(sys.argv[1]);TH=int(sys.argv[2]);info,maps,sp,_,geo=pickle.load(open(sys.argv[1]+'.info','rb'));meta=Z['meta'];F={k:Z[k] for k in Z.files if k not in('meta','raw')}
mt=meta[:,0].astype(int);y=meta[:,2];mp=meta[:,3:4].astype(np.float32);s=meta[:,4];sec=meta[:,5];rd=meta[:,1].astype(int)
ser=np.array([i[1][2] for i in info]);series=ser[mt];t0=time.time()
tr,va,te=s==0,s==1,s==2;print('matches',[len(set(mt[q])) for q in(tr,va,te)],'series',[len(set(series[q])) for q in(tr,va,te)],'states',tr.sum(),va.sum(),te.sum(),'events',[sum(v==q for v in sp.values()) for q in('tr','va','te')],flush=True)
r=np.random.default_rng(1);order=r.permutation(np.unique(mt[tr]));rank=np.full(mt.max()+1,10**9);rank[order]=np.arange(len(order))
def app(b):
    t,c,p=b.T.astype(float);l=t-c
    q=1/(1+np.exp(-(-0.0517+.4948*l+.8138*p+.3014*p*l+3.6613*l/(t+c))));q[c==0]=1;q[(t==0)&(p==0)]=0;return q.clip(1e-4,1-1e-4)
def fit(blocks,N=10**8,perm=False):
    X=np.column_stack([F[b] for b in blocks]+[mp]);cat=[X.shape[1]-1]
    P={'objective':'binary','learning_rate':.12,'num_leaves':31,'min_data_in_leaf':600,'feature_fraction':.3,'bagging_fraction':.7,'bagging_freq':1,'lambda_l2':20,'max_bin':63,'cat_smooth':50,'verbose':-1,'num_threads':TH,'seed':1}
    a=tr&(rank[mt]<N)&((np.arange(len(y))%2==0)|(N<1000));d=lgb.Dataset(X[a],y[a],categorical_feature=cat);v=lgb.Dataset(X[va],y[va],reference=d)
    m=lgb.train(P,d,220,valid_sets=[v],callbacks=[lgb.early_stopping(20,verbose=False)])
    p=np.full(len(y),np.nan);o=~tr;p[o]=m.predict(X[o],num_threads=TH).clip(1e-4,1-1e-4);return p,m
def ll(p): return -(y*np.log(p)+(1-y)*np.log(1-p))
Q={'app formula':app(F['base'])}
B5=(F['base'][:,0]==5)&(F['base'][:,1]==5)&(F['base'][:,2]==0)
u,inv=np.unique(series[te],return_inverse=True);bi=np.random.default_rng(0).integers(0,len(u),(2000,len(u)))
def ci(a,m):  # mean over states, resample series
    x=np.bincount(inv,np.where(m,a,0),len(u));c=np.bincount(inv,m.astype(float),len(u));b=x[bi].sum(1)/c[bi].sum(1);return x.sum()/c.sum(),*np.percentile(b,[2.5,97.5])
def aucci(p,q,m): # AUC difference, 300 resamples
    from numpy import argsort
    ys=y[te];ds=[]
    ix=[np.flatnonzero((inv==k)&m) for k in range(len(u))]
    for b in bi[:60]:
        j=np.concatenate([ix[k] for k in b]);ds.append(auc(ys[j],p[j])-auc(ys[j],q[j]))
    return np.percentile(ds,[2.5,97.5])
def rep(k):
    p=Q[k][te];l=ll(Q[k])[te];e=B5[te];yt=y[te];b=(p*15).astype(int).clip(0,14);ece=sum(abs(yt[b==i].mean()-p[b==i].mean())*(b==i).mean() for i in range(15) if (b==i).any())
    print(f"{k:34s} ll {l.mean():.4f} auc {auc(yt,p):.4f} acc {((p>.5)==yt).mean():.4f} ece {ece:.4f} | 5v5 ll {l[e].mean():.4f} auc {auc(yt[e],p[e]):.4f}  [{time.time()-t0:.0f}s]",flush=True)
def gain(a,b):
    d=(ll(Q[a])-ll(Q[b]))[te]
    for n,m in(('all',np.ones(te.sum(),bool)),('5v5',B5[te])): print(f"   gain {a} -> {b} [{n}]: ll %.4f (%.4f..%.4f)"%ci(d,m),'auc diff 95%% %.4f..%.4f'%tuple(aucci(Q[b][te],Q[a][te],m)),flush=True)

BR=['base','rich'];FULL=BR+['rough','ownT','ownC','joint']
JOBS=[('+full positions',FULL,10**8),('no positions',BR,10**8),('+own T shape',BR+['ownT'],10**8),('+own CT shape',BR+['ownC'],10**8),('no positions N=91',BR,91),('full N=91',FULL,91)]
def job(j):
    k,bl,N=j;p,m=fit(bl,N);np.save(sys.argv[1]+'.pred.'+k.replace(' ','_')+'.npy',p)
    if k=='+full positions': m.save_model(sys.argv[1]+'.full.lgb');np.save(sys.argv[1]+'.fullpred.npy',p)
    return k,p,m.best_iteration
if __name__=='__main__':
    import multiprocessing as mpp
    for k in F: F[k]=F[k]
    rep('app formula')
    with mpp.get_context('fork').Pool(3) as pool:
        for k,p,it in pool.imap_unordered(job,JOBS): Q[k]=p;print(it,end=' ');rep(k)
    gain('app formula','no positions');gain('no positions','+full positions');gain('no positions N=91','full N=91')
    np.savez(sys.argv[1]+'.pred.npz',**{k.replace(' ','_'):v for k,v in Q.items()})
    n=np.load(sys.argv[1]+'.net.npz');Q['net no positions']=n['nopos'].clip(1e-4,1-1e-4);Q['net positions']=n['pos'].clip(1e-4,1-1e-4)
    rep('net no positions');rep('net positions');gain('net no positions','net positions')
    for a,b in(('no positions','net no positions'),('+full positions','net positions')): Q['avg '+b]=(Q[a]+Q[b])/2;rep('avg '+b)
    gain('avg net no positions','avg net positions')
