"""Advice from the win-chance engine itself (crates/engine), on events it was not trained on.

    MOVE_SECONDS=8 python newengine.py ROWS.npz PLACES.pkl NPZ_DIR FLAT_DIR CHANCES FROZEN_DIR

This engine sees all ten players, hidden enemies included, so its advice knows more than any player could.
It is not a version that could ship: it shows how much even such advice is worth, so it is an extra, not a pass.
FLAT_DIR: files by research/win-engine/train/extract.py for the engine's development events. CHANCES: built from chances.rs.
"""
import os
import pickle
import subprocess
import sys
import tempfile
import numpy as np
from build import WINDOW
from freeze import load
from model import BASE, Data, follow_x, options, split_events, train
from score import Boot, fmt, report

HELD_OUT = ("IEM Fall Europe 2021", "BLAST Premier Fall 2021", "IEM Katowice 2022", "DreamHack Masters Spring 2021")
ROW, HEAD, PLAYER, AT = 257, 57, 20, 14


def chances(tool, rows):
    with tempfile.TemporaryFile() as f:
        rows.astype(np.float32).tofile(f)
        f.seek(0)
        return np.frombuffer(subprocess.run([tool], stdin=f, capture_output=True, check=True).stdout, np.float32)


if __name__ == "__main__":
    rows, places, npz, flat, tool, frozen = sys.argv[1:7]
    D = Data(rows, pickle.load(open(places, "rb")))
    M, _, _ = load(frozen)
    n = len(D.y)
    best, second, gain, now = np.full(n, -1), np.zeros(n), np.full(n, -1.), np.full(n, np.nan)
    share = np.zeros(n)
    for m in np.flatnonzero(np.isin([D.event[np.searchsorted(D.match, k)] for k in range(len(D.info))], HELD_OUT)):
        name = D.info[m, 4]
        if not os.path.exists(f"{flat}/{name}.npz"):
            continue
        z, f = np.load(f"{npz}/{name}.npz"), np.load(f"{flat}/{name}.npz")
        at = {(a, b): k for k, (a, b) in enumerate(f["meta"][:, [0, 3]])}
        d = np.flatnonzero(D.match == m)
        ri, frame, start = z["M"][:, 0].astype(int), z["M"][:, 9].astype(int), {}
        for r in np.unique(ri):
            start[r] = np.flatnonzero(ri == r)[0]
        k = np.array([at.get((int(z["R"][r, 0]), frame[start[r] + t]), -1) for r, t in zip(D.round[d], D.t[d])])
        d, k = d[k >= 0], k[k >= 0]
        X = f["rows"][k]
        pos = X[:, HEAD:].reshape(-1, 10, PLAYER)[:, :, AT:AT + 3]
        off = np.abs(pos - D.P[d, None, :3]).sum(2)
        off += np.where((np.arange(10) >= 5)[None] == (D.ct[d] == 1)[:, None], 0, 1e9)
        slot = off.argmin(1)
        ok = off.min(1) < 1
        d, X, slot = d[ok], X[ok], slot[ok]
        o, p = options(M["share"], D, d)
        r, c = np.nonzero(o >= 0)
        Y = X[r]
        Y[:, 1] += WINDOW
        col = HEAD + slot[r] * PLAYER + AT
        for a in range(3):
            Y[np.arange(len(r)), col + a] = D.centres[D.map[d[r]], o[r, c], a]
        v = chances(tool, np.concatenate([X, Y]))
        v = np.where(np.concatenate([D.ct[d], D.ct[d[r]]]) == 1, 1 - v, v)
        now[d] = v[:len(d)]
        V = np.full(o.shape, -np.inf)
        V[r, c] = v[len(d):]
        b = V.argmax(1)
        two = (o >= 0).sum(1) >= 2
        i = np.arange(len(d))
        best[d] = np.where(two, o[i, b], -1)
        share[d] = p[i, b]
        gain[d] = np.where(two, np.maximum(V[i, b] - (np.where(o >= 0, V, 0) * p).sum(1) / np.maximum(p.sum(1), 1e-9), 0), -1)
    idx = np.flatnonzero(best >= 0)
    y, q = D.y[idx], np.clip(now[idx], 1e-4, 1 - 1e-4)
    full = sum(m.predict(np.column_stack([D.C[idx], D.P[idx], D.H[idx]])) for m in M["full"]) / 2
    ll = lambda x: -(y * np.log(x) + (1 - y) * np.log(1 - x)).mean()
    print(f"{len(idx)} decisions, {len(np.unique(D.match[idx]))} maps; log loss: engine {ll(q):.4f}, forecast used here {ll(full):.4f}")
    # who follows: learned on half of the series, used on the other half; the results of rounds are not involved
    F, f = follow_x(D, idx, best[idx], share[idx].astype(np.float32)), best[idx] == D.dest[idx]
    half = split_events(D.series[idx].astype(str), "series")
    e = np.zeros(len(idx))
    for s in (0, 1):
        tr = half != s
        e[~tr] = train(BASE, F[tr], f[tr], split_events(D.series[idx][tr].astype(str), "stop")).predict(F[~tr])
    b, v = Boot(D.series[idx]), y - full
    for part in (1, .5, .33, .2, .1):
        m = gain[idx] >= np.quantile(gain[idx], 1 - part)
        w = f * (1 - e) * m
        print(f"advice on {part:.0%} (margin {gain[idx][m].min():.4f}, followed {f[m].mean():.1%}): {fmt(b.gap(v, f, e, m))}; "
              f"against the engine's own forecast {fmt(b.gap(y - q, f, e, m))}; promised by the engine {100 * gain[idx][m].mean():.1f}", flush=True)
