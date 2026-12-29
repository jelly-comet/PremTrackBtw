"""Draws the maps' walkable floors by height: floor.py OUTDIR MAP...

Writes a picture for each, two for a map with one floor above another, and
maps.json with where on the map the pictures are."""
import sys,os,json,subprocess,numpy as np
from PIL import Image,ImageDraw,ImageFilter
D=os.path.expanduser('~/.cache/prem-track-grenades/')
SPLIT={'nuke':-500}
def draw(A,x0,y0,k,z0,z1,name):
    SS=2;im=Image.new('RGBA',(1024*SS,)*2);d=ImageDraw.Draw(im)
    c0,c1=np.array([38,88,98]),np.array([196,120,78])
    for a in sorted(A,key=lambda a:a[:,2].mean()):
        t=np.clip((a[:,2].mean()-z0)/max(z1-z0,1),0,1); q=[((x-x0)/k*SS,(y0-y)/k*SS) for x,y,_ in a]
        c=tuple((c0*(1-t)+c1*t).astype(int))+(255,); d.polygon(q,fill=c,outline=c)
    wide=im.getchannel('A').filter(ImageFilter.MaxFilter(13)); edge=Image.new('RGBA',im.size,(20,32,36,255)); edge.putalpha(wide)
    edge.alpha_composite(im); edge.resize((1024,1024),Image.LANCZOS).quantize(128).save(name,optimize=True)
out,maps=sys.argv[1],{}
for m in sys.argv[2:]:
    A=[np.array(l.split(','),float).reshape(-1,3) for l in subprocess.run([D+'bin/floor',D+'csgo','de_'+m],capture_output=True,text=True).stdout.split()]
    P=np.concatenate(A);lo,hi=P.min(0),P.max(0);size=max(hi[0]-lo[0],hi[1]-lo[1])*1.06
    x0,y0,k=(lo[0]+hi[0]-size)/2,(lo[1]+hi[1]+size)/2,size/1024
    z=SPLIT.get(m); maps[m]=[round(x0,1),round(y0,1),round(k,4)]+([z] if z else [])
    for part,B in ([('',A)] if z is None else [('',[a for a in A if a[:,2].mean()>=z]),('-lower',[a for a in A if a[:,2].mean()<z])]):
        draw(B,x0,y0,k,*np.percentile(np.concatenate(B)[:,2],[3,97]),f'{out}/{m}{part}.png')
json.dump(maps,open(out+'/maps.json','w'))
print(maps)
