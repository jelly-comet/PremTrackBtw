"""Forecast, move suggestion and chance of following. See METHOD.md for what each is allowed to see."""
import hashlib
import os
import numpy as np
import lightgbm as lgb
from build import CHECK, CTX, HID, NPLACE, SET_OFF, WINDOW, dist, event_key, place_feats, unpack

SEC = CTX.index("sec")
WAYS = ("A", "B")
KINDS = WAYS + ("popular", "random")
THREADS = int(os.environ.get("THREADS", 4))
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
        self.walk, self.vis = np.zeros((2, n, NPLACE, NPLACE + 2), np.float32)
        for k, *g in geo.values():
            self.sites[k], self.centres[k], self.walk[k], self.vis[k] = g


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
    mates, ma, seen, age, ea, bomb, _, near = unpack(D.raw[idx])
    m = D.map[idx]
    return place_feats(D.centres[m[:, None], places], mates, ma, seen, age, ea, bomb, D.sites[m], places, near, m, D.walk, D.vis)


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


def score(M, D, idx, chunk=60000):
    """For each kind of advice: suggested place, its share, and its margin over the player's average option."""
    n = len(idx)
    out, sh = {k: np.full(n, -1) for k in KINDS}, {k: np.zeros(n, np.float32) for k in KINDS}
    gain = {w: np.full(n, -1, np.float32) for w in WAYS}
    for s in range(0, n, chunk):
        j = idx[s:s + chunk]
        o, p = options(M["share"], D, j)
        r, c = np.nonzero(o >= 0)
        pl = o[r, c]
        pb = np.concatenate([place_block(D, j[r[q]], pl[q][:, None])[:, 0] for q in np.array_split(np.arange(len(r)), 1 + len(r) // 400000)])
        C = D.C[j[r]].copy()
        C[:, SEC] += WINDOW
        val = {"A": M["known"].predict(np.column_stack([C, pb]), num_threads=THREADS),
               "B": M["move"].predict(move_x(D, j[r], pl, pb, p[r, c]), num_threads=THREADS)}
        ok = (o >= 0).sum(1) >= 2
        a = np.arange(len(j))
        pick = {"popular": np.zeros(len(j), int),
                "random": (np.random.default_rng(s + 7).random(len(j)) * np.maximum((o >= 0).sum(1), 1)).astype(int)}
        for w in WAYS:
            V = np.full(o.shape, -np.inf)
            V[r, c] = val[w]
            pick[w] = V.argmax(1)
            mean = (np.where(o >= 0, V, 0) * p).sum(1) / np.maximum(p.sum(1), 1e-9)
            gain[w][s:s + chunk] = np.where(ok, np.maximum(V[a, pick[w]] - mean, 0), -1)
        for k, q in pick.items():
            out[k][s:s + chunk] = np.where(ok, o[a, q], -1)
            sh[k][s:s + chunk] = p[a, q]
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
    return np.column_stack([x, D.H[idx], e, along, places, np.abs(d[:, :2] - WINDOW * v).sum(1),
                            D.walk[D.map[idx], D.start[idx], places]]).astype(np.float32)


def set_off(D, idx, places):
    """Whether the player got at least 60 units a second closer to the place in the first seconds, dead later or not."""
    to = D.centres[D.map[idx], places]
    return dist(D.P[idx, :3], to) - dist(D.raw[idx, 69:72], to) >= 60 * SET_OFF


def fit(D, idx):
    """Everything learned, from rows idx only."""
    M, inner = {}, split_events(D.event[idx])
    cnt = np.zeros((len(D.sites), 2, NPLACE, NPLACE), np.float64)
    np.add.at(cnt, (D.map[idx], D.ct[idx], D.start[idx], D.dest[idx]), 1)
    M["share"] = (cnt / np.maximum(cnt.sum(3, keepdims=True), 1)).astype(np.float32)
    X = np.column_stack([D.C[idx], D.P[idx], D.H[idx]])
    M["full"] = [train(BASE, X, D.y[idx], inner), train(BASE, X, D.y[idx], 1 - inner)]
    # each half's forecast comes from the model that did not see it
    resid = D.y[idx] - np.where(inner == 1, M["full"][0].predict(X, num_threads=THREADS), M["full"][1].predict(X, num_threads=THREADS))
    del X
    M["known"] = train(BASE, np.column_stack([D.C[idx], D.P[idx]]), D.y[idx], inner)
    o, p = options(M["share"], D, idx)
    hit = (o == D.dest[idx][:, None]) & (o >= 0)
    a = np.flatnonzero(hit.any(1))
    pl = D.dest[idx][a]
    M["move"] = train(MOVE, move_x(D, idx[a], pl, place_block(D, idx[a], pl[:, None])[:, 0], p[a][hit[a]]), resid[a], inner[a], 600)
    rng = np.random.default_rng(3)
    if len(idx) > 400000:  # enough to learn who follows
        k = np.sort(rng.permutation(len(idx))[:400000])
        idx, inner = idx[k], inner[k]
    sug, sh, _ = score(M, D, idx)
    XS, YS, IN = [], [], []
    for n, k in enumerate(KINDS):
        a = np.flatnonzero(sug[k] >= 0)
        a = a[rng.random(len(a)) < (.7 if k in WAYS else .35)]
        XS.append(np.column_stack([follow_x(D, idx[a], sug[k][a], sh[k][a]), np.full(len(a), n)]))
        YS.append(sug[k][a] == D.dest[idx][a])
        IN.append(inner[a])
    M["follow"] = train(BASE, np.concatenate(XS), np.concatenate(YS), np.concatenate(IN))
    a = np.flatnonzero((sug["A"] >= 0) & (sug["A"] != D.start[idx]))
    M["setoff"] = train(BASE, follow_x(D, idx[a], sug["A"][a], sh["A"][a]), set_off(D, idx[a], sug["A"][a]), inner[a])
    return M


def apply(M, D, idx, ways=WAYS):
    """One table row per decision: forecast, and per kind of advice the place, chance of following and whether followed."""
    X = np.column_stack([D.C[idx], D.P[idx], D.H[idx]])
    T = {"idx": idx, "y": D.y[idx], "p": sum(m.predict(X, num_threads=THREADS) for m in M["full"]) / 2}
    del X
    sug, sh, gain = score(M, D, idx)
    for n, k in enumerate(KINDS):
        if k in WAYS and k not in ways:
            continue
        e, ok = np.zeros(len(idx)), sug[k] >= 0
        a = np.flatnonzero(ok)
        for q in np.array_split(a, 1 + len(a) // 300000):
            e[q] = M["follow"].predict(np.column_stack([follow_x(D, idx[q], sug[k][q], sh[k][q]), np.full(len(q), n)]), num_threads=THREADS)
        T[k], T[k + "_e"], T[k + "_f"] = sug[k], e, (sug[k] == D.dest[idx]) & ok
        if k in WAYS:
            T[k + "_gain"] = gain[k]
    if "A" in ways:
        e, a = np.full(len(idx), np.nan), np.flatnonzero((sug["A"] >= 0) & (sug["A"] != D.start[idx]))
        for q in np.array_split(a, 1 + len(a) // 300000):
            e[q] = M["setoff"].predict(follow_x(D, idx[q], sug["A"][q], sh["A"][q]), num_threads=THREADS)
        T["A_set_e"], T["A_set_f"] = e, np.isfinite(e) & set_off(D, idx, np.maximum(sug["A"], 0))
    return T
