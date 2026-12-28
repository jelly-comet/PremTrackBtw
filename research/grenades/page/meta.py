import csv,math,json,os,random
P='page/'
rates=[]
for m in('mirage','dust2','nuke','anubis','ancient','inferno'):
    d=lambda r:math.dist([float(r['p'+k]) for k in 'xyz'],[float(r['r'+k]) for k in 'xyz'])
    R=[r for r in csv.DictReader(open(f'fa-{m}.csv')) if r['kind']=='smoke' and r['end']=='rest']
    print(m,len(R),sum(d(r)<20 for r in R)/len(R),{g:(sum(d(r)<20 for r in R if g in r['kind']) ) for g in('smoke',)})
    rates.append([m.capitalize(),round(100*sum(d(r)<20 for r in R)/len(R)-.0499,1),len(R)])
S=json.load(open(P+'mirage-smoke.json')); random.seed(5)
T=S['throws'];Q=S['spots'];used=[];out=[]
for w,n in((0,4),(4,3),(3,1),(2,1),(6,1)):
    c=[t for t in T if t[1]==w and t[9]<(14 if w!=6 else 30) and Q[t[0]][3]==0 and (t[7]>200 or w==2) and math.dist(t[4:6],Q[t[0]][:2])>(900 if w!=2 else 300) and S['names'][t[10]] not in('-',) and S['names'][Q[t[0]][4]]!='-']
    random.shuffle(c)
    for t in c:
        if n and all(math.dist(t[4:6],u[4:6])>(350 if w!=6 else 100) for u in out) and all(math.dist(Q[t[0]][:2],Q[u[0]][:2])>(300 if w!=6 else 60) for u in out): out.append(t);n-=1
    print(w,len(c),'left',n)
for t in out: print(S['names'][Q[t[0]][4]],'->',S['names'][t[10]],Q[t[0]],t[1:])
g=max(T,key=lambda t:0)
json.dump({'rates':rates,'tests':out,'start':[-400,-800],'disc':"On the practice matches the search found 184 of the 198 Mirage smokes that players threw in at least two rounds, and 835 of 878 thrown once, without being shown any of them. Found means: same way of throwing, standing within 64 units, landing within 40. Its full list is very long, 21 million throws, so this page shows only the steadiest for each place."},open(P+'meta.json','w'))
