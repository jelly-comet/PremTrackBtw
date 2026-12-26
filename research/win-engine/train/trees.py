"""Trains boosted trees with and without positions, and scores both.

    python trees.py DATA_DIR [OUT_DIR]

DATA_DIR holds gather.py's meta.npz and the features (features.f32, .names).
"""
import sys, time

import lightgbm as lgb
import numpy as np

PARAMS = dict(objective="binary", learning_rate=0.08, num_leaves=31, min_data_in_leaf=800, feature_fraction=0.25, bagging_fraction=0.5,
              bagging_freq=1, lambda_l2=20, max_bin=63, verbose=-1, num_threads=4)
COPIES = 4  # with other seeds; the engine averages their log-odds
CS2_WEIGHT = 3.0  # what a CS2 moment counts for next to a CS:GO one
TRIAL = dict(line.split("/")[::-1] for line in open(__file__.replace("train/trees.py", "trial/matches.txt")).read().split())


class Data:
    def __init__(self, folder):
        z = np.load(folder + "/meta.npz")
        m, self.names_of = z["meta"], z["names"]
        self.match, self.round, self.y, self.split, self.series, self.tick, self.frame = m.T
        names = open(folder + "/features.f32.names").read().split("\n")
        self.first, self.names = int(names[0]), names[1:-1]
        self.x = np.memmap(folder + "/features.f32", np.float32, "r").reshape(len(m), len(self.names))
        c = {n: i for i, n in enumerate(self.names)}
        self.t, self.ct, self.planted = (np.array(self.x[:, c[n]]) for n in ("t.alive", "ct.alive", "planted"))
        # On maps without tables, and CS:GO's old Train, positions mean nothing.
        self.cs2 = self.x[:, c["cs2"]] == 1
        maps = [i for i, n in enumerate(self.names[: self.first]) if n.startswith("de_")]
        self.known = (self.x[:, maps].sum(1) == 1) & (self.cs2 | (self.x[:, c["de_train"]] == 0))
        self.five = (self.t == 5) & (self.ct == 5) & (self.planted == 0)
        # The trial's 174 held-out matches, to compare with its results.
        self.trial = np.isin(self.match, [i for i, n in enumerate(self.names_of) if n[4] in TRIAL]) & (self.split == 2)


def loss(p, y):
    p = np.clip(p, 1e-4, 1 - 1e-4)
    return -(y * np.log(p) + (1 - y) * np.log(1 - p))


def formula(d):
    lead, down = d.t - d.ct, d.planted
    return 1 / (1 + np.exp(-(-0.0517 + 0.4948 * lead + 0.8138 * down + 0.3014 * down * lead + 3.6613 * lead / (d.t + d.ct))))


def auc(p, y):
    from sklearn.metrics import roc_auc_score
    return roc_auc_score(y, p)


def calibration(p, y, bins=15):
    b = np.minimum((p * bins).astype(int), bins - 1)
    return sum(abs(y[b == i].mean() - p[b == i].mean()) * (b == i).mean() for i in range(bins) if (b == i).any())


def spread(value, series, draws=1000):
    """The mean and its 95% range over whole series."""
    _, s = np.unique(series, return_inverse=True)
    n = s.max() + 1
    pick = np.random.default_rng(0).integers(0, n, (draws, n))
    total, count = np.bincount(s, value, n), np.bincount(s, minlength=n)
    return "%.4f (%.4f to %.4f)" % (value.mean(), *np.percentile(total[pick].sum(1) / count[pick].sum(1), [2.5, 97.5]))


SETS = {"CS:GO, trial's 174": lambda d: d.trial, "CS:GO, all four events": lambda d: d.split == 2,
        "CS2, ordinary players": lambda d: d.split == 3, "CS2, pro": lambda d: d.split == 4}


def report(d, p):
    """`p` maps a name to forecasts for all moments."""
    for title, pick in SETS.items():
        k = np.flatnonzero(pick(d))
        y, five, series = d.y[k], d.five[k], d.series[k]
        rounds = len(np.unique(d.match[k] * 1000 + d.round[k]))
        print(f"== {title}: {len(np.unique(d.match[k]))} matches, {rounds} rounds, {len(y)} moments")
        for name, q in p.items():
            q = q[k]
            print(f"{name:24s} loss {loss(q, y).mean():.4f} auc {auc(q, y):.4f} cal {calibration(q, y):.4f} | "
                  f"5v5 loss {loss(q[five], y[five]).mean():.4f} auc {auc(q[five], y[five]):.4f}")
        names = list(p)
        for a, b in zip(names, names[1:]):
            gain = loss(p[a][k], y) - loss(p[b][k], y)
            print(f"   {a} -> {b}: all {spread(gain, series)}  5v5 {spread(gain[five], series[five])}", flush=True)


def train(d, columns, keep, weight=1.0, params={}, rounds=3000):
    """Trains on the moments in `keep`; a CS2 moment counts `weight` times."""
    tr, va = np.flatnonzero((d.split == 0) & keep), np.flatnonzero((d.split == 1) & keep)
    w = lambda i: np.where(d.cs2[i], weight, 1.0)
    x = lgb.Dataset(d.x[tr][:, columns], d.y[tr], weight=w(tr), params=PARAMS | params, free_raw_data=True)
    v = lgb.Dataset(d.x[va][:, columns], d.y[va], weight=w(va), reference=x)
    return lgb.train(PARAMS | params, x, rounds, valid_sets=[v], callbacks=[lgb.early_stopping(40, verbose=False)])


def both(d, out=None):
    """The forecasts without and with positions, for every held-out moment."""
    held, p = np.flatnonzero(d.split >= 2), []
    for name, columns, keep in (("no_positions", np.arange(d.first), d.known | True), ("full", np.arange(len(d.names)), d.known)):
        start, odds = time.time(), 0
        for seed in range(COPIES):
            m = train(d, columns, keep, CS2_WEIGHT, dict(seed=seed))
            odds = odds + m.predict(d.x[held][:, columns], raw_score=True) / COPIES
            if out:
                m.save_model(f"{out}/{name}.{seed}.lgb")
        q = np.full(len(d.y), np.nan)
        q[held] = 1 / (1 + np.exp(-odds))
        p.append(np.where(d.known, q, p[0]) if p else q)
        print(name, f"{time.time() - start:.0f} s", flush=True)
    return p


if __name__ == "__main__":
    d = Data(sys.argv[1])
    plain, full = both(d, *sys.argv[2:])
    report(d, {"formula": formula(d), "no_positions": plain, "full": full})
    if sys.argv[2:]:
        np.savez(sys.argv[2] + "/forecasts.npz", no_positions=plain, full=full)
