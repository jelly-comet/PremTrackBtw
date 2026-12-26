# builds feature blocks; split by event decided from names only
import numpy as np,glob,sys,hashlib,re,pickle
from multiprocessing import Pool
D=sys.argv[1];OUT=sys.argv[2]
def evkey(n):
    n=str(n);m=re.search(r'20\d\d',n);y=m.group(0) if m else ''
    n=re.sub(r'20\d\d|Season|Play-In|Group.*|Final.*|Main.*|Qualif.*|Challengers.*|Legends.*|Champions Stage.*|Showdown.*','',n);return ' '.join(n.split()[:3])+' '+y
def load():
    L=[]
    for f in sorted(glob.glob(D+'/*.npz')):
        try: z=np.load(f); L.append((f,[str(x) for x in z['info']],z['S'],z['M'],z['P']))
        except Exception: pass
    return L
def split(L):
    from collections import Counter
    c=Counter(evkey(x[1][1]) for x in L);n=len(L)
    ev=sorted(c,key=lambda e:hashlib.md5(('engine'+e).encode()).hexdigest());s={};a=0
    for e in ev:
        q='te' if a<.22*n else 'va' if a<.32*n else 'tr';s[e]=q;a+=c[e]
    return s,c
def pdist(a,b): # z weighted double
    d=a-b;return np.sqrt(d[...,0]**2+d[...,1]**2+4*d[...,2]**2)
def feats(args):
    A,M,sites,cells,regs=args;n=len(A);al=A[:,:,0]>0;P=A[:,:,1:4]
    nan=lambda x,m:np.where(m,x,np.nan)
    def srt(x,m): return np.sort(nan(x,m),1)
    base=[M[:,2],M[:,3],M[:,4]];rich=[M[:,5],M[:,6],M[:,10],M[:,11],A[:,:5,15].sum(1)]
    for s in(0,5):
        q=A[:,s:s+5];m=al[:,s:s+5]
        rich+=[q[:,:,j].sum(1) for j in(5,6,7,8,9,10,13,14,18,19)]+list(srt(q[:,:,5],m).T)+list(srt(q[:,:,8],m).T)
    bomb=M[:,None,7:10];rough=[M[:,7],M[:,8]];own={0:[],5:[]};joint=[]
    dA=pdist(P,sites[0]);dB=pdist(P,sites[1]);db=pdist(P,bomb)
    dd=pdist(P[:,:5,None],P[:,None,5:]);dd=np.where(al[:,:5,None]&al[:,None,5:],dd,np.inf)
    ne=np.concatenate([dd.min(2),dd.min(1)],1);ai=np.concatenate([dd.argmin(2)+5,dd.argmin(1)],1)
    tgt=np.take_along_axis(P,ai[:,:,None],1)-P;ang=np.abs((np.degrees(np.arctan2(tgt[...,1],tgt[...,0]))-A[:,:,4]+180)%360-180)
    for s in(0,5):
        m=al[:,s:s+5];p=nan(P[:,s:s+5],m[:,:,None]);k=np.maximum(m.sum(1),1);o=own[s]
        with np.errstate(all='ignore'):
            c=np.nansum(p,1)/k[:,None]
        rough+=list(srt(db[:,s:s+5],m).T)+[c[:,0],c[:,1]]
        o+=[c[:,0],c[:,1],c[:,2]]+list(srt(dA[:,s:s+5],m).T)+list(srt(dB[:,s:s+5],m).T)
        o+=[np.sqrt(np.nansum((p-c[:,None])**2,(1,2))/k)]
        pp=pdist(P[:,s:s+5,None],P[:,None,s:s+5]);pp=np.where(m[:,:,None]&m[:,None]&~np.eye(5,dtype=bool),pp,np.nan)
        nm=np.nanmin(np.where(np.isnan(pp),9e9,pp),2);o+=list(srt(np.where(nm>1e9,np.nan,nm),m).T)
        o+=[((dA[:,s:s+5]<1000)&m).sum(1),((dB[:,s:s+5]<1000)&m).sum(1),((dA[:,s:s+5]<dB[:,s:s+5])&m).sum(1)]
        o+=[(nan(A[:,s:s+5,16],m)>150).sum(1)]
        awp=(A[:,s:s+5,14]>0)&m;o+=[np.where(awp,dA[:,s:s+5],9999).min(1),np.where(awp,dB[:,s:s+5],9999).min(1)]
        e=ne[:,s:s+5];e=np.where(np.isfinite(e),e,np.nan)
        joint+=list(srt(e,m).T)+list(srt(ang[:,s:s+5],m).T)+[((A[:,s:s+5,17]>0)&m).sum(1),((A[:,s:s+5,12]>0)&m).sum(1),(A[:,s:s+5,11]*m).sum(1)]
    joint+=[np.where(np.isfinite(dd),dd,np.nan)[:, :, :].reshape(n,25).min(1)]
    dc=pdist(P[:,:,None],cells[None,None]);dc=np.where(al[:,:,None],dc,9e9)
    tm=dc[:,:5].min(1);cm=dc[:,5:].min(1);t=tm<cm
    ca=pdist(cells,sites[0])<1300;cb=pdist(cells,sites[1])<1300
    joint+=[t.mean(1),t[:,ca].mean(1),t[:,cb].mean(1),(tm<700).mean(1),(cm<700).mean(1),((tm<900)&(cm<900)).mean(1)]
    r=pdist(P[:,:,None],regs[None,None]).argmin(2);reg=np.zeros((n,2*len(regs)),np.float32);ix=np.arange(n)
    for j in range(10): np.add.at(reg,(ix,r[:,j]+(len(regs) if j>4 else 0)),al[:,j].astype(np.float32))
    f=lambda l:np.column_stack(l).astype(np.float32)
    raw=np.concatenate([A,np.stack([dA,dB,np.where(np.isfinite(ne),ne,5000),ang],2)],2).reshape(n,-1).astype(np.float32)
    raw=np.concatenate([M.astype(np.float32),raw],1)
    return f(base),f(rich),f(rough),f(own[0]),f(own[5]),f(joint),reg,raw
if __name__=='__main__':
    L=load();sp,c=split(L);maps=sorted({x[1][0] for x in L});rng=np.random.default_rng(0);jobs=[];meta=[];geo={}
    print({q:(sum(c[e] for e in sp if sp[e]==q),[e for e in sp if sp[e]==q][:40]) for q in('te','va')})
    from sklearn.cluster import KMeans
    for mi,mp in enumerate(maps):
        I=[i for i,x in enumerate(L) if x[1][0]==mp];tr=[i for i in I if sp[evkey(L[i][1][1])]=='tr']
        if len(tr)<8: continue
        pl=np.concatenate([L[i][4] for i in tr]);sites=[np.median(pl[pl[:,0]==b][:,1:],0) for b in(0,1)]
        pos=np.concatenate([L[i][2].reshape(-1,20)[::7] for i in tr]);pos=pos[pos[:,0]>0][:,1:4]
        q=np.unique((pos/[250,250,150]).round(),axis=0,return_counts=True);cel=(q[0]*[250,250,150])[q[1]>=max(5,np.percentile(q[1],30))]
        cel=cel[rng.permutation(len(cel))[:110]].astype(np.float32)
        regs=KMeans(24,n_init=1,random_state=0,max_iter=30).fit(pos[rng.permutation(len(pos))[:8000]]).cluster_centers_.astype(np.float32)
        fl=np.unique((pos[:,:2]/80).round(),axis=0,return_counts=True);geo[mi]=(np.array(sites,np.float32),cel,regs,(fl[0][fl[1]>=2]*80).astype(int).tolist())
        for i in I:
            x=L[i];M=x[3];st=1 if sp[evkey(x[1][1])]!='tr' else 2
            A=x[2][::st].reshape(-1,10,20);M=M[::st];jobs.append((A,M,np.array(sites,np.float32),cel,regs))
            meta.append(np.column_stack([np.full(len(M),i),M[:,0],M[:,1],np.full(len(M),mi),np.full(len(M),{'tr':0,'va':1,'te':2}[sp[evkey(x[1][1])]]),M[:,5]]))
    with Pool(3) as p: R=p.map(feats,jobs,4)
    B=[np.concatenate([r[k] for r in R]) for k in range(8)]
    np.savez(OUT,meta=np.concatenate(meta),**{n:b for n,b in zip(['base','rich','rough','ownT','ownC','joint','reg','raw'],B)})
    pickle.dump(([(x[0],x[1]) for x in L],maps,sp,dict(c),geo),open(OUT+'.info','wb'));print([b.shape for b in B])
