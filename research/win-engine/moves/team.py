"""The trial's 10 s test again, for whole teams: when a team moves into a shape the engine likes better, do wins follow?

    MOVE_SECONDS=8 python team.py ROWS.npz PLACES.pkl TUNE_DIR

The engine values a team's five places from what that team could know. Only the places change between the two
values: players alive, health and clock stay as at the start, so losing a player cannot pass for a bad move.
"""
import pickle
import sys
import numpy as np
import lightgbm as lgb
from build import CTX, HID, NPLACE, WINDOW, dist
from model import BASE, Data, split_events, train
from score import Boot, fmt

TEAM = [k for k, c in enumerate(CTX) if not c.startswith(("me_", "mate"))]


def shape(D, first, place, alive):
    """[N,5] places into features of the shape."""
    m = D.map[first]
    pos = np.where(alive[:, :, None], D.centres[m[:, None], np.maximum(place, 0)], np.nan)
    with np.errstate(all="ignore"):
        c = np.nansum(pos, 1) / alive.sum(1)[:, None]
        a, b = (np.sort(dist(pos, D.sites[m, s][:, None]), 1) for s in (0, 1))
        spread = np.sqrt(np.nansum((pos - c[:, None]) ** 2, (1, 2)) / alive.sum(1))
        dd = dist(pos[:, :, None], pos[:, None]) + np.where(np.eye(5, dtype=bool), 1e9, 0)
        nn = np.sort(np.where(alive, np.nan_to_num(dd, nan=1e9).min(2), np.nan), 1)
    cnt = np.zeros((len(first), NPLACE), np.float32)
    r, k = np.nonzero(alive)
    np.add.at(cnt, (r, place[r, k]), 1)
    return np.column_stack([c, a, b, spread, nn, (a < 1000).sum(1), (b < 1000).sum(1), (a < b).sum(1), cnt]).astype(np.float32)


if __name__ == "__main__":
    D = Data(sys.argv[1], pickle.load(open(sys.argv[2], "rb")))
    T = pickle.load(open(sys.argv[3] + "/tune.pkl", "rb"))
    p = np.full(len(D.y), np.nan)
    p[T["idx"]] = T["p"]
    tun = np.flatnonzero(~D.check)
    key = D.rid[tun].astype(np.int64) * 4000 + D.t[tun] * 2 + D.ct[tun]
    u, first, g = np.unique(key, return_index=True, return_inverse=True)
    first = tun[first]
    n = len(u)
    now, new, alive = np.zeros((n, 5), int), np.zeros((n, 5), int), np.zeros((n, 5), bool)
    now[g, D.i[tun]], new[g, D.i[tun]], alive[g, D.i[tun]] = D.start[tun], D.dest[tun], True
    pf = np.bincount(g, p[tun]) / np.bincount(g)
    y, C = D.y[first], D.C[first][:, TEAM]
    S0, S1 = shape(D, first, now, alive), shape(D, first, new, alive)
    own_v = np.zeros((n, 5, 2), np.float32)
    own_v[g, D.i[tun]] = D.H[tun][:, [HID.index("me_vx"), HID.index("me_vy")]]
    full = np.column_stack([C, S0, D.H[first][:, :HID.index("me_e1")], own_v.reshape(n, 10), now])
    side, gain, exp = split_events(D.event[first], "outer"), np.zeros(n), np.zeros(n)
    for s in (0, 1):
        tr, te = side != s, side == s
        inner = split_events(D.event[first][tr])
        V = train(BASE, np.column_stack([C, S0])[tr], y[tr], inner)
        d = V.predict(np.column_stack([C, S1])) - V.predict(np.column_stack([C, S0]))
        gain[te] = d[te]
        exp[te] = train(dict(BASE, objective="regression"), full[tr], d[tr], inner).predict(full[te])
    b, extra, v = Boot(D.series[first]), gain - exp, y - pf
    hi, lo = extra > np.quantile(extra, 2 / 3), extra < np.quantile(extra, 1 / 3)
    ct = D.ct[first] == 1
    print(f"whole teams, {WINDOW} s: {n} moments, {len(np.unique(D.rid[first]))} rounds, {len(b.u)} series")
    for nm, m in (("both sides", ct | ~ct), ("T", ~ct), ("CT", ct)):
        slope = b.sums(extra * v * m) / b.sums(extra * extra * m)
        th = 100 * (b.sums(v * (hi & m)) / b.sums(1. * (hi & m)) - b.sums(v * (lo & m)) / b.sums(1. * (lo & m)))
        said = 100 * (extra[hi & m].mean() - extra[lo & m].mean())
        print(f"  {nm}: third that improved most v third that improved least: {fmt(th)} points, engine promised {said:.1f}; "
              f"share of a promised point that arrived: {slope[0]:.2f} ({np.percentile(slope[1:], 2.5):.2f} to {np.percentile(slope[1:], 97.5):.2f})")
