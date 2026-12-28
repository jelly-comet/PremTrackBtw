"""Downloads the development demos: the Valve ones of dkmgaming/cs2-demos and awpy's fixtures.

    python fetch.py LISTING.json OUT_DIR

Every path is asked of seal.py first. A Valve demo doesn't say its map before it is
opened: only its header is read, and one on Cache is deleted unread, since Cache is sealed.
"""
import bz2, hashlib, json, os, sys, urllib.request
from concurrent.futures import ThreadPoolExecutor

from seal import MAPS, status

REV = "ea5dc4d320d83f0033dbac8527590132e7086ae1"
REPO = "dkmgaming/cs2-demos"
FIXTURES = "https://github.com/pnxenopoulos/awpy-fixtures/releases/download"
WANTED = ["hltv-de_nuke-221001", "hltv-de_mirage-2394170", "valve-de_mirage-472514809", "hltv-de_inferno-2395492", "faceit-de_mirage-6de46e85"]


def map_of(head):
    """The map a demo's header names."""
    names = ["de_ancient_night"] + MAPS + ["de_train", "de_overpass", "de_vertigo"]
    return min((m for m in names if m.encode() in head), key=lambda m: head.index(m.encode()), default="other")


def valve(file, out):
    name = file["path"].split("/")[-1].removesuffix(".bz2")
    assert status(f"{REPO}/{file['path']}") == "dev"
    demo = os.path.join(out, name)
    if os.path.exists(demo + ".map"):
        return open(demo + ".map").read()
    h, z, m = hashlib.sha256(), bz2.BZ2Decompressor(), None
    with urllib.request.urlopen(f"https://huggingface.co/datasets/{REPO}/resolve/{REV}/{file['path']}", timeout=60) as r, open(demo + ".part", "wb") as w:
        while b := r.read(1 << 20):
            h.update(b)
            while b:
                d = z.decompress(b)
                if m is None and d:
                    m = map_of(d[:4096])
                    if m not in MAPS or status(f"{REPO}/{file['path']}", m) != "dev":
                        break
                w.write(d)
                b = z.unused_data
                if z.eof and b:
                    z = bz2.BZ2Decompressor()
            else:
                continue
            break
    if m in MAPS and status(f"{REPO}/{file['path']}", m) == "dev":
        assert h.hexdigest() == file["lfs"]["oid"], "the checksum is another one"
        os.rename(demo + ".part", demo)
    else:
        os.remove(demo + ".part")
    open(demo + ".map", "w").write(m or "other")
    return m


def fixture(name, out):
    assert status(name + ".dem", hltv=name.split("-")[-1]) == "dev"
    demo = os.path.join(out, name + ".dem")
    if not os.path.exists(demo):
        urllib.request.urlretrieve(f"{FIXTURES}/{name}/{name}.dem", demo + ".part")
        os.rename(demo + ".part", demo)
    m = name.split("-")[1]
    open(demo + ".map", "w").write(m)
    return m


if __name__ == "__main__":
    listing, out = sys.argv[1:3]
    os.makedirs(out, exist_ok=True)
    files = [f for f in json.load(open(listing)) if ".dem" in f["path"] and status(f"{REPO}/{f['path']}") == "dev"]
    print(len(files), "Valve demos,", round(sum(f["size"] for f in files) / 1e9, 1), "GB packed", flush=True)

    def safe(work, x):
        for _ in range(3):
            try:
                return work(x, out)
            except Exception as e:
                why = e
        return f"FAILED {why}"

    with ThreadPoolExecutor(6) as pool:
        done = list(pool.map(lambda x: safe(fixture, x) if isinstance(x, str) else safe(valve, x), WANTED + files))
    print({m: done.count(m) for m in sorted(set(done), key=str)})
