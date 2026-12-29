"""What the page says besides its throws: meta.py OUTDIR; reads OUTDIR's lists and maps.json, and the sealed exam's results in exam.json"""
import math,json,os,random,sys,hashlib
out=sys.argv[1]; maps=json.load(open(out+'/maps.json'))
exam=json.load(open(os.path.dirname(os.path.abspath(__file__))+'/exam.json'))
# The owner wants all maps on the page, also those short of a goal of the sealed exam or without a test (EXAM.md); it says so there.
have={m:v for m,v in maps.items() if all(os.path.exists(f'{out}/{m}-{k}.json') for k in('smoke','flash','fire'))}
# Those that reach every goal
good={r[0].lower() for r in exam['discovery']['smokes'] if r[1]*100>=r[2]*exam['discovery']['pass']}&{r[0].lower() for r in exam['landing'] if r[1]>=95}
# The owner's throws in the game (EXAM.md): for ten places on each of those, drawn at random, the smoke the page puts first there.
# Once chosen they stay: the owner may be about to throw them
old=json.load(open(out+'/meta.json'))['tests'] if os.path.exists(out+'/meta.json') else []
tests=[t for t in old if t['map'] in have]
PEN=[0,6,6,8,6,45,45,55,70,70,8,8,45,55,70,60,60,60,60,60,60,75,75]   # as in index.html
for m in [m for m in have if m in good] if not tests else []:
    S=json.load(open(f'{out}/{m}-smoke.json'));T,Q,N=S['throws'],S['spots'],S['names'];rng=random.Random('50 throws '+m);mine=[]
    while len(mine)<10:
        at=rng.choice(T)[4:7]
        near=[t for t in T if math.dist(t[4:6],at[:2])<=70 and abs(t[6]-at[2])<64]
        t=min(near,key=lambda t:math.dist(t[4:6],at[:2])*.6+(0,8,15)[Q[t[0]][3]]+min(t[9],40)+PEN[t[1]]-15*t[13]-(70+2*min(t[14],30) if t[14] else 0));q=Q[t[0]]
        if any(math.dist(t[4:6],u['at'][:2])<300 for u in mine): continue
        yaw=round(t[2]-360 if t[2]>180 else t[2],2)
        mine.append({'id':m+'-'+hashlib.sha1(repr((q[:4],yaw,t[3],t[1])).encode()).hexdigest()[:10],'map':m,'kind':'smoke','way':t[1],'spot':q[:4],'yaw':yaw,'pitch':t[3],'at':t[4:7],'from':N[q[4]],'to':N[t[10]],
            'more':[t[7],t[8],t[9],[N[x] if i%3 else x for i,x in enumerate(t[11])]]})
    tests+=mine
print(len(tests),'tests')
json.dump({'maps':have,'exam':exam,'tests':tests,'start':['dust2',-311,1453]},open(out+'/meta.json','w'))
