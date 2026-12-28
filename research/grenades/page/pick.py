"""The throws the page shows: pick.py MAP KIND OUTDIR [throws a place]

Takes what `examples/find.rs` found, drops what a small slip of the aim spoils or
a door or window is in the way of, and keeps for each landing place the throws
that look most like ones players use (learn.py), each from another standing area.
Also writes the same list as OUTDIR/../shown/MAP-KIND.bin in the found files' format,
for the discovery exam."""
import sys,os,json,subprocess,numpy as np
from common import *
m,kind,out=sys.argv[1:4]; most=int(sys.argv[4]) if len(sys.argv)>4 else 20
here=os.path.dirname(os.path.abspath(__file__))
F=Found(m,kind);see=F.sees(m);b=np.array(json.load(open(f'{here}/weights-{kind}.json')))
score=np.concatenate([feats(F,see,np.arange(i,min(i+10**6,len(F.way))))@b for i in range(0,len(F.way),10**6)])
if kind!='flash':   # settles or bursts on ground that players walk on
    G=F.places[:,:3];_,nb=cKDTree(G[:,:2]).query(F.end[:,:2],k=8,distance_upper_bound=70,workers=8)
    score[~(np.abs(F.end[:,2][:,None]-np.append(G[:,2],1e9)[nb]-8)<32).any(1)]=-1e9
# Two thirds from a standstill: those are the ones a player can repeat (EXAM.md, from the recipe alone)
cells=96 if kind=='flash' else 64;still=F.group<3
k=np.concatenate([best(F,np.where(part,score,-1e9),n,cells) for part,n in((still,most-most//3),(~still,most//3))]);k=np.unique(k[(score[k]>-1e8)])
os.makedirs(out+'/../shown',exist_ok=True);F.raw[k].tofile(f'{out}/../shown/{m}-{kind}.bin')
# What players throw in at least two rounds of the development demos: marked, and added where the choice above left it out
seen=np.zeros(len(F.way),np.uint16);end=cKDTree(F.end)
for g in known(real(m,kind)):
    j=np.array(end.query_ball_point(g['c'][3:],40),int)
    if len(j): j=j[np.isin(F.way[j],TECH.get(g['k'],()))&(np.linalg.norm(F.hand[j]-g['c'][:3],axis=1)<64)&(score[j]>-1e8)]
    if not len(j): continue
    c=np.linalg.norm(F.hand[j]-g['c'][:3],axis=1)+np.linalg.norm(F.end[j]-g['c'][3:],axis=1)+F.spot[j,3]*8+F.raw['loose'][j]/10
    x=j[np.argmin(c)];seen[x]=max(seen[x],len(g['r']))
k=np.union1d(k,np.where(seen)[0]);print(int((seen>0).sum()),'thrown by players')
F.raw[k].tofile(f'{out}/../shown/{m}-{kind}-page.bin')   # as the page has it
P=F.spot[k][:,:3].round(2);U,inv=np.unique(P,axis=0,return_inverse=True);inv=inv.ravel();hold=np.zeros(len(U),int);hold[inv]=F.spot[k][:,3];E=F.end[k]
run=lambda tool,rows,*a:subprocess.run([D+'bin/'+tool,D+'csgo','de_'+m,*a],input='\n'.join(','.join('%.2f'%v for v in r) for r in rows),capture_output=True,text=True,check=True).stdout.split('\n')[:len(rows)]
sn,ln=run('names',U),run('names',E);C=[[] for _ in k];own=[0]*len(k)
if kind=='smoke': C=[c.split()[1:] for c in run('covers',E,'8')]
elif kind=='flash': R=[c.split() for c in run('covers',np.c_[E,P],'8','flash')];own=[int(c[0]) for c in R];C=[c[1:] for c in R]
N=sorted(set(sn)|set(ln)|{p for c in C for t in c for p in t.split(':')[1:]});at={a:i for i,a in enumerate(N)}
extra=[[v for t in c for v in (int(t.split(':')[0]),*(at[p] for p in t.split(':')[1:]))] for c in C]; A=F.raw[k]
data={'names':N,'found':F.count,'spots':[[*(round(float(v),2) for v in u),int(h),at[a]] for u,h,a in zip(U,hold,sn)],
 'throws':[[int(inv[j]),int(a['way']),round(float(a['yaw']),2),round(int(a['pitch'])/10,2),int(a['x']),int(a['y']),int(a['z']),int(a['ticks']),int(a['bounces']),int(a['loose'])/10,at[ln[j]],extra[j],own[j],round(float(score[k[j]]),1),int(seen[k[j]])] for j,a in enumerate(A)]}
f=f'{out}/{m}-{kind}.json';json.dump(data,open(f,'w'),separators=(',',':'))
print(m,kind,F.count,'found,',len(k),'kept,',len(U),'spots,',os.path.getsize(f)//1024,'KB',flush=True)
