"""The best throws for each landing place, for the page: pick.py MAP KIND OUTDIR [throws a place]

Reads what `examples/find.rs` found, drops what needs too exact an aim or has a
door or window in its way, and keeps a few different ones for each place."""
import sys,os,json,subprocess,numpy as np
from scipy.spatial import cKDTree
from fnd import load
m,kind,out=sys.argv[1:4]; per=int(sys.argv[4]) if len(sys.argv)>4 else 12
D=os.path.expanduser('~/.cache/prem-track-grenades/')
F=load(D+f'found/v1/{m}-{kind}.bin'); n=len(F['way'])
dist=np.hypot(F['x']-F['sx'],F['y']-F['sy'])
ok=(F['loose']<30)&(dist>250)&F['free']
ix=np.where(ok)[0]
if kind!='flash':   # settles or bursts on ground that players walk on
    G=np.unique(np.stack([F['sx'],F['sy'],F['sz']],-1),axis=0); T=cKDTree(G[:,:2])
    _,nb=T.query(np.stack([F['x'][ix],F['y'][ix]],-1),k=8,distance_upper_bound=70,workers=6)
    ok[ix]=(np.abs(F['z'][ix][:,None]-np.append(G[:,2],1e9)[nb]-8)<32).any(1); ix=np.where(ok)[0]
# what a throw costs its thrower; the page sorts by the same
PEN=np.array([0,6,6,8,6,45,45,55,70,70])
cost=np.array([0,15,30])[F['hold'][ix].astype(int)]+F['loose'][ix]*1.5+F['ticks'][ix]/16+F['bounces'][ix]*3+PEN[F['way'][ix]]+np.clip(900-dist[ix],0,None)/8
cell=lambda a,w:np.floor(a/w).astype(np.int64)
w=64 if kind!='smoke' else 48
key=lambda a,b,c:(a+4096)*8192*8192+(b+4096)*8192+c+4096
l=key(cell(F['x'][ix],w),cell(F['y'][ix],w),cell(F['z'][ix],64)); s=key(cell(F['sx'][ix],160),cell(F['sy'][ix],160),cell(F['sz'][ix],96))
o=np.lexsort((cost,l)); l,s,ix=l[o],s[o],ix[o]
g=np.array([0,1,1,2,3,4,4,4,5,5])[F['way'][ix]]; most=[2*per//3,per//3,per//3,2*per//3,per//3,per//4]
# in Python only what can still be kept: the first few hundred of each place
first=np.r_[True,l[1:]!=l[:-1]]; begin=np.maximum.accumulate(np.where(first,np.arange(len(l)),0)); near=np.where(np.arange(len(l))-begin<600)[0]
keep=[];cur=None
for i in near.tolist():
    if l[i]!=cur: cur=l[i];seen=set();cnt=0;c=[0]*6
    if cnt>=per or s[i] in seen or c[g[i]]>=most[g[i]]: continue
    seen.add(s[i]);cnt+=1;c[g[i]]+=1;keep.append(ix[i])
keep=np.array(keep)
P=np.stack([F[k][keep] for k in('sx','sy','sz')],-1).round(2); U,inv=np.unique(P,axis=0,return_inverse=True); inv=inv.ravel()
hold=np.zeros(len(U),int); hold[inv]=F['hold'][keep]
E=np.stack([F[k][keep] for k in 'xyz'],-1)
run=lambda tool,rows,*a:subprocess.run([D+'bin/'+tool,D+'csgo','de_'+m,*a],input='\n'.join(','.join('%.2f'%v for v in r) for r in rows),capture_output=True,text=True).stdout.split('\n')[:len(rows)]
sn,ln=run('names',U),run('names',E)
extra=[[] for _ in keep]; own=[0]*len(keep)
if kind=='smoke': C=[c.split()[1:] for c in run('covers',E,'8')]
elif kind=='flash':
    R=[c.split() for c in run('covers',np.c_[E,P],'8','flash')]; own=[int(c[0]) for c in R]; C=[c[1:] for c in R]
else: C=extra
N=sorted(set(sn)|set(ln)|{p for c in C for t in c for p in t.split(':')[1:]}); at={a:i for i,a in enumerate(N)}
extra=[[v for t in c for v in (int(t.split(':')[0]),*(at[p] for p in t.split(':')[1:]))] for c in C]
data={'names':N,'found':n,'spots':[[*(round(float(v),2) for v in u),int(h),at[a]] for u,h,a in zip(U,hold,sn)],
 'throws':[[int(inv[j]),int(F['way'][k]),round(float(F['yaw'][k]),2),round(float(F['pitch'][k]),2),*(int(F[c][k]) for c in 'xyz'),int(F['ticks'][k]),int(F['bounces'][k]),round(float(F['loose'][k]),1),at[ln[j]],extra[j],own[j]] for j,k in enumerate(keep)]}
f=f'{out}/{m}-{kind}.json'; json.dump(data,open(f,'w'),separators=(',',':'))
print(m,kind,n,'found,',len(keep),'kept,',len(U),'spots,',os.path.getsize(f)//1024,'KB')
