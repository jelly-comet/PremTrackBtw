"""What the page says besides its throws: meta.py OUTDIR FROM_AIM_CSV_FOLDER; reads OUTDIR's lists and maps.json"""
import csv,math,json,os,random,sys,hashlib
out,fa=sys.argv[1:3]; maps=json.load(open(out+'/maps.json'))
rates=[]
for m in maps:
    f=f'{fa}/fa-{m}.csv'
    if not os.path.exists(f): continue
    R=[r for r in csv.DictReader(open(f)) if r['rx']!='NaN']
    d=lambda r,a:math.dist([float(r[a+k]) for k in 'xyz'],[float(r['r'+k]) for k in 'xyz'])
    def share(kinds,ends=None,a='p'):
        Q=[r for r in R if r['kind'] in kinds and (not ends or r['end'] in ends)]
        return [math.floor(1000*sum(d(r,a)<20 for r in Q)/len(Q))/10,len(Q)]
    rates.append([m.capitalize(),*share(('smoke',),('rest',)),share(('smoke',),('rest',),'b')[0],share(('flash','he')),share(('molotov','incendiary'))])
random.seed(5); tests=[]
WANT=[(0,4),(4,3),(3,1),(2,1),(6,1)]
S=json.load(open(out+'/mirage-smoke.json'));T,Q,N=S['throws'],S['spots'],S['names']
for w,n in WANT:
    c=[t for t in T if t[1]==w and t[9]<(14 if w!=6 else 30) and Q[t[0]][3]==0 and (t[7]>200 or w==2) and math.dist(t[4:6],Q[t[0]][:2])>(900 if w!=2 else 300) and '-' not in(N[t[10]],N[Q[t[0]][4]])]
    random.shuffle(c)
    for t in c:
        q=Q[t[0]]
        if n and all(math.dist(t[4:6],u['at'][:2])>(350 if w!=6 else 100) and math.dist(q[:2],u['spot'][:2])>(300 if w!=6 else 60) for u in tests):
            yaw=round(t[2]-360 if t[2]>180 else t[2],2); n-=1
            tests.append({'id':'mirage-'+hashlib.sha1(repr((q,yaw,t[3],w)).encode()).hexdigest()[:10],'map':'mirage','kind':'smoke','way':w,'spot':q[:4],'yaw':yaw,'pitch':t[3],'at':t[4:7],'from':N[q[4]],'to':N[t[10]]})
print(len(tests),'tests',rates)
disc=json.load(open(out+'/discovery.json')) if os.path.exists(out+'/discovery.json') else ''
json.dump({'maps':maps,'rates':rates,'tests':tests,'start':[-400,-800],'disc':disc},open(out+'/meta.json','w'))
