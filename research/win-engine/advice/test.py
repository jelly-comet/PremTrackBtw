"""The comparison itself. See METHOD.md: who followed the advice, matched with who did not, and how many more rounds they won.

Used by tune.py and run_test.py. Everything is fitted in five folds of whole series.
"""
import hashlib
import json
import os

import lightgbm as lgb
import numpy as np

HEAD = ["round", "frame", "slot", "ct", "y", "seconds", "options", "spent", "anyone died", "chance", "hoped", "real mean"]
TEAM = ["own score", "enemy score", "own economy", "enemy economy", "own equipment", "enemy equipment"]
ME = ["x", "y ", "z", "health", "armor", "equipment", "primary", "grenades", "bomb", "blinded", "scoped", "vx", "vy", "yaw sin", "yaw cos", "spotted",
      "to A", "to B", "mate 1", "mate 2", "enemy 1", "enemy 2", "straight", "in sight", "enemies seen"]
OPTION = ["cell", "share", "gain", "spread", "real gain", "far", "along", "went", "reached", "closer to A", "closer to B"]
OPTIONS, FOLDS, DRAWS = 7, 5, 2000
C = {n: i for i, n in enumerate(HEAD + TEAM + ME)}
FIRST = len(C)
ENGINE = FIRST + OPTIONS * len(OPTION)
THREADS = int(os.environ.get("THREADS", 4))
FIT = dict(objective="binary", learning_rate=.06, num_leaves=31, min_data_in_leaf=1500, feature_fraction=.35, bagging_fraction=.6, bagging_freq=1,
           lambda_l2=20, max_bin=63, verbose=-1, seed=1, num_threads=THREADS, deterministic=True, force_row_wise=True)


def fold_of(series, salt="fold", n=FOLDS):
    return int(hashlib.md5((salt + series).encode()).hexdigest(), 16) % n


class Data:
    """Decisions of many matches. score: the ones to judge; the others only help to fit."""

    keep = None

    def __init__(self, parts):
        """parts: (folder of decisions, folder of rows, index records, whether to score them)"""
        X, who, self.info, S, maps = [], [], [], [], []
        for folder, rows, records, score in parts:
            for r in records:
                v = np.fromfile(f"{folder}/{r['file']}", np.float32)
                if len(v) < 2:
                    continue
                x = v[1:].reshape(-1, int(v[0]))
                X.append(x)
                who.append(np.full(len(x), len(self.info), np.int32))
                own, mean, side = self.strength(f"{rows}/{r['file']}", x)
                S.append([own, side])
                maps.append(mean)
                self.info.append(dict(r, score=score))
        # How far the team beat the forecast on its maps in other series.
        by = {}
        for i, m in zip(self.info, maps):
            for team, sign in zip(i["teams"], (1, -1)):
                by.setdefault((i["game"], team), []).append((i["series"], sign * m))
        for k, i in enumerate(self.info):
            other = [[m for s, m in by[i["game"], t] if t and s != i["series"]] for t in i["teams"]]
            level = [np.sum(o) / (len(o) + 2) for o in other]
            own, side = S[k]
            at = np.where(side > 0, 0, 1)
            S[k] = np.column_stack([own[:, :2], np.array(level)[at], np.array(level)[1 - at], own[:, 2]]).astype(np.float32)
        self.X, self.match, self.S = np.concatenate(X), np.concatenate(who), np.concatenate(S)
        self.y, self.ct, self.round = self.c("y"), self.c("ct"), self.c("round").astype(int)
        self.O = self.X[:, FIRST:ENGINE].reshape(-1, OPTIONS, len(OPTION))
        of = lambda f: np.array([f(i) for i in self.info])[self.match]
        self.series, self.pro, self.score = of(lambda i: i["series"]), of(lambda i: i["level"] == "pro"), of(lambda i: i["score"])
        self.fold = of(lambda i: fold_of(i["series"]))
        self.inner = of(lambda i: fold_of(i["series"], "stop", 5) == 0)
        self.cs2 = of(lambda i: i["game"] == "cs2")

    def c(self, name):
        return self.X[:, C[name]]

    @staticmethod
    def strength(path, x):
        """How the player's team did beyond the engine's forecast earlier on this map, up to two rounds ago, and in how
        many rounds; the round before, for rule 4 only. Then the mean over the map of the team that starts as T, and
        whether each row's player is in that team. Later rounds are never used: with the score they give this one away."""
        with open(path, "rb") as f:
            n = int(np.fromfile(f, np.int32, 2)[0])
            R = np.fromfile(f, np.float32, n * 10).reshape(n, 10)
        half = np.cumsum(R[:, 4] // 5 == 0)
        half -= half[0]
        rounds, first = np.unique(x[:, 0].astype(int), return_index=True)
        res = np.full(n, np.nan)                                  # T's result beyond the forecast at the round's first moment
        ct = x[first, C["ct"]] == 1
        res[rounds] = np.where(ct, -1, 1) * (x[first, C["y"]] - x[first, C["chance"]])
        team = np.where(half % 2 == 0, res, -res)
        total, count = np.r_[0, 0, np.cumsum(np.nan_to_num(team))][:n], np.r_[0, 0, np.cumsum(np.isfinite(team))][:n]
        before = np.r_[np.nan, np.where(half[1:] == half[:-1], team[:-1], np.nan)]
        r = x[:, 0].astype(int)
        sign = np.where((half[r] % 2 == 0) == (x[:, C["ct"]] == 0), 1, -1)
        return np.column_stack([sign * (total / (count + 6))[r], count[r], sign * before[r]]), np.nanmean(team), sign


def pick(D, how):
    """The suggested option of every decision and its score."""
    O = D.O
    have = O[:, :, 0] >= 0
    s = np.where(have, O[:, :, 2] if how == "gain" else O[:, :, 2] / (O[:, :, 3] + .002), -np.inf)
    if how == "real":
        s = np.where(have, O[:, :, 4], -np.inf)
    b = s.argmax(1)
    return b, s[np.arange(len(b)), b]


def fit(D, X, y, rows, init=None, trees=400, name=None):
    """Each scored match gets its number from a model that saw no match of its series. D.keep: a folder to go on from."""
    out = np.full(len(y), np.nan)
    for k in range(FOLDS):
        test = rows & D.score & (D.fold == k)
        if not test.any():
            continue
        t, kept = np.flatnonzero(test), D.keep and name and f"{D.keep}/{name}.{k}.npy"
        if kept and os.path.exists(kept):
            out[t] = np.load(kept)
            continue
        tr = rows & ~(D.score & (D.fold == k)) & ~np.isin(D.series, np.unique(D.series[test]))
        a, b = np.flatnonzero(tr & ~D.inner), np.flatnonzero(tr & D.inner)
        a = a if len(a) < 700000 else np.sort(np.random.default_rng(k).permutation(a)[:700000])
        i = (lambda j: None) if init is None else (lambda j: init[j])
        d = lgb.Dataset(X[a], y[a], init_score=i(a), free_raw_data=True)
        v = lgb.Dataset(X[b], y[b], init_score=i(b), reference=d)
        m = lgb.train(FIT, d, trees, valid_sets=[v], callbacks=[lgb.early_stopping(25, verbose=False)])
        o = m.predict(X[t], raw_score=True) + (0 if init is None else init[t])
        out[t] = 1 / (1 + np.exp(-o))
        if kept:
            np.save(kept[:-4] + ".part.npy", out[t])
            os.replace(kept[:-4] + ".part.npy", kept)
            print(f"{name}: fold {k + 1} of {FOLDS} done", flush=True)
    return out


def situation(D):
    keep = [C[n] for n in ["ct", "seconds", "options", "chance", "hoped", "real mean"] + TEAM + ME]
    return np.column_stack([D.X[:, keep], D.S[:, :4], D.pro])


def forecast(D):
    p = np.clip(D.c("chance").astype(np.float64), .01, .99)
    return fit(D, situation(D), D.y, np.ones(len(D.y), bool), np.log(p / (1 - p)), name="forecast")


def follows(D, base, option, kind, rows, name=None):
    """The chance of following an option, and whether they did."""
    o = D.O[np.arange(len(option)), option]
    real = np.sort(np.where(D.O[:, :, 0] >= 0, D.O[:, :, 4], -9), 1)[:, -1]
    X = np.column_stack([base, o[:, [1, 2, 3, 4, 5, 6, 9, 10]], o[:, 4] - real, option])
    did = o[:, OPTION.index(kind)] > 0
    return fit(D, X, did.astype(np.float32), rows, name=name), did


class Boot:
    """Resamples whole series."""

    def __init__(self, series, seed=0):
        u, self.at = np.unique(series, return_inverse=True)
        self.k = len(u)
        rng = np.random.default_rng(seed)
        self.W = np.stack([np.bincount(rng.integers(0, self.k, self.k), minlength=self.k) for _ in range(DRAWS)]).astype(float)

    def sums(self, x):
        s = np.bincount(self.at, x, self.k)
        return np.r_[s.sum(), self.W @ s]

    def gap(self, v, did, e, m=None):
        """Followers minus others, in points; first the estimate, then the resamples."""
        m = np.isfinite(e) & np.isfinite(v) & (True if m is None else m)
        v, e = np.nan_to_num(v), np.nan_to_num(e)
        a, b = did * (1 - e) * m, ~did * e * m
        with np.errstate(all="ignore"):
            return 100 * (self.sums(a * v) / self.sums(a) - self.sums(b * v) / self.sums(b))


def rng(x):
    return float(x[0]), *map(float, np.nanpercentile(x[1:], [2.5, 97.5]))


def show(x):
    return "%+.1f (%+.1f to %+.1f)" % rng(x)


def verdict(D, p, how, margin, extras=True, sealed=False, more=()):
    """Everything about one version: lines to print, and whether it passes."""
    best, s = pick(D, how)
    given = D.score & (s >= margin)
    base = situation(D)
    near = s >= np.quantile(s, .5)                 # who follows is learned on the better half of the advice
    near |= s >= margin
    n = np.arange(len(best))
    have = (D.O[:, :, 0] >= 0).sum(1)
    chance = np.random.default_rng(3).random(len(best))
    kinds = dict(full=(best, "reached"), off=(best, "went"), popular=(np.zeros(len(best), int), "reached"),
                 random=((chance * have).astype(int), "reached"))
    F = {k: follows(D, base, o, kind, near, k) for k, (o, kind) in kinds.items()}
    a = np.flatnonzero(given)
    b = Boot(D.series[a])
    v = (D.y - p)[a]
    gap = lambda k, v=v, m=None: b.gap(v, F[k][1][a], F[k][0][a], m)
    pro, ct = D.pro[a], D.ct[a] == 1
    full, off, pop, ran, before = gap("full"), gap("off"), gap("popular"), gap("random"), gap("full", D.S[a, 4])
    rules = [("1 full move: at least +3.0, range above 0", full, rng(full)[0] >= 3 and rng(full)[1] > 0),
             ("2 beyond the popular move: range above 0", full - pop, rng(full - pop)[1] > 0),
             ("3 random advice: range includes 0", ran, rng(ran)[1] <= 0 <= rng(ran)[2]),
             ("4 the round before: range includes 0", before, rng(before)[1] <= 0 <= rng(before)[2]),
             ("5 set off: range above 0", off, rng(off)[1] > 0)]
    if sealed:
        x, z = gap("full", m=~pro), gap("off", m=~pro)
        rules += [("6 ordinary matches, full move: at least +1.5", x, rng(x)[0] >= 1.5), ("6 ordinary matches, set off: above 0", z, rng(z)[0] > 0)]
    ok = all(r[2] for r in rules)
    L = [f"decisions {D.score.sum()}, with advice {len(a)} ({len(a) / D.score.sum():.0%}); reached it {F['full'][1][a].mean():.1%}, set off {F['off'][1][a].mean():.1%}",
         f"maps {len(np.unique(D.match[a]))}, rounds {len(np.unique(D.match[a] * 100 + D.round[a]))}, series {b.k}; "
         f"promised by the engine {100 * D.O[a, best[a], 2].mean():.1f} points"]
    L += [f"{'PASS' if r else 'FAIL'}  {name}: {show(x)}" for name, x, r in rules] + ["RESULT: " + ("PASS" if ok else "FAIL")]
    if extras:
        L.append("not deciding (full move | set off):")
        o = D.O[a, best[a]]
        to = np.minimum(o[:, 9], o[:, 10])
        for name, m in (("pro", pro), ("ordinary", ~pro), ("T", ~ct), ("CT", ct), ("advice to stay", o[:, 5] == 0), ("towards a site", (o[:, 5] > 0) & (to < -1)),
                        ("other moves", (o[:, 5] > 0) & (to >= -1)), ("an enemy in sight now", D.X[a, C["enemies seen"]] > 0),
                        ("no enemy seen now", D.X[a, C["enemies seen"]] == 0)):
            if m.mean() > .02:
                L.append(f"  {name} ({m.mean():.0%}): {show(gap('full', m=m))} | {show(gap('off', m=m))}")
        L.append(f"  the round before, set off: {show(gap('off', D.S[a, 4]))}")
        w = lambda k: (F[k][1][a] * (1 - F[k][0][a]), ~F[k][1][a] * F[k][0][a])
        X, sd = base[a], np.nanstd(base[a], 0) + 1e-9
        for k in ("full", "off"):
            f, r = map(np.nan_to_num, w(k))
            L.append(f"  largest leftover difference between the groups, {k}: {np.abs((f @ X / f.sum() - r @ X / r.sum()) / sd).max():.3f} standard deviations")
    return L, ok, (a, F, b)


def selftest(D, p, picked, sims=200):
    """Rounds drawn from the forecast instead of played, with nothing or 3 points added for followers."""
    a, F, b = picked
    e, did = F["full"]
    e, did, q, ct = e[a], did[a], p[a], D.ct[a] == 1
    r = np.unique(D.match[a] * 100 + D.round[a], return_inverse=True)[1]
    dice, L = np.random.default_rng(5), []
    for add in (0, 3):
        est, hit = [], 0
        for _ in range(sims):
            u = dice.random(r.max() + 1)[r]
            y = np.where(ct, 1 - u, u) < q + add / 100 * did
            x = rng(b.gap(y - q, did, e))
            est.append(x[0])
            hit += x[1] <= add <= x[2]
        L.append(f"  test of the test, {add} points planted: found {np.mean(est):+.2f} on average, range held the truth in {hit / sims:.0%} of {sims}")
    return L
