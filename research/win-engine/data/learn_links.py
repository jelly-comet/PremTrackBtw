"""Finds links between walkable areas that players use but the game's list lacks (ladders, ledges, gaps).

    python learn_links.py GAME RAW_DIR MAPS_DIR MESH_DIR [MATCHES_PER_MAP]

A link is added when players made the step within half a second at least 3 times in at least 2 matches,
and the known way round is more than twice as long. Writes MAPS_DIR/seen_links_GAME.json; then run maps.py again.
"""
import collections, glob, json, os, sys
from multiprocessing import Pool
import numpy as np
from common import P
from derive import get_map


def one(a):
    game, name, fs, built, meshes = a
    m = get_map(game, name, built, meshes)
    n, src = collections.Counter(), collections.defaultdict(set)
    bad = tot = 0
    for f in fs:
        z = np.load(f)
        p, rnd = z["p"], z["f_round"]
        alive, pos = p[..., 0] > 0, p[..., P["x"]:P["z"] + 1]
        h = np.flatnonzero(rnd[1:] == rnd[:-1])
        fr, i = np.nonzero(alive[h] & alive[h + 1])
        s, e = pos[h[fr], i], pos[h[fr] + 1, i]
        d = np.linalg.norm(s - e, axis=1)
        k = (d > 20) & (d < 200)
        s, e, d = s[k], e[k], d[k]
        (sa, sd), (ea, ed) = m.area(s), m.area(e)
        k = (sa != ea) & (sd < 60) & (ed < 60)
        s, e, d, sa, ea = s[k], e[k], d[k], sa[k], ea[k]
        X, A = np.zeros((len(s), 10, 3), np.float32), np.zeros((len(s), 10), bool)
        X[:, 0], X[:, 5] = s, e
        A[:, [0, 5]] = True
        w = m.walk(X, A, np.zeros((len(s), 3)))[0][:, 0, 5].astype(float)
        b = w > 2 * d + 100
        bad += b.sum(); tot += len(b)
        ids = m.z["ids"]
        for u, v in zip(ids[sa[b]].tolist(), ids[ea[b]].tolist()):
            n[u, v] += 1
            src[u, v].add(f)
    return name, [k for k, c in n.items() if c >= 3 and len(src[k]) >= 2], bad / max(tot, 1), len(fs)


if __name__ == "__main__":
    game, raw, built, meshes = sys.argv[1:5]
    per = int(sys.argv[5]) if len(sys.argv) > 5 else 40
    by = collections.defaultdict(list)
    for f in sorted(glob.glob(raw + "/**/*.npz", recursive=True)):
        i = json.loads(str(np.load(f)["info"]))
        if i["game"] == game and os.path.exists(f"{built}/{game}_{i['map']}.npz"):
            by[i["map"]].append(f)
    o = f"{built}/seen_links_{game}.json"
    seen = json.load(open(o)) if os.path.exists(o) else {}
    with Pool(3) as pool:
        for name, new, bad, k in pool.imap_unordered(one, [(game, m, fs[:per], built, meshes) for m, fs in by.items()]):
            seen[name] = sorted({tuple(x) for x in seen.get(name, [])} | set(new))
            print(name, k, "matches: steps with no short way %.4f," % bad, len(new), "links added", flush=True)
    json.dump(seen, open(o, "w"))
