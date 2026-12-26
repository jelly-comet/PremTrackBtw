"""Checks sight lines and walking distances against what players really did.

    python check.py RAW_DIR MAPS_DIR MESH_DIR [MATCHES_PER_MAP]

Sight: at a kill that went through no wall and no smoke, the killer must have a clear line to the victim.
As a contrast, the share of clear lines between all living enemies. Walking: a player who really went
from one place to another cannot have been faster than running speed (250 units a second).
"""
import collections, glob, json, sys
import numpy as np
from common import P
from derive import CHEST, EYE, get_map

src, built, meshes = sys.argv[1:4]
per = int(sys.argv[4]) if len(sys.argv) > 4 else 12
by = collections.defaultdict(list)
for f in sorted(glob.glob(src + "/**/*.npz", recursive=True)):
    i = json.loads(str(np.load(f)["info"]))
    by[i["game"], i["map"]].append(f)
print("map | matches | kills with a clear line | any two enemies | walks faster than 260 u/s, 1 s / 5 s / 10 s | no route | off the walkable area by 40+")
for (game, name), fs in sorted(by.items()):
    try:
        m = get_map(game, name, built, meshes)
    except FileNotFoundError:
        print(game, name, len(fs), "no map files")
        continue
    vis = lambda a, b: m.vis.is_visible_many(a.astype(np.float32), b.astype(np.float32), threads=2).to_numpy()
    K, rnd_a, rnd_b, fast, noroute, tot, off = [], [], [], [[], [], []], 0, 0, []
    for f in fs[:per]:
        z = np.load(f)
        p, sec, rnd = z["p"], z["f_sec"], z["f_round"]
        alive = p[..., 0] > 0
        k = z["k"]
        k = k[(k[:, 2] >= 0) & ((k[:, 2] < 5) != (k[:, 3] < 5)) & (k[:, 5] == 0) & (k[:, 6] == 0) & (np.abs(k[:, 7:10]).sum(1) > 0)]
        K.append(k)
        pos = p[..., P["x"]:P["z"] + 1]
        s = np.random.default_rng(0).choice(len(p), min(len(p), 1500), replace=False)
        a, b = s[(alive[s, 0:5].any(1))], None
        fr, i, j = np.nonzero(alive[a][:, :5, None] & alive[a][:, None, 5:])
        rnd_a.append(pos[a[fr], i]); rnd_b.append(pos[a[fr], j + 5])
        off.append(m.area(pos[alive][::50])[1])
        for q, gap in enumerate((2, 10, 20)):
            h = np.arange(0, len(p) - gap, 5)
            h = h[(rnd[h] == rnd[h + gap]) & (np.abs(sec[h + gap] - sec[h] - gap / 2) < .3)]
            # Slots of one frame hold where each player is now, and half of the other side where they went.
            fr, i = np.nonzero(alive[h] & alive[h + gap])
            X = np.zeros((len(fr), 10, 3), np.float32); A = np.zeros((len(fr), 10), bool)
            X[:, 0], X[:, 5] = pos[h[fr], i], pos[h[fr] + gap, i]
            A[:, [0, 5]] = True
            W = m.walk(X, A, np.zeros((len(fr), 3)))[0][:, 0, 5].astype(float)
            fast[q].append((W[W < 65535] / (gap / 2)) > 260)
            noroute += (W == 65535).sum(); tot += len(W)
    k = np.concatenate(K)
    up = np.array([0, 0, 1])
    e, v = k[:, 7:10] + up * EYE, k[:, 10:13]
    clear = vis(e, v + up * EYE) | vis(e, v + up * EYE * CHEST) | vis(e - up * 18, v + up * 46 * CHEST)
    a, b = np.concatenate(rnd_a), np.concatenate(rnd_b)
    base = vis(a + up * EYE, b + up * EYE) | vis(a + up * EYE, b + up * EYE * CHEST)
    print(f"{game} {name} | {min(per, len(fs))} | {clear.mean():.3f} of {len(k)} | {base.mean():.3f} | " +
          " / ".join(f"{np.concatenate(x).mean():.4f}" for x in fast) + f" | {noroute / tot:.4f} | {(np.concatenate(off) > 40).mean():.4f}", flush=True)
