"""Choose between the two ways to suggest a move, and the margin, on tuning events only.

    python tune.py ROWS.npz PLACES.pkl OUT_DIR
"""
import pickle
import sys
import time
import numpy as np
from model import Data, apply, fit, split_events
from score import fmt, report, rng95, selftest

if __name__ == "__main__":
    geo = pickle.load(open(sys.argv[2], "rb"))
    D, t0 = Data(sys.argv[1], geo), time.time()
    tun = np.flatnonzero(~D.check)
    if "--smoke" in sys.argv:
        tun = np.arange(len(D.y))
    side = split_events(D.event[tun], "outer")
    parts = {"A": [], "B": []}
    for s in (0, 1):
        tr, te = tun[side != s], tun[side == s]
        M = None
        for en in "AB":
            M = fit(D, tr, en, M)
            print(f"fold {s} engine {en} trees: forecast {[m.best_iteration for m in M['full']]}, suggestion "
                  f"{M['known' if en == 'A' else 'move'].best_iteration}, following {M['follow_' + en].best_iteration} [{time.time() - t0:.0f}s]", flush=True)
            parts[en].append(apply(M, D, te, en))
    T = {k: {c: np.concatenate([x[c] for x in v]) for c in v[0]} for k, v in parts.items()}
    pickle.dump(T, open(sys.argv[3] + "/tune.pkl", "wb"))
    q = T["A"]
    ll = -(q["y"] * np.log(q["p"]) + (1 - q["y"]) * np.log(1 - q["p"])).mean()
    print(f"forecast log loss {ll:.4f}, mean said {q['p'].mean():.4f} was {q['y'].mean():.4f} [{time.time() - t0:.0f}s]", flush=True)
    done = False
    for en in "AB":
        g = T[en]["gain"]
        for share in (.5, .33, .2, .1):
            m = np.quantile(g[g >= 0], 1 - share)
            L, ok, b, pfe = report(D, T[en], m, extras=False)
            if not done:
                done = True
                for k, (mu, sd, hit, cov) in selftest(b, *pfe).items():
                    print(f"self-test, {k}: finds {mu:+.2f} points (spread {sd:.2f}); range above zero in {hit:.0%}, range holds the truth in {cov:.0%}", flush=True)
            print(f"\n=== engine {en}, advice on {share:.0%}, margin {m:.4f} [{time.time() - t0:.0f}s]\n" + "\n".join(L), flush=True)
