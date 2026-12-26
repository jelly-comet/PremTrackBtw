"""Trains boosted trees with and without positions, and scores both.

    python trees.py DATA_DIR [OUT_DIR]

DATA_DIR holds gather.py's meta.npz and the features (features.f32, .names).
"""
import sys, time

import lightgbm as lgb
import numpy as np

PARAMS = dict(objective="binary", learning_rate=0.1, num_leaves=31, min_data_in_leaf=800, feature_fraction=0.3, bagging_fraction=0.5,
              bagging_freq=1, lambda_l2=20, max_bin=63, verbose=-1, num_threads=4, seed=1)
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


def report(d, p):
    """`p` maps a name to forecasts for the development moments (split 2)."""
    dev = d.split == 2
    for title, keep in (("trial's 174", d.trial[dev]), ("all development", np.ones(dev.sum(), bool))):
        y, five, series = d.y[dev][keep], d.five[dev][keep], d.series[dev][keep]
        print(f"== {title}: {len(np.unique(d.match[dev][keep]))} matches, {len(y)} moments")
        for name, q in p.items():
            q = q[keep]
            print(f"{name:24s} loss {loss(q, y).mean():.4f} auc {auc(q, y):.4f} cal {calibration(q, y):.4f} | "
                  f"5v5 loss {loss(q[five], y[five]).mean():.4f} auc {auc(q[five], y[five]):.4f}")
        names = list(p)
        for a, b in zip(names, names[1:]):
            gain = loss(p[a][keep], y) - loss(p[b][keep], y)
            print(f"   {a} -> {b}: all {spread(gain, series)}  5v5 {spread(gain[five], series[five])}", flush=True)


def train(d, columns, params={}, rounds=3000):
    tr, va = np.flatnonzero(d.split == 0), np.flatnonzero(d.split == 1)
    x = lgb.Dataset(d.x[tr][:, columns], d.y[tr], params=PARAMS | params, free_raw_data=True)
    v = lgb.Dataset(d.x[va][:, columns], d.y[va], reference=x)
    return lgb.train(PARAMS | params, x, rounds, valid_sets=[v], callbacks=[lgb.early_stopping(40, verbose=False)])


if __name__ == "__main__":
    d = Data(sys.argv[1])
    dev = np.flatnonzero(d.split == 2)
    p = {"formula": formula(d)[dev]}
    for name, columns in (("no_positions", range(d.first)), ("full", range(len(d.names)))):
        start, columns = time.time(), np.array(columns)
        m = train(d, columns)
        p[name] = m.predict(d.x[dev][:, columns])
        print(name, m.best_iteration, "trees", f"{time.time() - start:.0f} s", flush=True)
        if sys.argv[2:]:
            m.save_model(f"{sys.argv[2]}/{name}.lgb")
            np.save(f"{sys.argv[2]}/{name}.npy", p[name])
    gain = sorted(zip(m.feature_importance("gain"), np.array(d.names)[columns]), reverse=True)
    print([(n, round(g / gain[0][0], 3)) for g, n in gain[:45]])
    report(d, p)
