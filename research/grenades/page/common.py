"""What the page's scripts share: the found lists, real development throws, and what makes a throw likely to be used."""
import os,glob,json,subprocess,numpy as np
from scipy.spatial import cKDTree
D=os.path.expanduser('~/.cache/prem-track-grenades/')
KINDS={'smoke':('smoke',),'flash':('flash',),'fire':('molotov','incendiary')}
GROUP=np.array([0,0,0,1,2,3,3,3,4,4])   # stand, crouch, jump, run, run and jump: by search.rs WAYS
# Which ways a real throw can be: by how the player moved, and the buttons (1 left, .5 both, 0 right).
# 10 and 11 are search.rs MORE: only for throws taken from players, the search doesn't try them
TECH={('still',1):(0,),('still',.5):(1,),('still',0):(2,),('crouch',1):(3,),('jump',1):(4,8,9),('jump',0):(10,),('jump',.5):(11,),('move',1):(5,6),('move',0):(7,)}
T=np.dtype([('spot','<u4'),('yaw','<f4'),('x','<i2'),('y','<i2'),('z','<i2'),('ticks','<u2'),('pitch','<i2'),('loose','<u2'),('way','u1'),('bounces','u1')])

def far(n):
    """How far a player runs in n ticks from standing (release.rs, speed_up)."""
    f=v=0.
    for _ in range(n):
        b=v
        if v>0: v=max(0,v-max(v,80)*5.2/64)
        v+=min(245-v,5.5*245/64); f+=(b+v)/2/64
    return f

class Found:
    """A found list: only what a small slip of the aim doesn't spoil and no door or window is in the way of."""
    def __init__(s,m,kind,loose=20,all=False):
        folder='v2' if os.path.exists(f'{D}found/v2/{m}-{kind}.bin') else 'v1'
        A=np.fromfile(f'{D}found/{folder}/{m}-{kind}.bin',T); S=np.fromfile(f'{D}found/{folder}/{m}.spots','<f4').reshape(-1,4)
        s.places=S;s.count=len(A); free=A['way']<128; A['way']&=127
        P=S[A['spot']]; d=np.hypot(A['x']-P[:,0],A['y']-P[:,1])
        if not all: q=free&(A['loose']<loose*10)&(d>250); A,P,d=A[q],P[q],d[q]
        s.raw,s.spot,s.dist=A,P,d.astype(np.float32); s.way=A['way']; s.group=GROUP[s.way]
        s.end=np.stack([A[k] for k in'xyz'],-1).astype(np.float32)
        r=np.zeros(len(A),np.float32)
        for w,n in((5,7),(6,47),(7,47)): r[s.way==w]=far(n)
        r[s.way==9]=far(40)+24.5   # where a jump throw takes its place from: 0.1 s after the jump
        y=np.radians(A['yaw']); s.hand=np.stack([P[:,0]+r*np.cos(y),P[:,1]+r*np.sin(y),P[:,2]],-1).astype(np.float32)
    def sees(s,m):
        """Whether the thrower sees the air above the landing."""
        q=np.concatenate([s.spot[:,:3]+np.array([0,0,64],np.float32),s.end+np.array([0,0,60],np.float32)],-1).astype('<f4')
        return np.frombuffer(subprocess.run([D+'bin/sight',D+'csgo','de_'+m,'8'],input=q.tobytes(),capture_output=True).stdout,np.uint8)

def feats(F,see,ix):
    A=F.raw[ix];d=F.dist[ix]/1000;p=A['pitch']/10;h=F.spot[ix,3].astype(int);w=F.way[ix];v=see[ix]==1
    return np.stack([np.ones(len(ix)),d,d*d,-p/30,(p/30)**2,A['ticks']/192,A['loose']/100,A['bounces']/5,h==0,h==1,*(w==k for k in range(1,10)),v,v*d],-1).astype(np.float32)

def real(m,kind):
    """Real throws of the development demos: way, place of the feet on the ground, landing, (demo, round), aim."""
    out=[]
    for demo,f in enumerate(sorted(glob.glob(f'{D}dumps1/de_{m}-*.jsonl'))):
        for i,l in enumerate(open(f)):
            t=json.loads(l)
            if i==0: offset=t.get('server_tick_offset');continue
            if t['kind'] not in KINDS[kind]: continue
            s=t['state'];ev=[e['at'] for e in t['events'] if e['name']!='weapon_fire' and e.get('at')]
            if not ev and t.get('fire'): ev=[t['fire'].get('at')] if t['fire'].get('at') else []
            if not ev or not isinstance(s.get('tick'),list) or t['start'] not in s['tick'] or s['tick'].index(t['start'])<2: continue
            j=s['tick'].index(t['start']); g=lambda k,i=j:s[k][i] if isinstance(s.get(k),list) else s.get(k)
            air=not int(g('flags') or 0)&1; v=np.hypot(g('vx') or 0,g('vy') or 0)
            z=g('z')
            if air:  # the ground below: the last tick on it
                b=[i for i in range(j) if int(g('flags',i) or 0)&1]; z=g('z',b[-1]) if b else z-28
            b=g('throw_strength',j-1); b=1 if b is None or b>.75 else .5 if b>.25 else 0
            x,y,yaw,pitch=g('x'),g('y'),g('yaw'),g('pitch')
            # A jump throw takes place and aim from 0.1 s after the jump, not from when it leaves the hand: players look elsewhere by then
            when=[w for w in (s.get('stash_grenade_parameter_when') if isinstance(s.get('stash_grenade_parameter_when'),list) else [s.get('stash_grenade_parameter_when')]) if w]
            if air and when and offset is not None:
                w=float(np.float32(when[-1]))*64-offset;n=int(np.ceil(w-.001))
                if 0<=t['start']-w<12.8 and n-1 in s['tick'] and n in s['tick']:
                    p,q=s['tick'].index(n-1),s['tick'].index(n);f=w-(n-1)
                    x,y=(g(k,p)*(1-f)+g(k,q)*f for k in 'xy');yaw,pitch=g('yaw',p),g('pitch',p)
            out.append((('jump' if air else 'crouch' if (g('duck') or 0)>.5 else 'still' if v<5 else 'move',b),np.array([x,y,z,*ev[0]],float),(demo,t['round']),(yaw,pitch)))
    return out

def known(throws):
    """Throws made in at least two rounds: same way, standing and landing within 48."""
    G=[]
    for k,a,r,aim in throws:
        for g in G:
            if g['k']==k and np.linalg.norm(g['c'][:3]-a[:3])<48 and np.linalg.norm(g['c'][3:]-a[3:])<48: g['r'].add(r);g['m'].append((a,aim));break
        else: G.append({'k':k,'c':a,'r':{r},'m':[(a,aim)]})
    return [g for g in G if len(g['r'])>1]

def recipes(m,kind,G):
    """For each known throw the best of its real throws that also works as a recipe: standing there, with that aim and way,
    it lands within 40 units of where the players' did and has no door or window in the way. Some need an exact aim, which
    their `loose` says: players make those all the same. None if there is none. A dict of place, hold, way, yaw, pitch, landing, ticks, bounces and loose."""
    rows,of=[],[]
    for n,g in enumerate(G):
        for a,(yaw,pitch) in g['m']:
            for w in TECH.get(g['k'],()):
                r={5:far(7),6:far(47),7:far(47),9:far(40)+24.5}.get(w,0)
                rows.append((a[0]-r*np.cos(np.radians(yaw)),a[1]-r*np.sin(np.radians(yaw)),a[2],w,yaw,pitch));of.append(n)
    best=[None]*len(G)
    if not rows: return best
    out=subprocess.run([D+'bin/recipe',D+'csgo','de_'+m,str(list(KINDS).index(kind))],input='\n'.join(','.join('%.2f'%v for v in r) for r in rows),capture_output=True,text=True,check=True).stdout.split('\n')   # rounded as the page shows it
    for r,n,l in zip(rows,of,out):
        if l=='-': continue
        hold,x,y,z,ticks,bounces,loose,free=map(float,l.split()); off=np.linalg.norm(np.array([x,y,z])-G[n]['c'][3:])
        if off>40 or not free: continue
        c=min(loose,300)+off+(20 if 4<r[3]<10 else 0)
        if best[n] is None or c<best[n]['cost']: best[n]=dict(cost=c,at=r[:3],hold=int(hold),way=int(r[3]),yaw=round(r[4]%360,2),pitch=round(r[5],2),end=(x,y,z),ticks=int(ticks),bounces=int(bounces),loose=loose)
    return best

cell=lambda a,w:np.floor(a/w).astype(np.int64)
key=lambda P,w,h:(cell(P[:,0],w)+4096)*8192*8192+(cell(P[:,1],w)+4096)*8192+cell(P[:,2],h)+4096

def best(F,score,most,land=64,stand=160):
    """For each landing place the best throws, one for each standing area and way."""
    L=key(F.end,land,64);S=key(F.hand,stand,96)*5+np.minimum(F.group,3)
    o=np.lexsort((-score,S,L));a,b=L[o],S[o];j=o[np.r_[True,(a[1:]!=a[:-1])|(b[1:]!=b[:-1])]]
    o=np.lexsort((-score[j],L[j]));a=L[j][o];n=np.arange(len(a));begin=np.maximum.accumulate(np.where(np.r_[True,a[1:]!=a[:-1]],n,0))
    return j[o[n-begin<most]]

def holds(F,ix,G):
    """How many known throws a list holds: same way, standing within 64 and landing within 40."""
    n=0;out=[]
    H=F.hand[ix];E=F.end[ix];g=F.way[ix]
    trees={k:np.where(np.isin(g,TECH.get(k,())))[0] for k in {x['k'] for x in G}}; kt={k:cKDTree(H[i]) if len(i) else None for k,i in trees.items()}
    for x in G:
        i=trees[x['k']]
        near=kt[x['k']].query_ball_point(x['c'][:3],64) if len(i) else []
        out.append(bool(len(near)) and bool((np.linalg.norm(E[i[near]]-x['c'][3:],axis=1)<40).any()))
    return np.array(out)
