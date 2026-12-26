"""Trains the model that places unseen enemies in regions, one after the other.

    python guess.py TRAIN.f32 TEST.f32 OUT.bin

Both files come from `advice guesses`. Outcomes of rounds are not involved.
"""
import os
import sys

import lightgbm as lgb
import numpy as np

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "train"))
from pack import pack

WIDTH, REGIONS = 34, 24
PARAMS = dict(learning_rate=.12, num_leaves=31, min_data_in_leaf=400, feature_fraction=.5, bagging_fraction=.5, bagging_freq=1,
              lambda_l2=10, max_bin=63, verbose=-1, num_threads=4, seed=1)
TREES = 120


def read(path):
    x = np.fromfile(path, np.float32).reshape(-1, WIDTH)
    return x, *np.fromfile(path + ".where", np.int32).reshape(-1, 3).T


def chances(odds):
    o = odds.reshape(-1, REGIONS)
    e = np.exp(o - o.max(1, keepdims=True))
    return e / e.sum(1, keepdims=True)


def loss(p, r):
    return -np.log(np.maximum(p[np.arange(len(r)), r], 1e-6))


if __name__ == "__main__":
    x, r, match, cs2 = read(sys.argv[1])
    w = np.repeat(np.where(cs2 == 1, 2., 1.), REGIONS)
    y = (np.tile(np.arange(REGIONS), len(r)) == np.repeat(r, REGIONS)).astype(np.float32)

    def objective(odds, _):
        p = chances(odds).ravel()
        return (p - y) * w, np.maximum(p * (1 - p), 1e-4) * w

    model = lgb.train(dict(PARAMS, objective=objective), lgb.Dataset(x, y, free_raw_data=True), TREES)
    open(sys.argv[3], "wb").write(pack([model]))
    x, r, match, cs2 = read(sys.argv[2])
    p = chances(model.predict(x, raw_score=True))
    usual, alone = (np.exp(x[:, k].reshape(-1, REGIONS)) for k in (0, 1))
    side, placed = (x[:, k].reshape(-1, REGIONS)[:, 0] for k in (3, 15))
    age = x[:, 25].reshape(-1, REGIONS)[:, 0]
    norm = lambda q: q / q.sum(1, keepdims=True)
    print("log loss of the region: side and time only | followed alone | this model;  right region first: the same")
    for name, m in (("all", r >= 0), ("CS2", cs2 == 1), ("T guess CT", side == 0), ("CT guess T", side == 1), ("seen in the last 20 s", age < 20),
                    ("never seen", age > 150), ("none placed yet", placed == 0), ("three or more placed", placed >= 3)):
        q = [norm(usual)[m], norm(alone)[m], p[m]]
        print(f"{name:<22}{m.sum():>8} | " + "  ".join(f"{loss(v, r[m]).mean():.3f}" for v in q) + " | " + "  ".join(f"{(v.argmax(1) == r[m]).mean():.1%}" for v in q))
    print("weight of the numbers:", sorted(zip((model.feature_importance("gain") / model.feature_importance("gain").sum()).round(3).tolist(), range(WIDTH)))[::-1][:14])
