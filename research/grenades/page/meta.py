"""What the page says besides its throws: meta.py OUTDIR; reads OUTDIR's lists and maps.json, and the sealed exam's results in exam.json"""
import math,json,os,random,sys,hashlib
out=sys.argv[1]; maps=json.load(open(out+'/maps.json'))
exam=json.load(open(os.path.dirname(os.path.abspath(__file__))+'/exam.json'))
# Once chosen they stay: the owner may be about to throw them
old=json.load(open(out+'/meta.json'))['tests'] if os.path.exists(out+'/meta.json') else []
random.seed(5); tests=list(old)
WANT=[(0,4),(4,4),(3,1),(6,1)]
S=json.load(open(out+'/mirage-smoke.json'));T,Q,N=S['throws'],S['spots'],S['names']
for w,n in WANT if not old else []:
    c=[t for t in T if t[1]==w and t[9]<(14 if w!=6 else 30) and Q[t[0]][3]<=(w==6) and (t[7]>200 or w==2) and math.dist(t[4:6],Q[t[0]][:2])>(900 if w!=2 else 300) and '-' not in(N[t[10]],N[Q[t[0]][4]])]
    random.shuffle(c)
    for t in c:
        q=Q[t[0]]
        if n and all(math.dist(t[4:6],u['at'][:2])>(350 if w!=6 else 100) and math.dist(q[:2],u['spot'][:2])>(300 if w!=6 else 60) for u in tests):
            yaw=round(t[2]-360 if t[2]>180 else t[2],2); n-=1
            tests.append({'id':'mirage-'+hashlib.sha1(repr((q,yaw,t[3],w)).encode()).hexdigest()[:10],'map':'mirage','kind':'smoke','way':w,'spot':q[:4],'yaw':yaw,'pitch':t[3],'at':t[4:7],'from':N[q[4]],'to':N[t[10]]})
print(len(tests),'tests')
# Only maps that reach every goal of the sealed exam (EXAM.md)
good={r[0].lower() for r in exam['discovery']['smokes'] if r[1]*100>=r[2]*exam['discovery']['pass']}&{r[0].lower() for r in exam['landing'] if r[1]>=95}
have={m:v for m,v in maps.items() if m in good and all(os.path.exists(f'{out}/{m}-{k}.json') for k in('smoke','flash','fire'))}
json.dump({'maps':have,'exam':exam,'tests':tests,'start':['dust2',-311,1453]},open(out+'/meta.json','w'))
