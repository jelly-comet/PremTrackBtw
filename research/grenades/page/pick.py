"""Best throws per landing place, for the page: select.py map kind [per place]"""
import sys,os,json,subprocess,numpy as np
from fnd import load
m,kind=sys.argv[1:3]; per=int(sys.argv[3]) if len(sys.argv)>3 else 18
D=os.path.expanduser('~/.cache/prem-track-grenades/')
F=load(D+f'found/{m}-{kind}.bin')
n=len(F['way']); print(n,'found')
dist=np.hypot(F['x']-F['sx'],F['y']-F['sy'])
ok=(F['loose']<30)&(dist>250)
from scipy.spatial import cKDTree
G=np.unique(np.stack([F['sx'],F['sy'],F['sz']],-1),axis=0); T=cKDTree(G[:,:2]); ix=np.where(ok)[0]
_,nb=T.query(np.stack([F['x'][ix],F['y'][ix]],-1),k=8,distance_upper_bound=70,workers=6)
Z=np.append(G[:,2],1e9)[nb]; ok[ix]=(np.abs(F['z'][ix][:,None]-Z-8)<32).any(1)
WAYPEN=np.array([0,6,6,8,6,45,45,55,70,70])
cost=np.array([0,15,30])[F['hold'].astype(int)]+F['loose']*1.5+F['ticks']/16+F['bounces']*3+WAYPEN[F['way'].astype(int)]+np.clip(900-dist,0,None)/8
ix=np.where(ok)[0]; print(len(ix),'steady enough')
cell=lambda a,w:np.floor(a/w).astype(int)
L=np.stack([cell(F['x'][ix],48),cell(F['y'][ix],48),cell(F['z'][ix],64)],-1)
S=np.stack([cell(F['sx'][ix],160),cell(F['sy'][ix],160),cell(F['sz'][ix],96)],-1)
_,l=np.unique(L,axis=0,return_inverse=True);_,s=np.unique(S,axis=0,return_inverse=True)
o=np.lexsort((cost[ix],l.ravel())); l=l.ravel()[o]; s=s.ravel()[o]; ix=ix[o]
grp=np.array([0,1,1,2,3,4,4,4,5,5])[F['way'][ix].astype(int)]
keep=[];cur=-1
for i in range(len(ix)):
    if l[i]!=cur: cur=l[i];seen={};cnt=0;g={}
    if cnt>=per or s[i] in seen or g.get(grp[i],0)>=per//3+(per//3 if grp[i] in(0,3) else 0): continue
    seen[s[i]]=1;cnt+=1;g[grp[i]]=g.get(grp[i],0)+1;keep.append(ix[i])
keep=np.array(keep); print(len(keep),'kept for',cur+1,'landing places')
P=np.stack([F[k][keep] for k in('sx','sy','sz')],-1).round(2); U,inv=np.unique(P,axis=0,return_inverse=True); inv=inv.ravel()
hold=np.zeros(len(U),int); hold[inv]=F['hold'][keep]
def names(pts):
    r=subprocess.run([D+'bin/names',D+'csgo','de_'+m],input='\n'.join('%f,%f,%f'%tuple(p) for p in pts),capture_output=True,text=True).stdout.split()
    return r
sn=names(U); ln=names(np.stack([F[k][keep] for k in 'xyz'],-1))
N=sorted(set(sn)|set(ln)); at={a:i for i,a in enumerate(N)}
out={'names':N,'spots':[[*map(float,('%.2f %.2f %.2f'%tuple(u)).split()),int(h),at[a]] for u,h,a in zip(U,hold,sn)],
 'throws':[[int(inv[j]),int(F['way'][k]),round(float(F['yaw'][k]),2),round(float(F['pitch'][k]),2),*(int(round(float(F[c][k]))) for c in 'xyz'),int(F['ticks'][k]),int(F['bounces'][k]),round(float(F['loose'][k]),1),at[ln[j]]] for j,k in enumerate(keep)]}
json.dump(out,open(f'page/{m}-{kind}.json','w'),separators=(',',':'))
print(os.path.getsize(f'page/{m}-{kind}.json')//1024,'KB',len(U),'spots')
