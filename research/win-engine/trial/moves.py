# association test: is a liked team shape followed by more wins than a disliked one, in similar states?
import sys,os;sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)));import fit2 as f,numpy as np
Z=np.load(sys.argv[1]+'.pred.npz');lg=lambda p:np.log(p/(1-p));y,te=f.y,f.te;b=Z['no_positions'];full=Z['+full_positions'];r=np.random.default_rng(0)
def boot(vals,w,ser):  # weighted diff liked - disliked, by series
    u,i=np.unique(ser,return_inverse=True);S=np.random.default_rng(0).integers(0,len(u),(2000,len(u)))
    a=[np.bincount(i,vals*(w==k),len(u)) for k in(1,-1)];c=[np.bincount(i,w==k,len(u)) for k in(1,-1)]
    d=a[0][S].sum(1)/c[0][S].sum(1)-a[1][S].sum(1)/c[1][S].sum(1);return a[0].sum()/c[0].sum()-a[1].sum()/c[1].sum(),*np.percentile(d,[2.5,97.5])
for side,nm,win in(('T','+own_T_shape',y),('CT','+own_CT_shape',1-y)):
    sg=1 if side=='T' else -1;e=np.flatnonzero(te&f.B5&(f.sec>=15)&(f.sec<90));d=sg*(lg(Z[nm])-lg(b))[e];pb=b[e] if side=='T' else 1-b[e];w=win[e]
    # similar states: same map, 20 s time bin, 5 bins of baseline chance
    key=f.mp[e,0].astype(int)*1000+(f.sec[e]//20).astype(int)*10+np.clip((pb*5).astype(int),0,4);lab=np.zeros(len(e),int)
    for k in np.unique(key):
        j=np.flatnonzero(key==k)
        if len(j)<30: continue
        q=np.quantile(d[j],[1/3,2/3]);lab[j[d[j]>=q[1]]]=1;lab[j[d[j]<=q[0]]]=-1
    s=f.series[e];L,D=lab==1,lab==-1
    print(f"{side}: states {len(e)} rounds {len(set(zip(f.mt[e],f.rd[e])))} liked win {w[L].mean():.3f} (baseline said {pb[L].mean():.3f}) disliked {w[D].mean():.3f} ({pb[D].mean():.3f})")
    print('   raw gap %.3f (%.3f..%.3f)'%boot(w,lab,s),' beyond baseline %.3f (%.3f..%.3f)'%boot(w-pb,lab,s))
    # same team, same side, same match half: removes 'better teams stand better'
    hf=f.mt[e]*10+(f.rd[e]>=15);uu,hi=np.unique(hf,return_inverse=True);v=w-pb;nL=np.bincount(hi,L);nD=np.bincount(hi,D);ok=(nL>0)&(nD>0)
    W=np.where(ok,nL*nD/np.maximum(nL+nD,1),0);df=np.where(ok,np.bincount(hi,v*L)/np.maximum(nL,1)-np.bincount(hi,v*D)/np.maximum(nD,1),0)
    sh=np.array([f.series[int(q//10)] if False else f.ser[int(q//10)] for q in uu]);us,si=np.unique(sh,return_inverse=True);a=np.bincount(si,W*df);c=np.bincount(si,W);S=np.random.default_rng(0).integers(0,len(us),(2000,len(us)))
    print('   within the same team, side and half: %.3f'%(a.sum()/c.sum()),np.percentile(a[S].sum(1)/c[S].sum(1),[2.5,97.5]).round(3))
    # change of shape over the next 10 s, both moments 5v5; outcome beyond the full model's own forecast at the start
    ix={(f.mt[i],f.rd[i],round(f.sec[i]/2)):n for n,i in enumerate(e)};st=[];ch=[]
    for (m,rr,t),n in ix.items():
        q=ix.get((m,rr,t+5))
        if q is not None: st.append(n);ch.append(d[q]-d[n])
    st=np.array(st);ch=np.array(ch);pf=full[e] if side=='T' else 1-full[e];lb=np.zeros(len(st),int);kk=key[st]
    for k in np.unique(kk):
        j=np.flatnonzero(kk==k)
        if len(j)<30: continue
        o=np.argsort(d[st][j])
        for h in np.array_split(j[o],3): q=np.quantile(ch[h],[1/3,2/3]);lb[h[ch[h]>=q[1]]]=1;lb[h[ch[h]<=q[0]]]=-1
    print('   shape improved v worsened over 10 s, wins beyond full forecast at start: %.3f (%.3f..%.3f)'%boot((w-pf)[st],lb,s[st]),'pairs',len(st),flush=True)
