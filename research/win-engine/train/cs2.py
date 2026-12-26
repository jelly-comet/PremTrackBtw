"""The match data thread's CS2 files in the layout of extract.py.

    python cs2.py CS2_DIR OUT_DIR

CS2_DIR holds .npz files as research/win-engine/data/FORMAT.md describes.
"""
import glob, json, os, sys
from multiprocessing import Pool

import numpy as np

from extract import EVERY, MAPS, clouds

CS2 = 100  # added to the map's number, so that rows say which game they are from
COLS = "hp armor helmet kit eq primary smoke flash he fire bomb blind scoped defusing x y z yaw vx vy".split()


def one(job):
    path, out = job
    z = np.load(path)
    info = json.loads(str(z["info"]))
    place = MAPS.index(info["map"] if info["map"] in MAPS else "other")
    c = {str(n): i for i, n in enumerate(z["p_cols"])}
    p = z["p"][..., [c[n] for n in COLS]].astype(np.float32)
    rnd, tick, smokes, fires = z["f_round"], z["f_tick"], z["s"], z["fi"]
    k = np.arange(len(rnd)) - np.searchsorted(rnd, rnd)
    nt, nct = (p[:, :5, 0] > 0).sum(1), (p[:, 5:, 0] > 0).sum(1)
    state = z["f_bomb_state"]
    keep = np.flatnonzero((k % EVERY == 0) & (nct > 0) & ((nt > 0) | (state == 2)) & (tick < z["r_end_tick"][rnd]))
    head = np.zeros((len(keep), 7), np.float32)
    head[:, 0], head[:, 1], head[:, 2] = CS2 + place, z["f_sec"][keep], state[keep]
    head[:, 3], head[:, 4:7] = np.maximum(z["f_plant"][keep], 0), z["f_bomb"][keep]
    rest = []
    for f in keep:
        up = smokes[(smokes[:, 0] == rnd[f]) & (smokes[:, 1] <= tick[f]) & (tick[f] < smokes[:, 2])]
        burning = fires[fires[:, 0] == f]
        rest.append(clouds([tuple(s[3:6]) for s in up]) + clouds([tuple(x[1:4]) for x in burning]))
    rows = np.concatenate([head, np.array(rest, np.float32), p[keep].reshape(len(keep), -1)], 1)
    meta = np.column_stack([rnd[keep], z["r_t_win"][rnd[keep]], tick[keep], k[keep]]).astype(np.int32)
    name = [info["map"], info["event"], info["series"] or info["match"], info["level"], info["source"]]
    np.savez(out, rows=rows, meta=meta, name=np.array(name))
    return "ok " + MAPS[place]


if __name__ == "__main__":
    src, out = sys.argv[1:]
    from collections import Counter
    jobs = [(f, f"{out}/{f.removeprefix(src).strip("/").replace("/", "_")}") for f in sorted(glob.glob(src + "/**/*.npz", recursive=True))]
    with Pool() as pool:
        print(Counter(pool.map(one, jobs)))
