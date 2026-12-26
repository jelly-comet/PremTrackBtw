# small permutation-invariant network (shared per-player layers, summed per team)
import os;os.environ['XLA_FLAGS']='--xla_cpu_multi_thread_eigen=false intra_op_parallelism_threads=1'
import numpy as np,sys,time,jax,jax.numpy as jnp,optax
from sklearn.metrics import roc_auc_score as auc
Z=np.load(sys.argv[1]);meta=Z['meta'];raw=Z['raw'];BUD=float(sys.argv[2]);y=meta[:,2].astype(np.float32);s=meta[:,4];mp=meta[:,3].astype(int);K=mp.max()+1
M=raw[:,:12];A=raw[:,12:].reshape(-1,10,24).copy();al=A[:,:,0].copy()
for k in range(K):
    i=np.flatnonzero(mp==k);j=i[s[i]==0];q=A[j][:,:,1:4][al[j]>0];A[i,:,1:4]=(A[i,:,1:4]-q.mean(0))/q.std(0);b=M[i,7:10];M[i,7:10]=(b-q.mean(0))/q.std(0)
yaw=np.radians(A[:,:,4]);sc=np.array([100,100,1,5000,4,1,1,1,1,1,1,200,1,1,1])
pos=np.concatenate([A[:,:,1:4],np.cos(yaw)[...,None],np.sin(yaw)[...,None],A[:,:,16:18]/[200,1],A[:,:,20:23]/2000,A[:,:,23:]/90],2)
gear=np.concatenate([A[:,:,5:16]/[100,100,1,5000,4,1,1,1,1,1,1],A[:,:,18:20]],2)
side=np.zeros((len(y),10,1));side[:,5:]=1
G=np.concatenate([M[:,2:4]/5,M[:,4:5],M[:,5:7]/60,M[:,10:12]/3],1);G2=np.concatenate([G,M[:,7:10]],1);oh=np.eye(K,dtype=np.float32)[mp]
def run(usepos,seed=0):
    X=np.concatenate([gear,side]+([pos] if usepos else []),2).astype(np.float32);g=np.concatenate([G2 if usepos else G,oh],1).astype(np.float32);H=64
    def init(k,ds): 
        ks=jax.random.split(k,len(ds)-1);return [(jax.random.normal(q,(a,b))*np.sqrt(2/a),jnp.zeros(b)) for q,a,b in zip(ks,ds[:-1],ds[1:])]
    k1,k2=jax.random.split(jax.random.PRNGKey(seed));W=(init(k1,[X.shape[2]+K,H,H]),init(k2,[4*H+g.shape[1],96,48,1]))
    def f(W,x,m,g):
        h=jnp.concatenate([x,jnp.repeat(g[:,None,-K:],10,1)],2)
        for w,b in W[0]: h=jax.nn.relu(h@w+b)
        h=h*m[...,None];z=jnp.concatenate([h[:,:5].sum(1)/5,h[:,5:].sum(1)/5,h[:,:5].max(1),h[:,5:].max(1),g],1)
        for w,b in W[1][:-1]: z=jax.nn.relu(z@w+b)
        return (z@W[1][-1][0]+W[1][-1][1])[:,0]
    L=lambda W,x,m,g,y: optax.sigmoid_binary_cross_entropy(f(W,x,m,g),y).mean()
    tx=optax.adamw(optax.exponential_decay(2e-3,600,.8),weight_decay=3e-2);st=tx.init(W)
    @jax.jit
    def step(W,st,x,m,g,y):
        d=jax.grad(L)(W,x,m,g,y);u,st=tx.update(d,st,W);return optax.apply_updates(W,u),st
    fj=jax.jit(f);pred=lambda W,I: np.concatenate([np.asarray(fj(W,X[i],al[i],g[i])) for i in np.array_split(I,max(1,len(I)//20000))])
    tr,va,te=[np.flatnonzero(s==q) for q in(0,1,2)];r=np.random.default_rng(seed);best=(9,None);t0=time.time();ep=0;bad=0
    lossv=lambda z,y: np.mean(np.logaddexp(0,z)-y*z)
    while time.time()-t0<BUD and bad<4:
        o=r.permutation(tr)
        for c in range(0,len(o)-1024,1024):
            i=o[c:c+1024];W,st=step(W,st,X[i],al[i],g[i],y[i])
            if c//1024%100==99:
                v=lossv(pred(W,va),y[va]);bad+=1
                if v<best[0]: best=(v,W);bad=0
                if bad>=4 or time.time()-t0>BUD: break
        ep+=1
    z=pred(best[1],te);p=np.full(len(y),np.nan);p[te]=1/(1+np.exp(-z));e=(M[te,2]==5)&(M[te,3]==5)&(M[te,4]==0)
    print(f"net pos={usepos} epochs {ep} val {best[0]:.4f} | test ll {lossv(z,y[te]):.4f} auc {auc(y[te],z):.4f} | 5v5 ll {lossv(z[e],y[te][e]):.4f} auc {auc(y[te][e],z[e]):.4f} {time.time()-t0:.0f}s",flush=True);return p
a=run(False);b=run(True);np.savez(sys.argv[1]+'.net.npz',nopos=a,pos=b)
