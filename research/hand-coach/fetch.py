"""Downloads the Valve matches seal.py calls dev, or for the exam the sealed ones, checked and unpacked.

    python fetch.py LISTING.json OUT_DIR dev|sealed

LISTING.json is Hugging Face's file listing of dkmgaming/cs2-demos at REV. Every
path is asked of seal.py again before it is opened, and a match sealed for the
win-chance engine is never downloaded. Each file's checksum has to be the listing's.
"""
import bz2, hashlib, json, os, sys, urllib.request
from concurrent.futures import ProcessPoolExecutor

from seal import engine_sealed, is_sealed

REV = "ea5dc4d320d83f0033dbac8527590132e7086ae1"
REPO = "dkmgaming/cs2-demos"


def allowed(path, which):
    return not engine_sealed(f"{REPO}/{path}") and not engine_sealed(path) and is_sealed(path) == (which == "sealed")


def get(file, out, which):
    path = file["path"]
    if not allowed(path, which):
        raise SystemExit(f"off limits: {path}")
    demo = os.path.join(out, path.split("/")[-1].removesuffix(".bz2"))
    if os.path.exists(demo):
        return "ok"
    for _ in range(4):
        try:
            h, z = hashlib.sha256(), bz2.BZ2Decompressor()
            with urllib.request.urlopen(f"https://huggingface.co/datasets/{REPO}/resolve/{REV}/{path}", timeout=60) as r, open(demo + ".part", "wb") as w:
                while b := r.read(1 << 20):
                    h.update(b)
                    while b:
                        w.write(z.decompress(b))
                        b = z.unused_data
                        if z.eof and b:
                            z = bz2.BZ2Decompressor()
            if h.hexdigest() != file["lfs"]["oid"] or not z.eof:
                raise ValueError("the checksum is another one")
            os.rename(demo + ".part", demo)
            return "ok"
        except Exception as e:
            why = e
    return f"FAILED: {why}"


if __name__ == "__main__":
    listing, out, which = sys.argv[1:4]
    assert which in ("dev", "sealed")
    os.makedirs(out, exist_ok=True)
    files = [f for f in json.load(open(listing)) if f["path"].endswith(".dem.bz2") and allowed(f["path"], which)]
    print(f"{len(files)} matches, {sum(f['size'] for f in files) / 1e9:.1f} GB", flush=True)
    with ProcessPoolExecutor(12) as pool:
        done = list(pool.map(get, files, [out] * len(files), [which] * len(files)))
    print(f"{done.count('ok')} ready")
    for f, d in zip(files, done):
        if d != "ok":
            print(f["path"], d)
    sys.exit(done.count("ok") < len(files))
