"""Does good news during the move explain the link? Judge followers by their first seconds only.

    MOVE_SECONDS=8 python early.py ROWS.npz PLACES.pkl TABLE.pkl NPZ_DIR [PART]

Over 8 s, a teammate's kill can open the way: then winning causes the move. Little can happen in the first 2 or 3 s,
so here a player follows if they got at least 60 units a second closer to the suggested place by then, whatever came
later. A lasting link survives this, though weaker: some who set off turn back. An extra, not deciding.
"""
import pickle
import sys
import numpy as np
from build import WINDOW, dist
from model import BASE, Data, follow_x, split_events, train
from score import Boot, fmt

if __name__ == "__main__":
    D = Data(sys.argv[1], pickle.load(open(sys.argv[2], "rb")))
    T = pickle.load(open(sys.argv[3], "rb"))
    part = float((sys.argv[5:] or [.1])[0])
    g = T["A_gain"]
    a = np.flatnonzero((g >= np.quantile(g[g >= 0], 1 - part)) & (T["A"] != D.start[T["idx"]]))
    idx, sug = T["idx"][a], T["A"][a]
    at = {s: np.zeros((len(a), 3), np.float32) for s in (2, 3)}
    news = {s: np.zeros(len(a), bool) for s in at}
    for m in np.unique(D.match[idx]):
        z = np.load(f"{sys.argv[4]}/{D.info[m, 4]}.npz")
        S, ri = z["S"], z["M"][:, 0].astype(int)
        q = np.flatnonzero(D.match[idx] == m)
        first = np.searchsorted(ri, D.round[idx[q]])
        end = np.searchsorted(ri, D.round[idx[q]], "right") - 1
        r0, slot = first + D.t[idx[q]], D.i[idx[q]] + 5 * D.ct[idx[q]]
        for s in at:
            p = S[r0, slot, 1:4].copy()
            for k in range(1, s + 1):
                r = np.minimum(r0 + k, end)
                live = S[r, slot, 0] > 0
                p[live] = S[r, slot, 1:4][live]
            at[s][q] = p
            news[s][q] = (S[np.minimum(r0 + s, end), :, 0] < S[r0, :, 0]).any(1)
    to = D.centres[D.map[idx], sug]
    X = follow_x(D, idx, sug, np.zeros(len(idx), np.float32))
    half = split_events(D.series[idx].astype(str), "series")
    b, v = Boot(D.series[idx]), T["y"][a] - T["p"][a]
    print(f"moves of {WINDOW} s, advice on {part:.0%} without 'stay': {len(a)}; by the end of the move: {fmt(b.gap(v, T['A_f'][a].astype(float), T['A_e'][a]))}")
    for s in at:
        f = (dist(D.P[idx, :3], to) - dist(at[s], to) >= 60 * s).astype(float)
        e = np.zeros(len(a))
        for h in (0, 1):
            tr = half != h
            e[~tr] = train(BASE, X[tr], f[tr], split_events(D.series[idx][tr].astype(str), "stop")).predict(X[~tr])
        ct = D.ct[idx] == 1
        print(f"  set off within {s} s ({f.mean():.0%}; someone died by then in {news[s].mean():.0%}): {fmt(b.gap(v, f, e))}; "
              f"T {fmt(b.gap(v, f, e, ~ct))}; CT {fmt(b.gap(v, f, e, ct))}; nobody died by then {fmt(b.gap(v, f, e, ~news[s]))}; "
              f"arrived anyway, by the first {s} s: {f[T['A_f'][a]].mean():.0%} of followers", flush=True)
