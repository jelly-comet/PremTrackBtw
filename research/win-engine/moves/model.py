"""Forecast, move suggestion and chance of following. See METHOD.md for what each is allowed to see."""
import hashlib
import numpy as np
import lightgbm as lgb
from build import CHECK, CTX, HID, NPLACE, PLACE, WINDOW, dist, event_key, place_feats, unpack

SEC = CTX.index("sec")
KINDS = ("engine", "popular", "random")
THREADS = 4
BASE = dict(objective="binary", learning_rate=.08, num_leaves=31, min_data_in_leaf=1500, feature_fraction=.35,
            bagging_fraction=.6, bagging_freq=1, lambda_l2=20, max_bin=63, verbose=-1, seed=1, num_threads=THREADS)
MOVE = dict(BASE, objective="regression", learning_rate=.03, num_leaves=15, min_data_in_leaf=5000, lambda_l2=100)


class Data:
    def __init__(self, path, geo):
        z = np.load(path)
        self.C, self.P, self.H, self.raw, self.meta, self.match, self.info = (z[k] for k in ("C", "P", "H", "raw", "meta", "match", "info"))
        self.round, self.t, self.ct, self.i, self.y, self.half, self.died, self.anydeath, self.dest = self.meta.T
        self.map, self.start = self.C[:, 0].astype(int), self.H[:, HID.index("place_now")].astype(int)
        self.event = np.array([event_key(e) for e in self.info[:, 1]])[self.match]
        _, self.series = np.unique(self.info[:, 2], return_inverse=True)
        self.series = self.series[self.match]
        self.check = np.isin(self.event, CHECK)
        _, self.rid = np.unique(self.match.astype(np.int64) * 100 + self.round, return_inverse=True)
        n = max(g[0] for g in geo.values()) + 1
        self.sites, self.centres = np.zeros((n, 2, 3), np.float32), np.zeros((n, NPLACE, 3), np.float32)
        for k, s, c in geo.values():
            self.sites[k], self.centres[k] = s, c


def split_events(events, salt="inner"):
    """Two halves of the events, about the same size."""
    u, c = np.unique(events, return_counts=True)
    order = sorted(range(len(u)), key=lambda k: hashlib.md5((salt + u[k]).encode()).hexdigest())
    size, side = [0, 0], {}
    for k in sorted(order, key=lambda k: -c[k]):
        s = int(size[1] < size[0])
        side[u[k]] = s
        size[s] += c[k]
    return np.array([side[e] for e in u])[np.searchsorted(u, events)]


def train(par, X, y, inner, rounds=400, cat=(0,)):
    a, b = inner == 0, inner == 1
    d = lgb.Dataset(X[a], y[a], categorical_feature=list(cat), free_raw_data=True)
    v = lgb.Dataset(X[b], y[b], reference=d)
    return lgb.train(par, d, rounds, valid_sets=[v], callbacks=[lgb.early_stopping(25, verbose=False)])


def place_block(D, idx, places):
    """What the player could know about standing at each of places [N,O]."""
    mates, ma, seen, age, ea, bomb, _ = unpack(D.raw[idx])
    m = D.map[idx]
    return place_feats(D.centres[m[:, None], places], mates, ma, seen, age, ea, bomb, D.sites[m])


def options(share, D, idx):
    """[N,O] place numbers by falling share, -1 where there is none, and their shares."""
    s = share[D.map[idx], D.ct[idx], D.start[idx]]
    o = np.argsort(-s, 1, kind="stable")[:, :12]
    s = np.take_along_axis(s, o, 1)
    o = np.where(s >= .03, o, -1)
    return o, np.where(o >= 0, s, 0)


def move_x(D, idx, places, pb, share):
    st = D.P[idx, :3]
    d = pb[..., :3] - st
    return np.column_stack([D.C[idx], D.P[idx], pb, d, np.hypot(d[:, 0], d[:, 1]), places == D.start[idx], share])


def score(M, D, idx, engine, chunk=60000):
    """Suggested place, its margin over the player's average option, for each kind of advice."""
    out = {k: np.full(len(idx), -1) for k in KINDS}
    gain = np.zeros(len(idx), np.float32)
    sh = {k: np.zeros(len(idx), np.float32) for k in KINDS}
    for s in range(0, len(idx), chunk):
        j = idx[s:s + chunk]
        o, p = options(M["share"], D, j)
        r, c = np.nonzero(o >= 0)
        pl = o[r, c]
        pb = np.concatenate([place_block(D, j[r[q]], pl[q][:, None])[:, 0] for q in np.array_split(np.arange(len(r)), 1 + len(r) // 400000)])
        if engine == "A":
            C = D.C[j[r]].copy()
            C[:, SEC] += WINDOW
            v = M["known"].predict(np.column_stack([C, pb]), num_threads=THREADS)
        else:
            v = M["move"].predict(move_x(D, j[r], pl, pb, p[r, c]), num_threads=THREADS)
        V = np.full(o.shape, -np.inf)
        V[r, c] = v
        mean = (np.where(o >= 0, V, 0) * p).sum(1) / np.maximum(p.sum(1), 1e-9)
        best = V.argmax(1)
        ok = (o >= 0).sum(1) >= 2
        n = np.arange(len(j))
        rnd = (np.random.default_rng(s + 7).random(len(j)) * np.maximum((o >= 0).sum(1), 1)).astype(int)
        for k, q in zip(KINDS, (best, np.zeros(len(j), int), rnd)):
            out[k][s:s + chunk] = np.where(ok, o[n, q], -1)
            sh[k][s:s + chunk] = p[n, q]
        gain[s:s + chunk] = np.where(ok, np.maximum(V[n, best] - mean, 0), -1)
    return out, sh, gain


def follow_x(D, idx, places, share):
    """Everything visible at the start, hidden enemies included, about going to a given place."""
    pb = np.concatenate([place_block(D, idx[q], places[q][:, None])[:, 0] for q in np.array_split(np.arange(len(idx)), 1 + len(idx) // 400000)])
    x = move_x(D, idx, places, pb, share)
    foe, alive = unpack(D.raw[idx])[6], unpack(D.raw[idx])[4]
    e = np.sort(np.where(alive, dist(pb[:, None, :3], foe), 9e3), 1)[:, :2]
    v = D.H[idx][:, [HID.index("me_vx"), HID.index("me_vy")]]
    d = pb[:, :3] - D.P[idx, :3]
    along = (v * d[:, :2]).sum(1) / np.maximum(np.hypot(d[:, 0], d[:, 1]), 50)
    return np.column_stack([x, D.H[idx], e, along, places, np.abs(d[:, :2] - WINDOW * v).sum(1)]).astype(np.float32)


def fit(D, idx, engine, forecast=None):
    """Everything learned, from rows idx only. forecast: reuse models from an earlier call on the same rows."""
    M = dict(forecast or {})
    inner = split_events(D.event[idx])
    full = lambda j: np.column_stack([D.C[j], D.P[j], D.H[j]])
    if "full" not in M:
        cnt = np.zeros((len(D.sites), 2, NPLACE, NPLACE), np.float64)
        np.add.at(cnt, (D.map[idx], D.ct[idx], D.start[idx], D.dest[idx]), 1)
        M["share"] = (cnt / np.maximum(cnt.sum(3, keepdims=True), 1)).astype(np.float32)
        X = full(idx)
        M["full"] = [train(BASE, X, D.y[idx], inner), train(BASE, X, D.y[idx], 1 - inner)]
        # each half's forecast comes from the model that did not see it
        M["resid"] = D.y[idx] - np.where(inner == 1, M["full"][0].predict(X), M["full"][1].predict(X))
        M["cal"] = M["resid"].mean()
        del X
    if engine == "A" and "known" not in M:
        M["known"] = train(BASE, np.column_stack([D.C[idx], D.P[idx]]), D.y[idx], inner)
    if engine == "B" and "move" not in M:
        o, p = options(M["share"], D, idx)
        hit = (o == D.dest[idx][:, None]) & (o >= 0)
        a = np.flatnonzero(hit.any(1))
        pl = D.dest[idx][a]
        X = move_x(D, idx[a], pl, place_block(D, idx[a], pl[:, None])[:, 0], p[a][hit[a]])
        M["move"] = train(MOVE, X, M["resid"][a], inner[a], 600)
    rng = np.random.default_rng(3)
    if len(idx) > 500000:  # enough to learn who follows
        k = np.sort(rng.permutation(len(idx))[:500000])
        idx, inner = idx[k], inner[k]
    sug, sh, gain = score(M, D, idx, engine)
    XS, YS, IN = [], [], []
    for n, k in enumerate(KINDS):
        a = np.flatnonzero(sug[k] >= 0)
        a = a[rng.random(len(a)) < (.7 if n == 0 else .35)]
        XS.append(np.column_stack([follow_x(D, idx[a], sug[k][a], sh[k][a]), np.full(len(a), n)]))
        YS.append(sug[k][a] == D.dest[idx][a])
        IN.append(inner[a])
    M["follow_" + engine] = train(BASE, np.concatenate(XS), np.concatenate(YS), np.concatenate(IN))
    return M


def apply(M, D, idx, engine):
    """One table row per decision: forecast, and per kind of advice the place, chance of following and whether followed."""
    X = np.column_stack([D.C[idx], D.P[idx], D.H[idx]])
    T = {"idx": idx, "y": D.y[idx], "p": (M["full"][0].predict(X) + M["full"][1].predict(X)) / 2}
    del X
    sug, sh, T["gain"] = score(M, D, idx, engine)
    for n, k in enumerate(KINDS):
        e, ok = np.zeros(len(idx)), sug[k] >= 0
        a = np.flatnonzero(ok)
        for q in np.array_split(a, 1 + len(a) // 300000):
            e[q] = M["follow_" + engine].predict(np.column_stack([follow_x(D, idx[q], sug[k][q], sh[k][q]), np.full(len(q), n)]))
        T[k], T[k + "_e"], T[k + "_f"] = sug[k], e, (sug[k] == D.dest[idx]) & ok
    return T
