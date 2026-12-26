"""Checks converted matches for things that cannot be true, and lists repeats.   python check_files.py DIR"""
import collections, glob, json, sys
from multiprocessing import Pool
import numpy as np
from common import P, is_sealed


def one(f):
    z = np.load(f)
    i = json.loads(str(z["info"]))
    p, rnd, k = z["p"], z["f_round"], z["k"]
    up = p[..., 0] > 0
    n = len(z["r_num"])
    last = np.searchsorted(rnd, np.arange(n), side="right") - 1
    dead = np.zeros((n, 2), int)
    for r, v in zip(k[:, 0].astype(int), k[:, 3]):
        dead[r, int(v > 4)] += 1
    win, why = z["r_t_win"], z["r_reason"]
    e = collections.Counter()
    e["sealed"] = int(is_sealed(i["source"], event=i["event"]))
    e["rounds"], e["moments"] = n, len(p)
    e["moments before freeze end or out of order"] = int((z["f_sec"] < 0).sum() + ((np.diff(z["f_tick"]) <= 0) & (np.diff(rnd) == 0)).sum())
    e["rounds not starting 5v5"] = int((up[np.searchsorted(rnd, np.arange(n))].sum(1) != 10).sum())
    e["winner does not fit how it ended"] = int((((why == 1) | (why == 3)) & (win == 0)).sum() + (((why == 2) | (why == 4) | (why == 5)) & (win == 1)).sum())
    e["won by kills, but the losers have two or more left"] = int(((why == 1) & (5 - dead[:, 1] > 1)).sum() + ((why == 2) & (5 - dead[:, 0] > 1)).sum())
    e["how it ended unknown"] = int((why == 0).sum())
    e["exploded or defused without a plant"] = int((((why == 3) | (why == 4)) & (z["r_plant_tick"] < 0)).sum())
    e["dead players coming back"] = int((up[1:] & ~up[:-1])[rnd[1:] == rnd[:-1]].sum())
    e["health or armor out of range"] = int((p[..., :2] > 100).sum() + (p[..., :2] < 0).sum())
    e["more than one bomb carrier"] = int((p[..., P["bomb"]].sum(1) > 1).sum())
    e["bomb at 0,0,0"] = int((z["f_bomb"] == 0).all(1).sum())
    e["no bomb carrier in the first moment"] = int((p[np.searchsorted(rnd, np.arange(n))][..., P["bomb"]].sum(1) == 0).sum())
    e["rounds longer than 160 s"] = int((z["f_sec"][last] > 160).sum())
    e["not a number"] = int(np.isnan(p).sum() + np.isnan(z["f_bomb"]).sum())
    mark = (i["map"], tuple(k[:12, 7:9].round().astype(int).ravel()))   # same first kills: same match
    return f, i, e, mark


if __name__ == "__main__":
    fs = sorted(glob.glob(sys.argv[1] + "/**/*.npz", recursive=True))
    tot, some, marks, maps = collections.Counter(), collections.Counter(), collections.defaultdict(list), collections.Counter()
    with Pool(3) as pool:
        for f, i, e, m in pool.imap_unordered(one, fs, 8):
            tot.update(e)
            maps[i["map"]] += 1
            some.update([k for k, v in e.items() if v])
            marks[m].append(f)
    print(len(fs), "matches", dict(maps))
    for k, v in tot.items():
        print(f"{v:>9}  {k}  ({some[k]} matches)")
    twins = [v for v in marks.values() if len(v) > 1]
    print(len(twins), "matches stored more than once")
    for v in twins:
        print("  ", *sorted(v))
