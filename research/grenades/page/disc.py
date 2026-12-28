"""Known dev throws (EXAM.md rules) against a found list: disc.py map csv kind"""
import json,glob,os,sys,collections,numpy as np
from scipy.spatial import cKDTree
m,csv,kind=sys.argv[1:4]
base=os.path.expanduser('~/.cache/prem-track-grenades/dumps1/')
kinds={'smoke':('smoke',),'flash':('flash',),'fire':('molotov','incendiary')}[kind]
T=[]
for d,f in enumerate(sorted(glob.glob(base+f'de_{m}-*.jsonl'))):
    for i,l in enumerate(open(f)):
        if i==0: continue
        t=json.loads(l)
        if t['kind'] not in kinds: continue
        ev=[e['at'] for e in t['events'] if e['name']!='weapon_fire' and e.get('at')]
        if not ev: continue
        s=t['state']
        if not isinstance(s.get('x'),list) or len(s['x'])<8: continue
        j=s['tick'].index(t['start']) if t['start'] in s['tick'] else -6
        g=lambda k,i=j:s[k][i] if isinstance(s.get(k),list) else s.get(k)
        fl=int(g('flags') or 0); v=np.hypot(g('vx') or 0,g('vy') or 0)
        tech='jump' if not fl&1 else 'crouch' if (g('duck') or 0)>.9 else 'still' if v<15 else 'move'
        st=g('throw_strength',j-1); st=1 if st is None else st
        T.append((tech,'full' if st>.75 else 'mid' if st>.25 else 'right',g('x'),g('y'),g('z'),*ev[0],(d,t.get('round')),g('yaw'),g('pitch')))
print(m,kind,len(T),'throws')
from fnd import load
F=load(csv); N=len(F['way'])
WAY={('still','full'):[0],('still','mid'):[1],('still','right'):[2],('crouch','full'):[3],('jump','full'):[4,8,9],('move','full'):[5,6],('move','right'):[7]}
# where the grenade is let go: runs start further back
RUN={5:(7,),6:(47,),7:(47,),8:(0,),9:(40,)}
def far(n):
    f=v=0.
    for _ in range(n):
        b=v
        if v>0: v=max(0,v-max(v,80)*5.2/64)
        v+=min(245-v,5.5*245/64); f+=(b+v)/2/64
    return f
d=np.zeros(N)
for w,(n,) in RUN.items(): d[F['way']==w]=far(n)
F['sz']=F['sz']+np.where(np.isin(F['way'],[4,8,9]),28,0).astype(np.float32); y=np.radians(F['yaw']); F['rx']=F['sx']+d*np.cos(y); F['ry']=F['sy']+d*np.sin(y)
def groups(tech,st):
    G=[]
    for t in T:
        if t[:2]!=(tech,st): continue
        a=np.array(t[2:8],float)
        for g in G:
            c=np.mean(g['p'],0)
            if np.linalg.norm(c[:3]-a[:3])<48 and np.linalg.norm(c[3:]-a[3:])<48: g['p'].append(a);g['r'].add(t[8]);g['a'].append(t[9:]);break
        else: G.append({'p':[a],'r':{t[8]},'a':[t[9:]]})
    return G
tot=[0,0,0,0]
for (tech,st),ways in WAY.items():
    q=np.isin(F['way'],ways)
    if not q.any(): continue
    f=F['way'][q]
    S=np.stack([F[k][q] for k in('rx','ry','sz')],-1); L=np.stack([F[k][q] for k in('x','y','z')],-1); kt=cKDTree(S)
    def found(c):
        c=c.copy()
        i=kt.query_ball_point(c[:3],64)
        if not i: return 0,999.
        q=np.linalg.norm(L[i]-c[3:],axis=1); return int((q<40).sum()),float(q.min())
    G=groups(tech,st); r=[(g,found(np.mean(g['p'],0))) for g in G]
    k=[x for x in r if len(x[0]['r'])>1]; o=[x for x in r if len(x[0]['r'])<2]
    a=[len(k),sum(x[1][0]>0 for x in k),len(o),sum(x[1][0]>0 for x in o)]; tot=[p+q for p,q in zip(tot,a)]
    # chance: the same landing asked for from a random other known place
    print(tech,st,len(f),'throws; known %d found %d | single %d found %d'%tuple(a))
    for g,x in k:
        if not x[0]: print('   missed',np.mean(g['p'],0).round(0),'nearest',round(x[1]),'rounds',len(g['r']),np.round(g['a'][0],1))
print('ALL known %d found %d | single %d found %d'%tuple(tot), 'uncovered classes:',collections.Counter(t[:2] for t in T if t[:2] not in WAY))
