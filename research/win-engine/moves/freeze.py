"""Fit the chosen version on all tuning events and save it.

    python freeze.py ROWS.npz PLACES.pkl FROZEN_DIR WAY MARGIN
"""
import gzip
import json
import os
import pickle
import sys
import numpy as np
import lightgbm as lgb
from build import WINDOW
from model import Data, fit


TABLES = ("sites", "centres", "walk", "vis")
PARTS = ("known", "move", "follow", "setoff")


def save(d, M, geo, way, margin):
    os.makedirs(d, exist_ok=True)
    B = {"full0": M["full"][0], "full1": M["full"][1], **{k: M[k] for k in PARTS}}
    for k, m in B.items():
        with gzip.GzipFile(f"{d}/{k}.txt.gz", "wb", mtime=0) as f:
            f.write(m.model_to_string(num_iteration=m.best_iteration).encode())
    np.savez_compressed(d + "/maps.npz", share=M["share"], names=np.array(list(geo)), num=np.array([g[0] for g in geo.values()]),
                        **{k: np.array([g[i] for g in geo.values()]) for i, k in enumerate(TABLES, 1)})
    json.dump({"way": way, "margin": margin, "move_seconds": WINDOW}, open(d + "/choice.json", "w"))


def load(d):
    c, z = json.load(open(d + "/choice.json")), np.load(d + "/maps.npz")
    m = {k: lgb.Booster(model_str=gzip.open(f"{d}/{k}.txt.gz").read().decode()) for k in ("full0", "full1") + PARTS}
    M = {"full": [m["full0"], m["full1"]], **{k: m[k] for k in PARTS}, "share": z["share"]}
    geo = {str(n): (int(k), *t) for n, k, *t in zip(z["names"], z["num"], *(z[k] for k in TABLES))}
    return M, geo, c


if __name__ == "__main__":
    rows, places, out, way, margin = sys.argv[1:6]
    geo = pickle.load(open(places, "rb"))
    D = Data(rows, geo)
    save(out, fit(D, np.flatnonzero(~D.check)), geo, way, float(margin))
