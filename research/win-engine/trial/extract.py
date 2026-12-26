import lzma,os,sys,glob,time,orjson,numpy as np
from multiprocessing import Pool
R,O=sys.argv[1],sys.argv[2];STOP=float(sys.argv[3])
# per player: alive,x,y,z,yaw,hp,armor,helmet,eq,util,kit,scoped,blind,rifle,awp,hasBomb,speed,enemy-spotted,smoke,molly
STEP=4
def one(f,O=O):
    o=O+'/'+os.path.basename(f)[:-8]+'.npz'
    try: d=orjson.loads(lzma.decompress(open(f,'rb').read()))
    except Exception: return 0
    S=[];M=[];plants=[]
    for ri,r in enumerate(d.get('gameRounds') or []):
        w=r.get('winningSide')
        if r.get('isWarmup') or w not in('T','CT'): continue
        for e in r.get('bombEvents') or []:
            if e.get('bombAction')=='plant' and e.get('bombSite') in('A','B'): plants.append((e['bombSite']=='B',e['playerX'],e['playerY'],e['playerZ']))
        pt=r.get('bombPlantTick');end=r.get('endTick') or 1e12;tr=d.get('tickRate') or 128
        for k,fr in enumerate(r.get('frames') or []):
            if k%STEP or fr['tick']>=end: continue
            T=(fr.get('t') or {}).get('players') or [];C=(fr.get('ct') or {}).get('players') or []
            if len(T)!=5 or len(C)!=5: continue
            pl=bool(fr.get('bombPlanted'));na=sum(p['hp']>0 for p in T);nc=sum(p['hp']>0 for p in C)
            if (not na and not pl) or not nc: continue
            row=[]
            for P,E in((T,C),(C,T)):
                ids={p['steamID'] for p in E}
                for p in P:
                    if p['hp']<=0: row+=[0]*20; continue
                    g=p.get('inventory') or []
                    row+=[1,p['x'],p['y'],p['z'],p['viewX'],p['hp'],p['armor'],p['hasHelmet'],p['equipmentValue'],p['totalUtility'],p['hasDefuse'],p['isScoped'],p['isBlinded'],
                      any(i['weaponClass']=='Rifle' for i in g),any(i['weaponName']=='AWP' for i in g),p['hasBomb'],abs(p['velocityX'])+abs(p['velocityY']),
                      sum(s in ids for s in p.get('spotters') or []),sum(i['weaponName']=='Smoke Grenade' for i in g),sum(i['weaponName'] in('Molotov','Incendiary Grenade') for i in g)]
            b=fr.get('bomb') or {}
            sm=fr.get('smokes') or []
            S.append(row);M.append([ri,w=='T',na,nc,pl,float(fr.get('seconds') or 0),(fr['tick']-pt)/tr if pl and pt else 0,b.get('x') or 0,b.get('y') or 0,b.get('z') or 0,len(sm),len(fr.get('fires') or [])])
    if S: np.savez(o,S=np.array(S,np.float32),M=np.array(M,np.float32),P=np.array(plants,np.float32).reshape(-1,4),info=np.array([d.get('mapName'),d.get('competitionName'),d.get('matchName'),str(d.get('matchDate')),os.path.basename(f)]))
    return len(S)
if __name__=='__main__':
    done=set();sizes={}
    with Pool(3) as p:
        while time.time()<STOP:
            fs=[]
            for f in glob.glob(R+'/*.xz'):
                s=os.path.getsize(f)
                if f not in done and sizes.get(f)==s: fs.append(f)
                sizes[f]=s
            fs=fs[:24]
            if not fs: time.sleep(.5); continue
            r=p.map(one,fs,1);done|=set(fs)
            print(len(done),sum(r),round(STOP-time.time()),flush=True)
