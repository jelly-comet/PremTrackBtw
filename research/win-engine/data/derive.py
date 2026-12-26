"""Adds sight lines, walking distances and floor control to converted matches.

    python derive.py IN_DIR OUT_DIR MAPS_DIR MESH_DIR PROCS     writes OUT_DIR/<same name>.npz

Kept apart from the raw files, because an engine that runs on a player's computer has to
work these out itself. CS:GO matches use the CS2 geometry; README.md says how well that fits.
"""
import glob, json, os, sys, time
from multiprocessing import Pool
import numpy as np
from common import P
from maps import Map

EYE, CROUCHED, CHEST = 64.0, 46.0, 0.7        # as in crates/analysis/src/engagements.rs
SMOKE_UP, SMOKE_R = 60.0, 140.0
REBUILT = {("csgo", "de_train")}               # the CS2 map is a different place: only a third of kills had a clear line
_maps = {}


def get_map(game, name, built, meshes):
    if (game, name) not in _maps:
        _maps.clear()                          # one map at a time: the tables are large
        _maps[game, name] = Map(game, name, built, meshes)
    return _maps[game, name]


def hits_smoke(a, b, frame, z, tick, rnd):
    """Whether each segment a-b crosses a smoke that is up at that frame."""
    hit = np.zeros(len(a), bool)
    s = z["s"]
    if not len(s):
        return hit
    order = np.argsort(frame, kind="stable")
    fr = frame[order]
    for r, t0, t1, x, y, h in s:
        lo, hi = np.searchsorted(rnd, [r, r + 1])
        f0, f1 = lo + np.searchsorted(tick[lo:hi], t0), lo + np.searchsorted(tick[lo:hi], t1, side="right")
        k = order[np.searchsorted(fr, f0):np.searchsorted(fr, f1)]
        if len(k):
            c = np.array([x, y, h + SMOKE_UP], np.float32)
            ab, ac = b[k] - a[k], c - a[k]
            t = np.clip((ab * ac).sum(1) / np.maximum((ab * ab).sum(1), 1e-6), 0, 1)
            hit[k] |= ((ac - ab * t[:, None]) ** 2).sum(1) <= SMOKE_R ** 2
    return hit


def eyes(p):
    pos = p[..., P["x"]:P["z"] + 1]
    h = np.where(p[..., P["duck"]] > 0, CROUCHED, EYE)
    up = np.zeros_like(pos)
    up[..., 2] = h
    return pos + up, pos + up * CHEST


def sight(z, m):
    p, tick, rnd = z["p"], z["f_tick"], z["f_round"]
    alive = p[..., 0] > 0
    eye, chest = eyes(p)
    f, i, j = np.nonzero(alive[:, :5, None] & alive[:, None, 5:])
    et, ec, ct, cc = eye[f, i], eye[f, j + 5], chest[f, i], chest[f, j + 5]
    vis = lambda a, b: m.vis.is_visible_many(a.astype(np.float32), b.astype(np.float32), threads=1).to_numpy()
    los = np.zeros((len(p), 5, 5), np.uint8)
    head = vis(et, ec)
    r = np.flatnonzero(~head)                   # head hidden: try the chest, each way
    tc, cv = head.copy(), head.copy()
    tc[r], cv[r] = vis(et[r], cc[r]), vis(ec[r], ct[r])
    k = np.flatnonzero(tc | cv)                 # only clear lines can be cut by smoke
    sm = np.zeros((3, len(f)), bool)
    for q, (a, b) in enumerate(((et, ec), (et, cc), (ec, ct))):
        sm[q, k] = hits_smoke(a[k], b[k], f[k], z, tick, rnd)
    headc = head & ~sm[0]
    # A line to the head hidden by smoke can still reach the chest, so check that too.
    b1 = headc | (tc & ~sm[1] & ~head)
    b2 = headc | (cv & ~sm[2] & ~head)
    los[f, i, j] = b1 + 2 * b2 + 4 * tc + 8 * cv
    return los


def one(a):
    src, out, built, meshes = a
    if os.path.exists(out):
        return "done"
    z = dict(np.load(src))
    info = json.loads(str(z["info"]))
    if not os.path.exists(f"{built}/{info['game']}_{info['map']}.npz") or not os.path.exists(f"{meshes}/{info['map']}.mesh"):
        return "no map " + info["map"]
    m = get_map(info["game"], info["map"], built, meshes)
    alive = z["p"][..., 0] > 0
    W, S, B, K = m.walk(z["p"][..., P["x"]:P["z"] + 1], alive, z["f_bomb"])
    geo = dict(walk=W, walk_site=S, walk_bomb=B, ctrl=K.astype(np.float16))
    if (info["game"], info["map"]) not in REBUILT:
        geo["los"] = sight(z, m)
    os.makedirs(os.path.dirname(out), exist_ok=True)
    with open(out + ".part", "wb") as f:
        np.savez_compressed(f, **geo)
    os.replace(out + ".part", out)
    return "ok"


if __name__ == "__main__":
    src, out, built, meshes, n = *sys.argv[1:5], int(sys.argv[5])
    files = sorted(glob.glob(src + "/**/*.npz", recursive=True), key=lambda f: json.loads(str(np.load(f)["info"]))["map"])
    jobs = [(f, os.path.join(out, os.path.relpath(f, src)), built, meshes) for f in files]
    from collections import Counter
    c, t = Counter(), time.time()
    with Pool(n) as pool:
        for i, r in enumerate(pool.imap(one, jobs, 8), 1):
            c[r] += 1
            if i % 50 == 0 or i == len(jobs):
                print(i, dict(c), round(time.time() - t), "s", flush=True)
