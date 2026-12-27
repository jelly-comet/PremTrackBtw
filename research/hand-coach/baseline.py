"""What each number is at each Premier rating, from the caches keys.py and flicks.py leave.

    python baseline.py [MATCH_TO_LEAVE_OUT] > baseline.json

A straight line per number, through every rated player-match, weighted by its
events. `spread` is how far one event is from its player's mean, which says how
sure a player's own number is; `players` how many rated player-matches it is from.
"""
import glob, json, os, sys

import numpy as np
import pandas as pd

import flicks
import keys


def line(match, player, rating, x):
    d = pd.DataFrame({"match": match, "player": player, "rating": rating, "x": np.asarray(x, float)}).dropna()
    d = d[d.rating > 0]
    seat = d.groupby(["match", "player"])
    b, a = np.polyfit(d.rating, d.x, 1)
    n = seat.x.transform("size")
    within = ((d.x - seat.x.transform("mean"))[n > 1] ** 2).sum() / (len(d[n > 1]) - (seat.size() > 1).sum())
    return {"at0": a, "per5000": 5000 * b, "spread": within ** 0.5, "events": len(d), "players": seat.ngroups}


def lines(leave_out=None):
    kept = lambda f: leave_out is None or leave_out not in f
    out = {}
    parts = [pd.read_pickle(f).assign(match=f) for f in sorted(glob.glob(keys.CACHE + "/*.pkl")) if kept(f)]
    for p in parts:
        p.attrs = {}
    e = pd.concat(parts, ignore_index=True)
    e = e[e.gun.isin(keys.RIFLES)]
    for name, x in zip(("fast", "prompt", "wait", "late"), keys.shipped(e).values()):
        out[name] = line(e.match, e.player, e.rating, x)
    files = [f for f in sorted(glob.glob(flicks.CACHE + "/*.npy")) if kept(f)]
    f = pd.concat([pd.DataFrame(np.load(p), columns=flicks.COLUMNS).assign(match=p) for p in files], ignore_index=True)
    out["low"] = line(f.match, f.person, f.rating, f.below > 1)
    out["miss"] = line(f.match, f.person, f.rating, np.minimum(f.miss, 3))
    return out


if __name__ == "__main__":
    print(json.dumps(lines(*sys.argv[1:2]), indent=1))
