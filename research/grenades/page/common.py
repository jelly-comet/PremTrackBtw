"""What the page's scripts share: the found lists, real development throws, and what makes a throw likely to be used."""
import os,glob,json,subprocess,numpy as np
from scipy.spatial import cKDTree
D=os.path.expanduser('~/.cache/prem-track-grenades/')
KINDS={'smoke':('smoke',),'flash':('flash',),'fire':('molotov','incendiary')}
GROUP=np.array([0,0,0,1,2,3,3,3,4,4,2,2,3,3,4,3,3,3,3,3,3,4,4],np.int8)   # stand, crouch, jump, run, run and jump: by search.rs WAYS, then MORE
LIKE=np.array([*range(10),4,4,5,6,9,6,6,7,6,6,7,9,9],np.uint8)   # the way in WAYS that MORE's are judged like
SIDE=np.array([0]*15+[90]*3+[-90]*3+[45,-45],np.float32)   # degrees to the left of the aim that the player runs
# Which ways a real throw can be: by how the player moved, and the buttons (1 left, .5 both, 0 right).
# From 10 on they are search.rs MORE: the search only tries them where found/more has a list (`find`'s last argument), else they are taken from players
TECH={('still',1):(0,),('still',.5):(1,),('still',0):(2,),('crouch',1):(3,),('jump',1):(4,8,9),('jump',0):(10,14,21,22),('jump',.5):(11,),('move',.5):(12,13,16,19),('move',1):(5,6,15,18),('move',0):(7,17,20)}
BLOCK=2*10**6   # throws looked at at once
T=np.dtype([('spot','<u4'),('yaw','<f4'),('x','<i2'),('y','<i2'),('z','<i2'),('ticks','<u2'),('pitch','<i2'),('loose','<u2'),('way','u1'),('bounces','u1')])

def far(n):
    """How far a player runs in n ticks from standing (release.rs, speed_up)."""
    f=v=0.
    for _ in range(n):
        b=v
        if v>0: v=max(0,v-max(v,80)*5.2/64)
        v+=min(245-v,5.5*245/64); f+=(b+v)/2/64
    return f

# How far from where the player starts the place is that a throw is counted from: where the grenade leaves the hand,
# and for a jump throw where the player is 0.1 s after the jump
REACH=np.zeros(256,np.float32);REACH[[5,12]]=far(7);REACH[[6,7,13,15,16,17,18,19,20]]=far(47);REACH[[9,14,21,22]]=far(40)+24.5

class Found:
    """A found list: only what a small slip of the aim doesn't spoil and no door or window is in the way of."""
    def __init__(s,m,kind,loose=20,all=False,rows=slice(None)):
        folder='v2' if os.path.exists(f'{D}found/v2/{m}-{kind}.bin') else 'v1'
        A=np.memmap(f'{D}found/{folder}/{m}-{kind}.bin',T,'r'); S=np.fromfile(f'{D}found/{folder}/{m}.spots','<f4').reshape(-1,4)
        s.places=S;s.count=len(A);A=A[rows];keep=[]
        for i in range(0,len(A),BLOCK):   # the lists are far bigger than what is kept of them
            a=np.array(A[i:i+BLOCK]);free=a['way']<128;a['way']&=127
            keep.append(a if all else a[free&(a['loose']<loose*10)&(s.off(a)>250)])
        s.raw=A=np.concatenate(keep) if keep else np.zeros(0,T);del keep
        n=len(A);s.way=A['way'].copy();s.group=GROUP[s.way]
        s.dist=np.zeros(n,np.float32);s.end=np.zeros((n,3),np.float32);s.hand=np.zeros((n,3),np.float32)
        for i in range(0,n,BLOCK):
            a=A[i:i+BLOCK];b=slice(i,i+BLOCK);s.dist[b]=s.off(a);r=REACH[a['way']];y=np.radians(a['yaw']+SIDE[a['way']]);p=S[a['spot']]
            for c,k in enumerate('xyz'): s.end[b,c]=a[k]
            s.hand[b]=np.stack([p[:,0]+r*np.cos(y),p[:,1]+r*np.sin(y),p[:,2]],-1)
    def off(s,a):
        """How far from the thrower these land."""
        p=s.places[a['spot']];return np.hypot(a['x']-p[:,0],a['y']-p[:,1])
    def spot(s,ix):
        """The standing places of these throws: x, y, z, hold."""
        return s.places[s.raw['spot'][ix]]
    def sees(s,m):
        """Whether the thrower sees the air above the landing."""
        out=[np.zeros(0,np.uint8)]
        for i in range(0,len(s.way),4*BLOCK):
            b=slice(i,i+4*BLOCK);q=np.concatenate([s.spot(b)[:,:3]+np.array([0,0,64],np.float32),s.end[b]+np.array([0,0,60],np.float32)],-1).astype('<f4')
            out.append(np.frombuffer(subprocess.run([D+'bin/sight',D+'csgo','de_'+m,'8'],input=memoryview(q).cast('B'),capture_output=True,check=True).stdout,np.uint8))
        return np.concatenate(out)

def near(E,C,r):
    """For each centre the throws that land within r of it, in order. Without a tree of all throws, which takes gigabytes."""
    if not len(C) or not len(E): return [np.zeros(0,int) for _ in C]
    t=cKDTree(C);i=np.concatenate([b+np.where(np.isfinite(t.query(E[b:b+BLOCK],distance_upper_bound=r+1,workers=8)[0]))[0] for b in range(0,len(E),BLOCK)])
    if not len(i): return [np.zeros(0,int) for _ in C]
    return [i[np.sort(np.array(j,int))] for j in cKDTree(E[i]).query_ball_point(C,r)]

def feats(F,see,ix):
    A=F.raw[ix];d=F.dist[ix]/1000;p=A['pitch']/10;h=F.spot(ix)[:,3].astype(int);w=LIKE[F.way[ix]];v=see[ix]==1
    return np.stack([np.ones(len(ix)),d,d*d,-p/30,(p/30)**2,A['ticks']/192,A['loose']/100,A['bounces']/5,h==0,h==1,*(w==k for k in range(1,10)),v,v*d],-1).astype(np.float32)

def cac():
    """The development demos of the CAC 2026 (cs2povarchive, Apache 2.0): the only ones that anything shipped may be made from."""
    return {r[1] for r in (l.rstrip('\n').split('\t') for l in open(D+'dev-list.tsv')) if 'cac' in r[2].lower()}

def real(m,kind,only=None):
    """Real throws of the development demos, or of those in `only`: way, place of the feet on the ground, landing, (demo, round), aim."""
    out=[]
    for demo,f in enumerate(sorted(glob.glob(f'{D}dumps1/de_{m}-*.jsonl'))):
        if only is not None and os.path.basename(f)[:-6].split('-',1)[1] not in only: continue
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

def aim_off(g,yaw,pitch):
    """How many degrees these aims are off the nearest of the players' in a known throw."""
    A=np.array([a for _,a in g['m']],float);turn=(np.asarray(yaw,float)[:,None]-A[:,0]+180)%360-180
    return np.hypot(turn*np.cos(np.radians(A[:,1])),np.asarray(pitch,float)[:,None]-A[:,1]).min(1)

def recipes(m,kind,G):
    """For each known throw the best of its real throws that also works as a recipe: standing there, with that aim and way,
    it lands within 40 units of where the players' did and has no door or window in the way. Some need an exact aim, which
    their `loose` says: players make those all the same. None if there is none. A dict of place, hold, way, yaw, pitch, landing, ticks, bounces and loose."""
    rows,of=[],[]
    for n,g in enumerate(G):
        for a,(yaw,pitch) in g['m']:
            for w in TECH.get(g['k'],()):
                r=REACH[w];to=np.radians(yaw+SIDE[w])
                rows.append((a[0]-r*np.cos(to),a[1]-r*np.sin(to),a[2],w,yaw,pitch));of.append(n)
    best=[None]*len(G)
    if not rows: return best
    out=subprocess.run([D+'bin/recipe',D+'csgo','de_'+m,str(list(KINDS).index(kind))],input='\n'.join(','.join('%.2f'%v for v in r) for r in rows),capture_output=True,text=True,check=True).stdout.split('\n')   # rounded as the page shows it
    for r,n,l in zip(rows,of,out):
        if l=='-': continue
        hold,x,y,z,ticks,bounces,loose,free=map(float,l.split()); off=np.linalg.norm(np.array([x,y,z])-G[n]['c'][3:])
        if off>40 or not free: continue
        c=min(loose,300)+off+(20 if GROUP[int(r[3])]>2 else 0)
        if best[n] is None or c<best[n]['cost']: best[n]=dict(cost=c,at=r[:3],hold=int(hold),way=int(r[3]),yaw=round(r[4]%360,2),pitch=round(r[5],2),end=(x,y,z),ticks=int(ticks),bounces=int(bounces),loose=loose)
    return best

cell=lambda a,w:np.floor(a/w).astype(np.int64)
key=lambda P,w,h:(cell(P[:,0],w)+4096)*8192*8192+(cell(P[:,1],w)+4096)*8192+cell(P[:,2],h)+4096

def best(F,score,most,land=64,stand=160,part=None,high=64):
    """For each landing place the best throws, one for each standing area and way. Of a part of the throws, if given."""
    ix=np.arange(len(F.way)) if part is None else part; out=[np.zeros(0,int)]
    x=cell(F.end[ix,0],land)
    for lo in range(int(x.min()),int(x.max())+1,8) if len(ix) else ():   # a strip of landing places at a time
        i=ix[(x>=lo)&(x<lo+8)]
        if not len(i): continue
        v=score[i];L=key(F.end[i],land,high);S=key(F.hand[i],stand,96)*5+np.minimum(F.group[i],3)
        o=np.lexsort((-v,S,L));a,b=L[o],S[o];j=o[np.r_[True,(a[1:]!=a[:-1])|(b[1:]!=b[:-1])]]
        o=np.lexsort((-v[j],L[j]));a=L[j][o];n=np.arange(len(a));begin=np.maximum.accumulate(np.where(np.r_[True,a[1:]!=a[:-1]],n,0))
        out.append(i[j[o[n-begin<most]]])
    return np.concatenate(out)

def holds(F,ix,G):
    """How many known throws a list holds: same way, standing within 64 and landing within 40."""
    E=F.end if ix is None else F.end[ix]; out=[]
    for g,i in zip(G,near(E,np.array([g['c'][3:] for g in G]).reshape(-1,3),40)):
        j=i if ix is None else ix[i]
        out.append(bool((np.isin(F.way[j],TECH.get(g['k'],()))&(np.linalg.norm(F.hand[j]-g['c'][:3],axis=1)<=64)&(np.linalg.norm(F.end[j]-g['c'][3:],axis=1)<40)).any()))
    return np.array(out,bool)

def choose(F,m,kind,most,weights):
    """The throws of a found list to show, by their place in it in order, and the score of all: for each landing place those
    that look most like ones players use (learn.py's `weights` file), each from another standing area."""
    see=F.sees(m);b=np.array(json.load(open(f'{os.path.dirname(os.path.abspath(__file__))}/{weights}')))
    score=np.concatenate([feats(F,see,np.arange(i,min(i+10**6,len(F.way))))@b for i in range(0,len(F.way),10**6)])
    if kind!='flash':   # settles or bursts on ground that players walk on
        G=F.places[:,:3];ground=cKDTree(G[:,:2])
        for i in range(0,len(F.way),BLOCK):
            e=F.end[i:i+BLOCK];nb=ground.query(e[:,:2],k=8,distance_upper_bound=70,workers=8)[1]
            score[i:i+BLOCK][~(np.abs(e[:,2][:,None]-np.append(G[:,2],1e9)[nb]-8)<32).any(1)]=-1e9
    # A flash goes off anywhere in the air, so its places are bigger: else there are too many for a page.
    # Two thirds from a standstill: those are the ones a player can repeat (EXAM.md, from the recipe alone)
    cells,high=(128,128) if kind=='flash' else (64,64);still=F.group<3
    k=np.concatenate([best(F,score,n,cells,part=np.where(part&(score>-1e8))[0],high=high) for part,n in((still,most-most//3),(~still,most//3))])
    return np.unique(k),score

def tool(m,name,rows,*a):
    """What one of the examples of cs2-throws says about each of these rows."""
    return subprocess.run([D+'bin/'+name,D+'csgo','de_'+m,*a],input='\n'.join(','.join('%.2f'%v for v in r) for r in rows),capture_output=True,text=True,check=True).stdout.split('\n')[:len(rows)]

def does(m,kind,ends,feet):
    """What throws that land there do: the views a smoke closes or the places a flash is seen from, and whether it blinds who throws it."""
    if kind=='smoke': return [c.split()[1:] for c in tool(m,'covers',ends,'8')],[0]*len(ends)
    if kind=='flash': R=[c.split() for c in tool(m,'covers',np.c_[ends,feet],'8','flash')];return [c[1:] for c in R],[int(c[0]) for c in R]
    return [[] for _ in ends],[0]*len(ends)
