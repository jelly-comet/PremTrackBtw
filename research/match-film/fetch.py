"""Downloads N dev matches for the film, checked, and names them by map. Cache is dropped unread.

    python fetch.py dev N OUT_DIR      # needs the listing (see seal.py) in ~/film/listing.json
"""
import bz2,hashlib,json,os,re,sys,urllib.request
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from seal import status,REPO
REV="ea5dc4d320d83f0033dbac8527590132e7086ae1"
want,n=sys.argv[1],int(sys.argv[2]); out=sys.argv[3]; os.makedirs(out,exist_ok=True)
fs=sorted((f for f in json.load(open(os.path.expanduser('~/film/listing.json'))) if f['path'].endswith('.dem.bz2') and status(f"{REPO}/{f['path']}")==want),key=lambda f:hashlib.sha256(f['path'].encode()).hexdigest())
print(len(fs),want)
for f in fs[:n]:
    name=f['path'].split('/')[-1][:-8]
    if any(name in x for x in os.listdir(out)): continue
    h,z=hashlib.sha256(),bz2.BZ2Decompressor(); tmp=os.path.join(out,name+'.part'); head=b''
    try:
        with urllib.request.urlopen(f"https://huggingface.co/datasets/{REPO}/resolve/{REV}/{f['path']}",timeout=60) as r,open(tmp,'wb') as w:
            while b:=r.read(1<<20):
                h.update(b)
                while b:
                    d=z.decompress(b); w.write(d)
                    if len(head)<4096: head+=d[:4096]
                    b=z.unused_data
                    if z.eof and b: z=bz2.BZ2Decompressor()
        assert h.hexdigest()==f['lfs']['oid']
        m=re.search(rb'(de_[a-z0-9_]+|cs_[a-z0-9_]+)',head); m=m.group(1).decode() if m else 'unknown'
        if m=='de_cache': os.remove(tmp); print('cache dropped'); continue
        os.rename(tmp,os.path.join(out,f"{m}-{name}.dem")); print(m,f['size']>>20,'MB',flush=True)
    except Exception as e: print('failed',e); os.path.exists(tmp) and os.remove(tmp)
