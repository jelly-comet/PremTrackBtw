import sys,json,os,lzma,orjson,numpy as np
F,RAW,DIR,TMP=sys.argv[1:5];sys.argv=['x',RAW,TMP,'0'];sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
import lightgbm as lgb,feat,pickle,extract as ex3
Z=np.load(F);meta=Z['meta'];p=np.load(F+'.fullpred.npy');info,maps,sp,_,geo=pickle.load(open(F+'.info','rb'))
m=maps.index('de_mirage');te=np.flatnonzero((meta[:,4]==2)&(meta[:,3]==m));k=meta[te,0]*100+meta[te,1];best=[]
for q in np.unique(k):
    i=te[k==q];w=meta[i[0],2];z=p[i] if w else 1-p[i];s=meta[i,5]
    if not 60<=s[-1]<=100: continue
    mid=(s>15)&(s<s[-1]-8)
    if mid.any(): best.append((1-z[mid].min()-.3*abs(z[:4].mean()-.5),int(q)))
best.sort(reverse=True);print('mirage held-out rounds 60-100 s',len(best),'with loser at 70%+ mid-round',sum(b[0]>.7 for b in best));os.makedirs(TMP,exist_ok=True)
ex3.STEP=1;bst=lgb.Booster(model_file=F+'.full.lgb');done=0;seen=set()
for sc,q in best:
    mi,ri=q//100,q%100;name=info[mi][1][4]
    if mi in seen: continue
    seen.add(mi);ex3.one(RAW+'/'+name,TMP);z=np.load(TMP+'/'+name[:-8]+'.npz');M=z['M'];I=M[:,0]==ri;M=M[I];A=z['S'][I].reshape(-1,10,20);g=geo[m]
    fb=feat.feats((A,M,*g[:3]));e=bst.predict(np.column_stack(list(fb[:6])+[np.full(len(M),m,np.float32)]))
    t,c,b=fb[0].T.astype(float);l=t-c;o=1/(1+np.exp(-(-0.0517+.4948*l+.8138*b+.3014*b*l+3.6613*l/np.maximum(t+c,1))));o[c==0]=1;o[(t==0)&(b==0)]=0
    d=orjson.loads(lzma.decompress(open(RAW+'/'+name,'rb').read()));r=d['gameRounds'][ri];R=lambda *v:[round(float(x)) for x in v];fs=[]
    order=None
    for n,x in enumerate(M):
        f=min(r['frames'],key=lambda f:abs(f['seconds']-x[5]));P={u['steamID']:(u,s) for s,L in((2,'t'),(3,'ct')) for u in f[L]['players']}
        if order is None: order=list(P)
        fs.append(dict(t=round(float(x[5]),2),old=round(float(o[n]),3),new=round(float(e[n]),3),alive=R(*x[2:4]),bomb=R(*x[7:10]) if any(x[7:10]) else None,planted=bool(x[4]),p=[R(P[i][0]['x'],P[i][0]['y'],P[i][0]['z'],P[i][0]['viewX'],P[i][1],P[i][0]['hp']) for i in order if i in P]))
    dt=np.diff([f['t'] for f in fs]);end=(r['endTick']-r['freezeTimeEndTick'])/d['tickRate']
    J=dict(map='de_mirage',winner=2 if r['winningSide']=='T' else 3,end_reason=r['roundEndReason'],end_t=round(end,2),plant_t=next((round(b['seconds'],2) for b in r.get('bombEvents') or [] if b['bombAction']=='plant'),None),
      kills=[dict(t=round(u['seconds'],2),x=round(u['victimX']),y=round(u['victimY']),z=round(u['victimZ']),side=2 if u['victimSide']=='T' else 3) for u in r['kills'] or [] if u['tick']<=r['endTick']],frames=fs,
      note='old/new = T win chance. kills side and x,y,z are the victim. Held-out match (event never used for training); picked because it swings, not typical. Pro CS:GO positions, not CS2. ESTA, CC BY-SA 4.0, github.com/pnxenopoulos/esta',event=d['competitionName'])
    if len(fs)<60 or dt.max()>3 or dt.min()<0 or min(len(f['p']) for f in fs)<10: print('skip gap',dt.max(),dt.min());continue
    done+=1;pth=DIR+'/engine_round'+('' if done==1 else str(done))+'.json';json.dump(J,open(pth,'w'),separators=(',',':'))
    print(pth,'winner',J['winner'],J['end_reason'],J['end_t'],'plant',J['plant_t'],'dt median',np.median(dt),'max',dt.max(),'frames',len(fs));print([(f['t'],f['old'],f['new'],*f['alive']) for f in fs[::8]])
    if done==3: break
