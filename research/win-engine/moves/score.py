"""The comparison itself: wins beyond forecast, followers minus others, overlap weights, whole series resampled."""
import numpy as np
from build import dist, unpack

B = 2000


class Boot:
    def __init__(self, series, n=B, seed=0):
        self.u, self.inv = np.unique(series, return_inverse=True)
        k = len(self.u)
        d = np.random.default_rng(seed).integers(0, k, (n, k))
        self.W = np.stack([np.bincount(r, minlength=k) for r in d]).astype(np.float64)

    def sums(self, x):
        s = np.bincount(self.inv, x, len(self.u))
        return np.concatenate([[s.sum()], self.W @ s])

    def gap(self, v, f, e, m=None):
        """followers minus others; first value is the estimate, the rest are resamples"""
        m = np.ones(len(v)) if m is None else m.astype(float)
        a, b = f * (1 - e) * m, (1 - f) * e * m
        return 100 * (self.sums(a * v) / self.sums(a) - self.sums(b * v) / self.sums(b))


def rng95(x):
    return float(x[0]), *map(float, np.percentile(x[1:], [2.5, 97.5]))


def fmt(x):
    return "%+.1f (%+.1f to %+.1f)" % rng95(x)


def selftest(boot, p, f, e, sims=200):
    """Outcomes drawn from the forecast, one draw per series-round, with and without 3 points added for followers."""
    rng, res = np.random.default_rng(5), {}
    for name, add in (("nothing planted", 0), ("3 points planted", .03)):
        est, hit, cover = [], 0, 0
        for _ in range(sims):
            u = rng.random(boot.rounds.max() + 1)[boot.rounds]
            u = np.where(boot.ct == 1, 1 - u, u)
            y = u < p + add * f
            l = rng95(boot.gap(y - p, f, e))
            est.append(l[0])
            hit += l[1] > 0
            cover += l[1] <= 100 * add <= l[2]
        res[name] = (np.mean(est), np.std(est), hit / sims, cover / sims)
    return res


def prev_round(D, idx, y, p):
    """Residual of the same team's previous round in the same half, at its first decision; nan if there is none."""
    r = (D.rid[idx].astype(np.int64) * 2 + D.ct[idx])
    order = np.lexsort((D.t[idx], r))
    u, first = np.unique(r[order], return_index=True)
    res = (y - p)[order][first]
    at, half = order[first], D.half[idx][order][first]
    mt, rd = D.match[idx][at], D.round[idx][at]
    key = {(m, x, s): k for k, (m, x, s) in enumerate(zip(mt, rd, u % 2))}
    prev = np.full(len(u), np.nan)
    for k, (m, x, s) in enumerate(zip(mt, rd, u % 2)):
        q = key.get((m, x - 1, s))
        if q is not None and half[q] == half[k]:
            prev[k] = res[q]
    return prev[np.searchsorted(u, r)]


def kind_of(D, idx, place):
    """Plain names for a suggested move; a move can have several."""
    P = D.P[idx, :3]
    to = D.centres[D.map[idx], place]
    st = D.sites[D.map[idx]]
    mates, ma, seen, age, ea, *_ = unpack(D.raw[idx])
    stay = place == D.start[idx]
    out = {"stay": stay}
    now, new = np.minimum(dist(P, st[:, 0]), dist(P, st[:, 1])), np.minimum(dist(to, st[:, 0]), dist(to, st[:, 1]))
    out["towards a site"], out["away from both sites"] = ~stay & (new < now - 150), ~stay & (new > now + 150)
    near = lambda q, a, x: np.where(a, dist(x[:, None], q), 9e3).min(1)
    d = near(mates, ma, to) - near(mates, ma, P)
    out["closer to a teammate"], out["further from teammates"] = ~stay & ma.any(1) & (d < -150), ~stay & ma.any(1) & (d > 150)
    rec = ea & (age < 15)
    d = near(seen, rec, to) - near(seen, rec, P)
    out["towards the last seen enemy"], out["away from the last seen enemy"] = ~stay & rec.any(1) & (d < -150), ~stay & rec.any(1) & (d > 150)
    return out


def report(D, T, way, margin, extras=True):
    """All numbers for one version: returns printable lines and the pass verdict."""
    a = np.flatnonzero(T[way + "_gain"] >= margin)
    idx, y, p = T["idx"][a], T["y"][a].astype(float), T["p"][a]
    v, n_opt = y - p, (T[way + "_gain"] >= 0).sum()
    b = Boot(D.series[idx])
    b.rounds, b.ct = D.rid[idx], D.ct[idx]
    f, e = T[way + "_f"][a].astype(float), T[way + "_e"][a]
    L = [f"decisions {len(T['idx'])}, with a choice {n_opt}, with advice {len(a)} ({len(a) / n_opt:.0%}), followed {f.mean():.1%}; "
         f"matches {len(np.unique(D.match[idx]))}, rounds {len(np.unique(D.rid[idx]))}, series {len(b.u)}"]
    main = b.gap(v, f, e)
    pop = b.gap(v, T["popular_f"][a].astype(float), T["popular_e"][a])
    rnd = b.gap(v, T["random_f"][a].astype(float), T["random_e"][a])
    pr = prev_round(D, T["idx"], T["y"], T["p"])[a]
    ok = np.isfinite(pr)
    before = b.gap(np.nan_to_num(pr), f, e, ok)
    fd = np.maximum(f, D.died[idx])
    worst = b.gap(v, fd, e)
    s = {k: rng95(x) for k, x in dict(main=main, pop=main - pop, rnd=rnd, before=before, worst=worst).items()}
    ok = [s["main"][0] >= 3 and s["main"][1] > 0, s["pop"][1] > 0, s["rnd"][1] <= 0 <= s["rnd"][2],
          s["before"][1] <= 0 <= s["before"][2], s["worst"][1] > 0]
    names = ["1 followers minus others (needs +3.0, range above 0)", "2 beyond the popular move (range above 0)",
             "3 random advice (range includes 0)", "4 the round before (range includes 0)", "5 worst case for deaths (range above 0)"]
    L += [f"{'PASS' if o else 'FAIL'}  {n}: {fmt(x)}" for o, n, x in zip(ok, names, (main, main - pop, rnd, before, worst))]
    L.append("RESULT as first written, rules 1 to 5: " + ("PASS" if all(ok) else "FAIL"))
    if way + "_set_e" in T:
        e3, f3 = T[way + "_set_e"][a], T[way + "_set_f"][a].astype(float)
        go = np.isfinite(e3)
        early = b.gap(v, f3, np.nan_to_num(e3), go)
        ok5 = rng95(early)[1] > 0
        L += [f"{'PASS' if ok5 else 'FAIL'}  5b followers judged by their first 3 s, later deaths included (range above 0): {fmt(early)}",
              "RESULT with 5b in place of 5: " + ("PASS" if all(ok[:4]) and ok5 else "FAIL")]
    if extras:
        L += ["extra, not deciding:", f"  popular move alone: {fmt(pop)}"]
        ct, k5 = D.ct[idx] == 1, (D.C[idx, 3] == 5) & (D.C[idx, 4] == 5)
        for nm, m in (("T", ~ct), ("CT", ct), ("5v5", k5), ("after the first death", ~k5), ("no death during the move", D.anydeath[idx] == 0)):
            L.append(f"  {nm}: {fmt(b.gap(v, f, e, m))}")
        if way + "_set_e" in T:
            for nm, m in (("T", ~ct), ("CT", ct)):
                L.append(f"  first 3 s only, {nm}: {fmt(b.gap(v, f3, np.nan_to_num(e3), go & m))}")
        g = np.unique(D.match[idx].astype(np.int64) * 1000 + D.half[idx] * 2 + D.ct[idx], return_inverse=True)[1]
        w = f * (1 - e) + (1 - f) * e
        vc = v - (np.bincount(g, w * v) / np.maximum(np.bincount(g, w), 1e-9))[g]
        L.append(f"  compared within the same team, side and half (pulled slightly to 0): {fmt(b.gap(vc, f, e))}")
        for nm, m in kind_of(D, idx, T[way][a]).items():
            if m.mean() > .02:
                L.append(f"  advice '{nm}' ({m.mean():.0%} of advice): {fmt(b.gap(v, f, e, m))}")
        w1, w0 = f * (1 - e), (1 - f) * e
        X = np.column_stack([D.C[idx][:, 2:], D.P[idx], D.H[idx][:, :-1]])
        sd = np.nanstd(X, 0) + 1e-9
        mean = lambda w: np.nansum(X * w[:, None], 0) / (np.isfinite(X) * w[:, None]).sum(0)
        L.append(f"  largest leftover difference between the groups: {np.abs((mean(w1) - mean(w0)) / sd).max():.3f} standard deviations; "
                 f"follow model: said {e.mean():.3f}, was {f.mean():.3f}")
    return L, all(ok), b, (p, f, e)
