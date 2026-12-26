"""Tries the 12 versions METHOD.md allows on the tuning matches.

    python tune.py ROWS_DIR DECISIONS_DIR SECONDS     DECISIONS_DIR: `advice advise` for that length
"""
import json
import os
import sys

import numpy as np

from test import Boot, Data, follows, forecast, pick, rng, show, situation

rows, folder, seconds = sys.argv[1:4]
index = [r for r in json.load(open(rows + "/index.json")) if r["split"] in (1, 2) and os.path.exists(f"{folder}/{r['file']}")]
D = Data([(folder, rows, index, True)])
cache = folder + ".forecast.npy"
p = np.load(cache) if os.path.exists(cache) and len(np.load(cache)) == len(D.y) else forecast(D)
np.save(cache, p)
ll = lambda q: -np.mean(D.y * np.log(q) + (1 - D.y) * np.log(1 - q))
print(f"{len(index)} maps, {len(D.y)} decisions; log loss: engine {ll(np.clip(D.c('chance'), .001, .999)):.4f}, forecast {ll(p):.4f}", flush=True)
base = situation(D)
for how in sys.argv[4:] or ("gain", "sure"):
    best, s = pick(D, how)
    rows_ = s >= np.quantile(s, .5)
    F = {k: follows(D, base, best, k, rows_) for k in ("went", "reached")}
    for part in (.33, .2, .1):
        cut = np.quantile(s, 1 - part)
        a = np.flatnonzero(s >= cut)
        b, v = Boot(D.series[a]), (D.y - p)[a]
        g = {k: b.gap(v, F[k][1][a], F[k][0][a]) for k in F}
        z = {k: b.gap(D.S[a, 4], F[k][1][a], F[k][0][a]) for k in F}
        cs = b.gap(v, F["went"][1][a], F["went"][0][a], D.cs2[a])
        print(f"{seconds} s, by {how}, top {part:.0%} (margin {cut:.4f}), promised {100 * D.O[a, best[a], 2].mean():.1f}: set off {show(g['went'])}, CS2 {show(cs)}; "
              f"full {show(g['reached'])}; the round before {show(z['went'])}, {show(z['reached'])}", flush=True)
