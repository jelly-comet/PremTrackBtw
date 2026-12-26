"""Turn per-second arrays into one row per player decision.

    python build.py NPZ_DIR OUT.npz PROCS PLACES.pkl [--fit]

--fit learns the map places and bomb sites from the tuning events and writes PLACES.pkl,
which tables.py then completes, and stops; without it an existing PLACES.pkl is used, which is how sealed matches must be built.
"""
import glob
import os
import pickle
import re
import sys
from multiprocessing import Pool
import numpy as np

EVERY, FIRST, NPLACE, MINMAP = 6, 10, 40, 8
SET_OFF = 3  # seconds after which a player has set off, or not
WINDOW = int(os.environ.get("MOVE_SECONDS", 4))  # length of a move
# the trial's stop and test events; everything else in ESTA but the sealed Major is for tuning
CHECK = ("IEM Fall Europe 2021", "BLAST Premier Fall 2021", "IEM Katowice 2022", "DreamHack Masters Spring 2021",
         "PGL Major Antwerp 2022", "IEM Summer 2021", "V4 Future Sports 2021", "Funspark ULTI Europe 2020")
CTX = (["map", "ct", "sec", "own_alive", "enemy_alive", "score_diff", "own_eq", "own_hp", "own_armor", "own_helmets",
        "own_util", "own_kits", "own_rifles", "own_awps", "smokes", "fires", "me_hp", "me_armor", "me_eq", "me_util",
        "me_rifle", "me_awp", "me_bomb", "me_blind", "me_spotted", "mates_spotted", "bomb_known", "bomb_dA", "bomb_dB",
        "mates_cx", "mates_cy", "mates_cz", "mates_spread"]
       + [f"mate{i}_dA" for i in range(4)] + [f"mate{i}_dB" for i in range(4)]
       + ["seen5", "seen15", "seen15_dA", "seen15_dB", "seen15_cx", "seen15_cy", "last_seen_age"])
PLACE = ["px", "py", "pz", "p_dA", "p_dB", "p_mate1", "p_mate2", "p_mates800", "p_centre", "p_seen", "p_seen_age", "p_bomb",
         "p_enemies_seen1000", "p_walk_A", "p_walk_B", "p_walk_mate1", "p_walk_mate2", "p_walk_seen", "p_walk_bomb",
         "p_sees_A", "p_sees_B", "p_sees_seen", "p_sees_mates", "p_open"]
HID = (["e_eq", "e_util", "e_rifles", "e_awps", "e_armor", "e_cx", "e_cy", "e_spread"] + [f"e_hp{i}" for i in range(5)]
       + [f"e{i}_dA" for i in range(5)] + [f"e{i}_dB" for i in range(5)]
       + ["me_e1", "me_e2", "me_angle", "e1_angle", "near_mate_e", "me_vx", "me_vy", "me_speed", "own_speed", "e_speed",
          "e_blind", "yaw_sin", "yaw_cos", "place_now"])


def event_key(n):
    y = re.search(r"20\d\d", n)
    n = re.sub(r"20\d\d|Season|Play-In|Group.*|Final.*|Main.*|Qualif.*|Challengers.*|Legends.*|Champions Stage.*|Showdown.*", "", n)
    return " ".join(n.split()[:3]) + " " + (y.group(0) if y else "")


def dist(a, b):  # height counts double, as in the trial
    d = a - b
    return np.sqrt(d[..., 0] ** 2 + d[..., 1] ** 2 + 4 * d[..., 2] ** 2)


def nansort(x, m):
    return np.sort(np.where(m, x, np.nan), 1)


def place_feats(pos, mates, malive, seen, age, ealive, bomb, sites, pl, near, mi, walk, vis):
    """Everything about standing at pos [N,O,3] that the player could know.

    pl [N,O]: the place of each pos; near [N,10]: the places of the mates, last seen enemies and bomb;
    walk, vis: tables.py's distances and clear lines per map, mi [N]: which map."""
    n, o = pos.shape[:2]
    dm = np.where(malive[:, None], dist(pos[:, :, None], mates[:, None]), np.inf)
    s = np.sort(dm, 2)
    k = np.maximum(malive.sum(1), 1)[:, None]
    c = (mates * malive[:, :, None]).sum(1) / k
    recent = ealive & (age < 15)
    de = np.where(recent[:, None], dist(pos[:, :, None], seen[:, None]), np.inf)
    j = de.argmin(2)
    fin = lambda x: np.where(np.isfinite(x) & (np.abs(x) < 1e8), x, np.nan)
    nomates = ~malive.any(1)[:, None]
    out = [pos[..., 0], pos[..., 1], pos[..., 2], dist(pos, sites[:, None, 0]), dist(pos, sites[:, None, 1]), fin(s[:, :, 0]),
           fin(s[:, :, 1]), (dm < 800).sum(2), np.where(nomates, np.nan, dist(pos, c[:, None])), fin(de.min(2)),
           np.where(recent.any(1)[:, None], np.take_along_axis(np.repeat(age[:, None], o, 1), j[:, :, None], 2)[:, :, 0], np.nan),
           dist(pos, bomb[:, None]), (de < 1000).sum(2)]
    w, c = walk[mi[:, None], pl], vis[mi[:, None], pl]  # [N,O,P+2]
    at = lambda t, k, ok: np.where(ok[:, None], np.take_along_axis(t, np.repeat(near[:, None, k].astype(int), o, 1), 2), np.nan)
    wm, ws = np.sort(at(w, slice(0, 4), malive), 2), at(w, slice(4, 9), recent)
    known = np.isfinite(bomb).all(1)[:, None]
    out += [w[:, :, -2], w[:, :, -1], wm[:, :, 0], wm[:, :, 1], fin(np.where(np.isnan(ws), np.inf, ws).min(2)),
            at(w, slice(9, 10), known)[:, :, 0], c[:, :, -2], c[:, :, -1], np.nansum(at(c, slice(4, 9), recent), 2),
            np.nansum(at(c, slice(0, 4), malive), 2), c[:, :, :-2].mean(2)]
    return np.stack(out, 2).astype(np.float32)


def nearest_place(pos, centres):
    return dist(pos[..., None, :], centres).argmin(-1)


def angle(frm, yaw, to):
    d = to - frm
    return np.abs((np.degrees(np.arctan2(d[..., 1], d[..., 0])) - yaw + 180) % 360 - 180)


def rows(args):
    f, mi, sites, centres, walk, vis = args
    z = np.load(f)
    S, M, R, teams = z["S"], z["M"], z["R"], z["teams"]
    out = []
    ri = M[:, 0].astype(int)
    for r in range(len(R)):
        q = np.flatnonzero(ri == r)
        # ESTA's clock starts over at the plant; make it run on
        step = np.diff(M[q, 1], prepend=M[q[0], 1])
        sec = M[q[0], 1] + np.cumsum(np.where(step < 0, np.median(step), step))
        if len(q) < 12:
            continue
        want = np.arange(FIRST, sec.max(), EVERY)
        a = np.unique(np.searchsorted(sec, want).clip(0, len(q) - 1))
        a = a[(M[q[a], 2] == 0)]
        for t in a:
            now = S[q[t]]
            b = min(np.searchsorted(sec, sec[t] + WINDOW - .3), len(q) - 1)
            path = S[q[t:b + 1]]
            for ct in (0, 1):
                own, foe = (now[5:], now[:5]) if ct else (now[:5], now[5:])
                pown = path[:, 5:] if ct else path[:, :5]
                for i in np.flatnonzero(own[:, 0] > 0):
                    al = pown[:, i, 0] > 0
                    last = len(al) - 1 if al.all() else al.argmin() - 1
                    left = max(sec[t] + WINDOW - sec[t + last], 0) if last < len(al) - 1 or sec[t + last] < sec[t] + WINDOW - 1 else 0
                    end = pown[last, i, 1:4].copy()
                    end[:2] += pown[last, i, 14:16] * left
                    s3 = pown[min(np.flatnonzero(sec[t:b + 1] <= sec[t] + SET_OFF + .3)[-1], last), i, 1:4]
                    out.append((r, t, ct, i, q[t], *end, not al.all(), bool((path[-1][:, 0] < now[:, 0]).any()), *s3))
    if not out:
        return None
    O = np.array(out, np.float64)
    r, t, ct, i, g = O[:, :5].astype(int).T
    n = len(O)
    now, m, rr = S[g], M[g], R[r]
    own = np.where(ct[:, None, None] == 1, now[:, 5:], now[:, :5])
    foe = np.where(ct[:, None, None] == 1, now[:, :5], now[:, 5:])
    me = own[np.arange(n), i]
    oth = np.array([[k for k in range(5) if k != j] for j in range(5)])[i]
    mates = np.take_along_axis(own, oth[:, :, None], 1)
    oa, ma, ea = own[:, :, 0] > 0, mates[:, :, 0] > 0, foe[:, :, 0] > 0
    st = np.repeat(sites[None], n, 0)
    seen, age, bomb = foe[:, :, 18:21], foe[:, :, 21], m[:, 4:7].copy()
    bk = ct == 0
    bomb[~bk] = np.nan
    sm = lambda A, k, a: (A[:, :, k] * a).sum(1)
    mp, k = mates[:, :, 1:4], np.maximum(ma.sum(1), 1)
    cen = (mp * ma[:, :, None]).sum(1) / k[:, None]
    cen[~ma.any(1)] = np.nan
    spread = np.sqrt((((mp - np.nan_to_num(cen)[:, None]) ** 2).sum(2) * ma).sum(1) / k)
    rec = ea & (age < 15)
    nr = np.where(rec.any(1), rec.sum(1), np.nan)
    sd = np.where(ct == 1, rr[:, 3] - rr[:, 2], rr[:, 2] - rr[:, 3])
    C = np.column_stack([np.full(n, mi), ct, m[:, 1], oa.sum(1), ea.sum(1), sd, sm(own, 8, oa), sm(own, 5, oa), sm(own, 6, oa),
                         sm(own, 7, oa), sm(own, 9, oa), sm(own, 10, oa), sm(own, 12, oa), sm(own, 13, oa), m[:, 7], m[:, 8],
                         me[:, 5], me[:, 6], me[:, 8], me[:, 9], me[:, 12], me[:, 13], me[:, 11], me[:, 16], me[:, 17] > 0,
                         ((mates[:, :, 17] > 0) & ma).sum(1), bk, dist(bomb, sites[0]), dist(bomb, sites[1]), cen, spread,
                         nansort(dist(mp, sites[0]), ma), nansort(dist(mp, sites[1]), ma), (ea & (age < 5)).sum(1), rec.sum(1),
                         (rec & (dist(seen, sites[0]) < 1200)).sum(1), (rec & (dist(seen, sites[1]) < 1200)).sum(1),
                         (seen[:, :, 0] * rec).sum(1) / nr, (seen[:, :, 1] * rec).sum(1) / nr,
                         np.where(ea, age, 999).min(1)]).astype(np.float32)
    fp, pos = foe[:, :, 1:4], me[:, 1:4]
    ke = np.maximum(ea.sum(1), 1)
    ec = (fp * ea[:, :, None]).sum(1) / ke[:, None]
    de = np.where(ea, dist(pos[:, None], fp), 9e3)
    j = de.argmin(1)
    ne, near = fp[np.arange(n), j], foe[np.arange(n), j]
    md = np.where(ma[:, :, None] & ea[:, None], dist(mp[:, :, None], fp[:, None]), 9e3).min((1, 2))
    speed = lambda A: np.hypot(A[..., 14], A[..., 15])
    near = nearest_place(np.concatenate([mp, seen, np.nan_to_num(bomb)[:, None]], 1), centres)
    here = nearest_place(pos, centres)
    P = place_feats(pos[:, None], mp, ma, seen, age, ea, bomb, st, here[:, None], near, np.zeros(n, int), walk[None], vis[None])[:, 0]
    H = np.column_stack([sm(foe, 8, ea), sm(foe, 9, ea), sm(foe, 12, ea), sm(foe, 13, ea), sm(foe, 6, ea), ec[:, 0], ec[:, 1],
                         np.sqrt((((fp - ec[:, None]) ** 2).sum(2) * ea).sum(1) / ke), nansort(foe[:, :, 5], ea),
                         nansort(dist(fp, sites[0]), ea), nansort(dist(fp, sites[1]), ea), np.sort(de, 1)[:, :2],
                         angle(pos, me[:, 4], ne), angle(ne, near[:, 4], pos), md, me[:, 14], me[:, 15], speed(me),
                         (speed(own) * oa).sum(1), (speed(foe) * ea).sum(1), (foe[:, :, 16] * ea).sum(1), np.sin(np.radians(me[:, 4])),
                         np.cos(np.radians(me[:, 4])), here]).astype(np.float32)
    half = np.array([f"{a}|{b}" for a, b in teams])[r]
    _, half = np.unique(half, return_inverse=True)
    win = np.where(ct == 1, 1 - rr[:, 1], rr[:, 1])
    meta = np.column_stack([r, t, ct, i, win, half, O[:, 8], O[:, 9], nearest_place(O[:, 5:8], centres)]).astype(np.int32)
    raw = np.concatenate([mp.reshape(n, 12), ma, seen.reshape(n, 15), age, ea, bomb, fp.reshape(n, 15), near, O[:, 10:13]], 1).astype(np.float32)
    return meta, C, P, H, raw


def unpack(raw):
    n = len(raw)
    return (raw[:, :12].reshape(n, 4, 3), raw[:, 12:16] > 0, raw[:, 16:31].reshape(n, 5, 3), raw[:, 31:36], raw[:, 36:41] > 0,
            raw[:, 41:44], raw[:, 44:59].reshape(n, 5, 3), raw[:, 59:69].astype(int))


def fit_places(files, infos):
    from sklearn.cluster import KMeans
    rng, geo = np.random.default_rng(0), {}
    for mp in sorted({i[0] for i in infos}):
        fs = [f for f, i in zip(files, infos) if i[0] == mp and event_key(i[1]) not in CHECK]
        if len(fs) < MINMAP:
            continue
        fs = [fs[k] for k in rng.permutation(len(fs))[:60]]
        pos, pl = [], []
        for f in fs:
            z = np.load(f)
            A = z["S"][::5].reshape(-1, 22)
            pos.append(A[A[:, 0] > 0][:, 1:4])
            pl.append(z["R"][:, 6:10])
        pos, pl = np.concatenate(pos), np.concatenate(pl)
        sites = np.array([np.median(pl[pl[:, 0] == b][:, 1:], 0) for b in (0, 1)], np.float32)
        w = np.array([1, 1, 2])
        km = KMeans(NPLACE, n_init=2, random_state=0).fit(pos[rng.permutation(len(pos))[:40000]] * w)
        geo[mp] = (len(geo), sites, (km.cluster_centers_ / w).astype(np.float32))
    return geo


def build(files, infos, geo, out, pool):
    keep = [(f, i) for f, i in zip(files, infos) if i[0] in geo]
    res = pool.map(rows, [(f, *geo[i[0]]) for f, i in keep], 4)
    ok = [k for k, r in enumerate(res) if r]
    num = np.concatenate([np.full(len(res[k][0]), a, np.int32) for a, k in enumerate(ok)])
    part = [np.concatenate([res[k][j] for k in ok]) for j in range(5)]
    np.savez(out, match=num, info=np.array([keep[k][1] for k in ok]), meta=part[0], C=part[1], P=part[2], H=part[3], raw=part[4])
    print("matches", len(ok), "decisions", len(num))


if __name__ == "__main__":
    d, out, n, gf = sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4]
    files = sorted(glob.glob(d + "/*.npz"))
    infos = [[str(x) for x in np.load(f)["info"]] for f in files]
    if "--fit" in sys.argv:
        pickle.dump(fit_places(files, infos), open(gf, "wb"))
        sys.exit()
    with Pool(n) as p:
        build(files, infos, pickle.load(open(gf, "rb")), out, p)
