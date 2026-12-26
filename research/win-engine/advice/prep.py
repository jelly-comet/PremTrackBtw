"""Matches in the match data format to flat files the Rust part reads.

    python prep.py IN_DIR OUT_DIR [--split]

Every half second is one row in the layout of crates/engine/src/rows.rs, plus who was spotted.
--split adds which matches the engine trained on (research/win-engine/train/gather.py) to OUT_DIR/index.json.
Matches already written are kept.
"""
import glob
import hashlib
import json
import os
import re
import sys
from collections import Counter
from multiprocessing import Pool

import numpy as np

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "train"))
from extract import MAPS, clouds
from gather import DEV, STOP, event

COLS = "hp armor helmet kit eq primary smoke flash he fire bomb blind scoped defusing x y z yaw vx vy".split()
KNOWN = {"csgo": set(MAPS[:8]) - {"de_train"}, "cs2": set(MAPS[:10])}


def economy(z):
    """What everyone in the server knows about each side's money: per round and side a small key."""
    keys, streak, last = [], {}, None
    for r in range(len(z["r_num"])):
        t = frozenset(z["r_player"][r, :5].tolist())
        new = last is None or len(t & last) < 3
        if new:
            streak, since = {0: 0, 1: 0}, 0
        keys.append([min(since, 2) * 5 + min(streak[s], 4) for s in (0, 1)])
        won = 0 if z["r_t_win"][r] else 1
        streak[won], streak[1 - won] = 0, streak[1 - won] + 1
        since, last = since + 1, t
    return np.array(keys)


def one(job):
    path, out = job
    z = np.load(path)
    info = json.loads(str(z["info"]))
    if info["map"] not in KNOWN[info["game"]]:
        return None
    rec = dict(file=os.path.basename(out), map=info["map"], game=info["game"], level=info["level"], event=info["event"],
               series=f"{info['game']}|{info['event']}|{info['series'] or info['match']}", source=info["source"],
               teams=[str(z["teams"][t]) for t in z["r_team"][0]])   # T and CT in the first round, empty in ordinary matches
    if os.path.exists(out):
        return rec
    c = {str(n): i for i, n in enumerate(z["p_cols"])}
    p = z["p"][..., [c[n] for n in COLS]].astype(np.float32)
    rnd, tick, smokes, fires = z["f_round"].astype(int), z["f_tick"], z["s"], z["fi"]
    F, R = len(rnd), len(z["r_num"])
    row = np.zeros((F, 257), np.float32)
    row[:, 0] = MAPS.index(info["map"]) + 100 * (info["game"] == "cs2")
    row[:, 1], row[:, 2] = z["f_sec"], z["f_bomb_state"]
    row[:, 3], row[:, 4:7] = np.maximum(z["f_plant"], 0), z["f_bomb"]
    burning = np.split(fires[:, 1:4], np.searchsorted(fires[:, 0], np.arange(1, F))) if len(fires) else [()] * F
    for f in range(F):
        up = smokes[(smokes[:, 0] == rnd[f]) & (smokes[:, 1] <= tick[f]) & (tick[f] < smokes[:, 2])]
        row[f, 7:57] = clouds([tuple(s[3:6]) for s in up]) + clouds([tuple(x) for x in burning[f]])
    row[:, 57:] = p.reshape(F, -1)
    spot = z["spot"]
    seen = np.concatenate([(spot & 1).astype(bool).any(2), (spot & 2).astype(bool).any(1)], 1) & (p[:, :, 0] > 0)
    over = tick >= z["r_end_tick"][rnd]
    first = np.searchsorted(rnd, np.arange(R))
    full = (p[first.clip(0, F - 1), :, 0] > 0).all(1) & (z["r_bots"] == 0)
    R_ = np.column_stack([z["r_t_win"], full, z["r_t_score"], z["r_ct_score"], economy(z), z["r_t_eq"], z["r_ct_eq"],
                          first, np.append(first[1:], F)]).astype(np.float32)
    F_ = np.column_stack([rnd, over, (seen << np.arange(10)).sum(1)]).astype(np.float32)
    with open(out + ".tmp", "wb") as o:
        np.array([R, F], np.int32).tofile(o)
        R_.tofile(o)
        np.concatenate([F_, row], 1).tofile(o)
    os.replace(out + ".tmp", out)
    return rec


def splits(index, files):
    """As gather.py: 0 trained the engine, 1 only decided when training stopped, 2 to 4 held out."""
    infos = [json.loads(str(np.load(f)["info"])) for f in files]
    size = Counter(event(i["event"]) for i in infos if i["game"] == "csgo")
    side, stop = {e: 2 for e in size if e in DEV}, 0
    for e in sorted(size, key=lambda e: hashlib.md5(("stop" + e).encode()).hexdigest()):
        if e not in side:
            side[e] = 1 if stop < STOP * sum(size.values()) else 0
            stop += size[e] * side[e]
    part = lambda s: hashlib.md5(s.encode()).digest()[0] / 256
    out = {}
    for i in infos:
        if i["game"] == "csgo":
            q = side[event(i["event"])]
        elif i["event"] == "CAC 2026":
            q = 4
        elif i["level"] == "pro":
            q = int(i["event"] != "unknown" and part(i["event"]) < .12)
        else:
            u = part(i["source"].split("/", 2)[2])
            q = 3 if u < .25 else 1 if u < .35 else 0
        out[i["source"]] = q
    print("splits", Counter((i["game"], out[i["source"]]) for i in infos))
    for r in index:
        r["split"] = out[r["source"]]


if __name__ == "__main__":
    src, dst = sys.argv[1:3]
    os.makedirs(dst, exist_ok=True)
    files = sorted(glob.glob(src + "/**/*.npz", recursive=True))
    jobs = [(f, dst + "/" + re.sub(r"[^\w.-]", "_", os.path.relpath(f, src)[:-4]) + ".rows") for f in files]
    with Pool(4) as pool:
        index = [r for r in pool.imap(one, jobs, 4) if r]
    if "--split" in sys.argv:
        splits(index, files)
    json.dump(index, open(dst + "/index.json", "w"), indent=0)
    print(len(files), "files,", len(index), "on known maps")
