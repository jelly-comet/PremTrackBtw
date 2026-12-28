"""Draws a map's floor by height: floor.py map; prints the frame x0,y0,scale"""
import sys,os,subprocess,numpy as np
from PIL import Image,ImageDraw,ImageFilter
m=sys.argv[1];D=os.path.expanduser('~/.cache/prem-track-grenades/')
A=[np.array(l.split(','),float).reshape(-1,3) for l in subprocess.run([D+'bin/floor',D+'csgo','de_'+m],capture_output=True,text=True).stdout.split()]
P=np.concatenate(A);lo,hi=P.min(0),P.max(0);size=max(hi[0]-lo[0],hi[1]-lo[1])*1.06;x0=(lo[0]+hi[0]-size)/2;y0=(lo[1]+hi[1]+size)/2;k=size/1024
z0,z1=np.percentile(P[:,2],[3,97]);SS=2
im=Image.new('RGBA',(1024*SS,)*2);d=ImageDraw.Draw(im)
c0,c1=np.array([38,88,98]),np.array([196,120,78])
for a in sorted(A,key=lambda a:a[:,2].mean()):
    t=np.clip((a[:,2].mean()-z0)/max(z1-z0,1),0,1); q=[((x-x0)/k*SS,(y0-y)/k*SS) for x,y,_ in a]
    c=tuple((c0*(1-t)+c1*t).astype(int))+(255,); d.polygon(q,fill=c,outline=c)
al=im.getchannel('A'); wide=al.filter(ImageFilter.MaxFilter(13)); edge=Image.new('RGBA',im.size,(20,32,36,255)); edge.putalpha(wide)
edge.alpha_composite(im); edge.resize((1024,1024),Image.LANCZOS).save(f'page/{m}.png',optimize=True)
print(m,round(x0,1),round(y0,1),round(k,4))
