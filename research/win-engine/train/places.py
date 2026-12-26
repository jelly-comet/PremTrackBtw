"""Picks each map's cells: points spread over where players go, and the bomb sites.

    python places.py ROWS_DIR RAW_DIR CS2_ROWS_DIR CS2_DIR OUT_JSON

The first two are ESTA's, the others from cs2.py, for maps that
ESTA lacks or that CS2 changed.

Uses development matches only. crates/engine/examples/tables.rs adds the
walking times and sight lines between the cells.
"""
import glob, json, lzma, os, sys
from multiprocessing import Pool

import numpy as np
import orjson
from sklearn.cluster import KMeans

from extract import HEAD, MAPS, PLAYER

CELLS, REGIONS, MATCHES = 448, 24, 60


def plants(raw):
    d = orjson.loads(lzma.decompress(open(raw, "rb").read()))
    return [(e["bombSite"], e["playerX"], e["playerY"], e["playerZ"]) for r in d["gameRounds"] or [] for e in r.get("bombEvents") or []
            if e.get("bombAction") == "plant" and e.get("bombSite") in ("A", "B")]


def cs2_plants(raw):
    z = np.load(raw)
    down = np.flatnonzero(z["f_bomb_state"] == 2)
    first = down[np.unique(z["f_round"][down], return_index=True)[1]]
    return [("AB"[z["r_site"][z["f_round"][f]]], *z["f_bomb"][f].tolist()) for f in first]


def one(job):
    name, files, raw, plants, ending = job
    at = []
    for f in files:
        p = np.load(f)["rows"][:, HEAD:].reshape(-1, PLAYER)
        at.append(p[p[:, 0] > 0][:, 14:17])
    at = np.concatenate(at)
    _, voxel, seen = np.unique((at / 64).round(), axis=0, return_inverse=True, return_counts=True)
    voxels = np.column_stack([np.bincount(voxel, at[:, i]) / seen for i in range(3)])
    voxels, seen = voxels[seen >= 3], seen[seen >= 3]
    scale = np.array([1, 1, 2])  # floors matter more than steps
    cells = KMeans(CELLS, n_init=1, random_state=0).fit(voxels * scale, sample_weight=seen**0.25).cluster_centers_ / scale
    # A real place near each centre, so that none sits inside a wall.
    cells = np.array([voxels[((voxels - c) ** 2 * [1, 1, 4]).sum(1).argmin()] for c in cells])
    regions = KMeans(REGIONS, n_init=4, random_state=0).fit(cells * scale).labels_
    p = [q for f in files[:25] for q in plants(f"{raw}/{os.path.basename(f)[:-4]}{ending}")]
    sites = [np.median([q[1:] for q in p if q[0] == s], 0).tolist() for s in "AB"]
    return name, {"cells": cells.tolist(), "regions": regions.tolist(), "sites": sites}


if __name__ == "__main__":
    rows, raw, cs2_rows, cs2_raw, out = sys.argv[1:]
    def by_map(folder):
        found = {m: [] for m in MAPS}
        for f in sorted(glob.glob(folder + "/*.npz")):
            found.setdefault(str(np.load(f)["name"][0]), []).append(f)
        return found

    esta, cs2 = by_map(rows), by_map(cs2_rows)
    jobs = [(m, esta[m][:MATCHES], raw, plants, ".xz") if esta[m] and m != "de_train" else (m, cs2[m][:MATCHES], cs2_raw, cs2_plants, ".npz") for m in MAPS]
    with Pool() as pool:
        maps = dict(pool.imap_unordered(one, [j for j in jobs if j[1]]))
    json.dump({m: maps[m] for m in MAPS if m in maps}, open(out, "w"))
    for m in maps:
        print(m, np.round(maps[m]["sites"]).tolist())
