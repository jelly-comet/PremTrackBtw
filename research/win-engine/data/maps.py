"""Walking distances and sight lines on a map.

    python maps.py GAME ASSET_DIR OUT_DIR [MAP ...]     builds OUT_DIR/GAME_MAP.npz

GAME is csgo or cs2. ASSET_DIR is filled by get_assets.sh. Walking follows the game's own
navigation areas: from door to door, drops one way only.
"""
import csv, json, os, sys
import numpy as np
from numba import njit, prange
from scipy.sparse import csr_matrix
from scipy.sparse.csgraph import connected_components, dijkstra
from scipy.spatial import cKDTree

CSGO_MAPS = ["de_ancient", "de_dust2", "de_inferno", "de_mirage", "de_nuke", "de_overpass", "de_train", "de_vertigo"]
STEP = 32.0       # spacing of the points that say which area a spot belongs to
DOOR = 120.0      # a wide opening gets a crossing point about this often
REPS = 256        # floor points the control shares are measured on
NEAR_SITE = 1200  # walking distance that counts as "around" a site
ZW = 2.0          # height counts double when finding the area, so floors don't mix
INF = 60000
SHORTCUT = 420.0  # straight walks up to this long are linked directly


def load_csgo(d, name):
    areas, site = {}, {}
    with open(f"{d}/csgo/nav_info.csv") as f:
        for r in csv.DictReader(f):
            if r["mapName"] != name:
                continue
            x0, y0, z0, x1, y1, z1 = (float(r[k]) for k in ("northWestX", "northWestY", "northWestZ", "southEastX", "southEastY", "southEastZ"))
            i = int(r["areaId"])
            # The two other corners' heights are not in this file: take the mean.
            m = (z0 + z1) / 2
            areas[i] = np.array([(x0, y0, z0), (x1, y0, m), (x1, y1, z1), (x0, y1, m)])
            if r["areaName"] in ("BombsiteA", "BombsiteB"):
                site[i] = "AB".index(r["areaName"][-1])
    links = {tuple(map(int, l.split(","))) for l in open(f"{d}/csgo/{name}.txt") if "," in l}
    return areas, {(a, b) for a, b in links if a in areas and b in areas and a != b}, site


def load_cs2(d, name):
    from awpy import NavMesh
    nav = NavMesh(f"{d}/navs/{name}.nav")
    areas, links, site = {}, set(), {}
    allh = [(h["name"], np.array(h["planes"])) for h in json.load(open(f"{d}/callouts.json"))[name] if h["name"] in ("BombsiteA", "BombsiteB")]
    for a in map(nav.area, nav.areas["area_id"]):
        if a["hull_index"]:
            continue
        i = a["area_id"]
        areas[i] = np.array(a["corners"], float)
        c = areas[i].mean(0) + (0, 0, 20)
        for n, h in allh:
            if (h[:, :3] @ c <= h[:, 3] + 1).all():
                site[i] = "AB".index(n[-1])
    for i in areas:
        links |= {(i, j) for j in nav.neighbors(i) if j in areas and j != i}
    return areas, links, site


def boundary(poly):
    pts = []
    for a, b in zip(poly, np.roll(poly, -1, 0)):
        n = max(1, int(np.ceil(np.linalg.norm(b - a) / 16)))
        pts.append(a + (b - a) * (np.arange(n) / n)[:, None])
    return np.concatenate(pts)


def on_polygon(p, poly):
    """Closest point of the polygon's outline to each p."""
    a, b = poly, np.roll(poly, -1, 0)
    ab = b - a
    t = np.clip(((p[:, None] - a) * ab).sum(2) / np.maximum((ab ** 2).sum(1), 1e-6), 0, 1)
    q = a + t[..., None] * ab
    k = ((p[:, None] - q) ** 2).sum(2).argmin(1)
    return q[np.arange(len(p)), k]


def floor_points(poly):
    lo, hi = poly.min(0), poly.max(0)
    gx = np.arange(lo[0] + min(STEP, hi[0] - lo[0]) / 2, hi[0], STEP)
    gy = np.arange(lo[1] + min(STEP, hi[1] - lo[1]) / 2, hi[1], STEP)
    g = np.stack(np.meshgrid(gx, gy), -1).reshape(-1, 2)
    e = np.roll(poly, -1, 0) - poly
    cr = e[:, 0] * (g[:, None, 1] - poly[:, 1]) - e[:, 1] * (g[:, None, 0] - poly[:, 0])
    g = g[(cr >= -1e-6).all(1) | (cr <= 1e-6).all(1)]
    c = poly.mean(0)
    A = np.c_[poly[:, :2] - c[:2], np.ones(len(poly))]
    w = np.linalg.lstsq(A, poly[:, 2], rcond=None)[0]
    z = np.clip(np.c_[g - c[:2], np.ones(len(g))] @ w, lo[2], hi[2])
    return np.concatenate([np.c_[g, z], c[None]]), len(g)


CELL, LAYERS = 16.0, 5
UP, DOWN = 40.0, 64.0   # height change allowed within one cell: a step or a jump up, a small drop


def raster(polys):
    """Floor heights on a fine grid, up to LAYERS per cell, for telling whether a straight line can be walked."""
    lo = np.min([p[:, :2].min(0) for p in polys], 0) - 2 * CELL
    n = np.ceil((np.max([p[:, :2].max(0) for p in polys], 0) + 2 * CELL - lo) / CELL).astype(int)
    G = np.full((n[0], n[1], LAYERS), np.nan, np.float32)
    for poly in polys:
        c = poly.mean(0)
        A = np.c_[poly[:, :2] - c[:2], np.ones(len(poly))]
        w = np.linalg.lstsq(A, poly[:, 2], rcond=None)[0]
        a, b = ((poly[:, :2].min(0) - lo) / CELL - 1).astype(int), ((poly[:, :2].max(0) - lo) / CELL + 1).astype(int)
        I, J = np.meshgrid(np.arange(a[0], b[0] + 1), np.arange(a[1], b[1] + 1), indexing="ij")
        q = np.stack([I, J], -1).reshape(-1, 2)
        xy = lo + (q + .5) * CELL
        e = np.roll(poly, -1, 0) - poly
        l = np.maximum(np.linalg.norm(e[:, :2], axis=1), 1e-6)
        cr = (e[:, 0] * (xy[:, None, 1] - poly[:, 1]) - e[:, 1] * (xy[:, None, 0] - poly[:, 0])) / l
        k = (cr >= -CELL * .6).all(1) | (cr <= CELL * .6).all(1)
        z = np.clip(np.c_[xy[k] - c[:2], np.ones(k.sum())] @ w, poly[:, 2].min(), poly[:, 2].max())
        for (i, j), h in zip(q[k], z):
            for m in range(LAYERS):
                if np.isnan(G[i, j, m]) or abs(G[i, j, m] - h) < 12:
                    G[i, j, m] = h if np.isnan(G[i, j, m]) else G[i, j, m]
                    break
    return G, lo


@njit(cache=True, fastmath=False)
def straight(G, lx, ly, ax, ay, az, bx, by, bz):
    """Whether one can walk straight from a to b."""
    d = np.sqrt((bx - ax) ** 2 + (by - ay) ** 2)
    n = int(d / CELL) + 1
    z = az
    for s in range(1, n + 1):
        i, j = int((ax + (bx - ax) * s / n - lx) / CELL), int((ay + (by - ay) * s / n - ly) / CELL)
        if i < 0 or j < 0 or i >= G.shape[0] or j >= G.shape[1]:
            return False
        best = 1e9
        for m in range(LAYERS):
            h = G[i, j, m]
            if np.isnan(h):
                break
            if -DOWN <= h - z <= UP and abs(h - z) < abs(best):
                best = h - z
        if best > 1e8:
            return False
        z += best
    return abs(z - bz) < UP


@njit(cache=True, parallel=True)
def straight_many(G, lx, ly, A, B, i, j):
    out = np.zeros(len(i), np.bool_)
    for k in prange(len(i)):
        a, b = A[i[k]], B[j[k]]
        out[k] = straight(G, lx, ly, a[0], a[1], a[2], b[0], b[1], b[2])
    return out


def _paths(G):
    from concurrent.futures import ThreadPoolExecutor
    n = G.shape[0]
    with ThreadPoolExecutor(4) as ex:          # SciPy releases the lock while it searches
        return np.concatenate(list(ex.map(lambda c: np.minimum(dijkstra(G, indices=c), INF).astype(np.float32), np.array_split(np.arange(n), 16))))


def size(poly):
    x, y = poly[:, 0], poly[:, 1]
    return abs((x * np.roll(y, -1) - y * np.roll(x, -1)).sum()) / 2


def build(game, d, name, seen=()):
    """seen: links between areas that players were observed to use, where the game's own list has none."""
    areas, links, site = (load_csgo if game == "csgo" else load_cs2)(d, name)
    links = links | {(a, b) for a, b in seen if a in areas and b in areas}
    ids = sorted(areas)
    ix = {a: i for i, a in enumerate(ids)}
    polys = [areas[a] for a in ids]
    A, B, PA, PB = [], [], [], []
    for a, b in sorted(links):
        pa = boundary(areas[a])
        pb = on_polygon(pa, areas[b])
        g = np.linalg.norm(pa - pb, axis=1)
        k = np.flatnonzero(g <= g.min() + 8)
        near = pa[k]
        axis = np.ptp(near[:, :2], axis=0).argmax()
        k = k[np.argsort(near[:, axis])]
        n = max(1, int(round(np.ptp(near[:, axis]) / DOOR)))
        for j in {int((i + .5) * len(k) / n) for i in range(n)}:
            A.append(ix[a]); B.append(ix[b]); PA.append(pa[k[j]]); PB.append(pb[k[j]])
    A, B, PA, PB = np.array(A), np.array(B), np.array(PA, np.float32), np.array(PB, np.float32)
    N, C = len(A), np.linalg.norm(PA - PB, axis=1)
    by = [np.flatnonzero(A == i) for i in range(len(ids))]
    ri, ci, w = [], [], []
    for i in range(N):
        o = by[B[i]]
        ri.append(np.full(len(o), i)); ci.append(o)
        w.append(np.linalg.norm(PB[i] - PA[o], axis=1) + C[o] + 1e-3)
    # Areas are small and door to door zigzags, so also link crossings with a clear straight walk.
    grid, lo = raster(polys)
    tb, ta = cKDTree(PB), cKDTree(PA)
    pr = tb.sparse_distance_matrix(ta, SHORTCUT, output_type="ndarray")
    pr = pr[pr["v"] > 24]
    ok = straight_many(grid, lo[0], lo[1], PB, PA, pr["i"].astype(np.int64), pr["j"].astype(np.int64))
    pr = pr[ok]
    w0 = np.concatenate(w)
    ri, ci = np.concatenate([*ri, pr["i"]]), np.concatenate([*ci, pr["j"]])
    w = np.concatenate([w0, pr["v"] + C[pr["j"]] + 1e-3])
    k = np.lexsort((w, ci, ri))                 # keep the shortest of double links
    k = k[np.r_[True, (np.diff(ri[k]) != 0) | (np.diff(ci[k]) != 0)]]
    G = csr_matrix((w[k], (ri[k], ci[k])), (N, N))
    D = np.minimum(_paths(G), INF).astype(np.uint16)
    fp = [floor_points(p) for p in polys]
    pts = np.concatenate([f[0] for f in fp])
    own = np.repeat(np.arange(len(ids)), [len(f[0]) for f in fp])
    wt = np.concatenate([np.full(len(f[0]), size(p) / len(f[0])) for f, p in zip(fp, polys)])
    st = np.full(len(ids), -1)
    for a, s in site.items():
        st[ix[a]] = s
    # Control is measured on the main connected part of the map only.
    comp = connected_components(csr_matrix((np.ones(N), (A, B)), (len(ids),) * 2), connection="strong")[1]
    big = np.bincount(comp, minlength=1, weights=[size(p) for p in polys]).argmax()
    main = np.flatnonzero(comp[own] == big)
    rep = [main[np.linalg.norm(pts[main] - pts[main].mean(0), axis=1).argmin()]]
    far = np.full(len(main), np.inf)
    for _ in range(REPS - 1):
        far = np.minimum(far, np.linalg.norm((pts[main] - pts[rep[-1]]) * (1, 1, ZW), axis=1))
        rep.append(main[far.argmax()])
    rep = np.array(rep)
    near = cKDTree(pts[rep] * (1, 1, ZW)).query(pts[main] * (1, 1, ZW))[1]
    rw = np.bincount(near, wt[main], REPS)
    order = np.argsort(B, kind="stable")
    inn = np.searchsorted(B[order], np.arange(len(ids) + 1))
    order_o = np.argsort(A, kind="stable")
    out = np.searchsorted(A[order_o], np.arange(len(ids) + 1))
    # Distance from each crossing to the control points and to the sites.
    DR = np.full((N, REPS), INF, np.float32)
    for r, p in enumerate(rep):
        for j in order[inn[own[p]]:inn[own[p] + 1]]:
            DR[:, r] = np.minimum(DR[:, r], D[:, j] + np.linalg.norm(PB[j] - pts[p]))
    DS = np.stack([D[:, np.flatnonzero(st[B] == s)].min(1) if (st[B] == s).any() else np.full(N, INF) for s in (0, 1)], 1)
    sr = np.zeros((2, REPS), bool)   # control points around each site
    for s in (0, 1):
        for r, p in enumerate(rep):
            o = order_o[out[own[p]]:out[own[p] + 1]]
            sr[s, r] = st[own[p]] == s or (np.linalg.norm(PA[o] - pts[p], axis=1) + C[o] + DS[o, s]).min(initial=INF) < NEAR_SITE
    return dict(D=D, PA=PA, PB=PB, C=C.astype(np.float32), out=out, oi=order_o, inn=inn, ii=order, pts=pts.astype(np.float32),
                own=own.astype(np.int32), site=st, DR=DR, DS=DS.astype(np.float32), rep=pts[rep].astype(np.float32),
                repa=own[rep], rw=rw.astype(np.float32), sr=sr, grid=grid, lo=lo, ids=np.array(ids))


@njit(cache=True, fastmath=True)
def _walk(pos, area, alive, bomb, bomba, D, PA, PB, C, out, oi, inn, ii, site, DR, DS, rep, repa, rw, sr, G, lo):
    F = len(pos)
    W = np.full((F, 10, 10), 65535, np.uint16)
    S = np.full((F, 10, 2), 65535, np.uint16)
    Bm = np.full((F, 10), 65535, np.uint16)
    K = np.zeros((F, 6), np.float32)
    R = rep.shape[0]
    d0 = np.empty(R, np.float32); tm = np.empty(R, np.float32); cm = np.empty(R, np.float32)
    tot = rw.sum(); near = np.array([(rw * sr[0]).sum(), (rw * sr[1]).sum()])

    def dist(ax, ay, az): return np.sqrt(ax * ax + ay * ay + az * az)

    for f in range(F):
        tm[:] = 1e9; cm[:] = 1e9
        for i in range(10):
            if not alive[f, i]:
                continue
            a = area[f, i]; p = pos[f, i]
            m = tm if i < 5 else cm
            s0 = s1 = 1e9
            d0[:] = 1e9
            for u in range(out[a], out[a + 1]):
                n = oi[u]
                h = dist(p[0] - PA[n, 0], p[1] - PA[n, 1], p[2] - PA[n, 2]) + C[n]
                s0 = min(s0, h + DS[n, 0]); s1 = min(s1, h + DS[n, 1])
                row = DR[n]
                for r in range(R):
                    v = h + row[r]
                    if v < d0[r]: d0[r] = v
            for r in range(R):
                if repa[r] == a: d0[r] = dist(p[0] - rep[r, 0], p[1] - rep[r, 1], p[2] - rep[r, 2])
                if d0[r] < m[r]: m[r] = d0[r]
            if site[a] == 0: s0 = 0
            if site[a] == 1: s1 = 0
            if s0 < 60000: S[f, i, 0] = int(s0)
            if s1 < 60000: S[f, i, 1] = int(s1)
            for j in range(11):
                if j == i or (j < 10 and not alive[f, j]) or (j == 10 and bomba[f] < 0):
                    continue
                q = pos[f, j] if j < 10 else bomb[f]
                b = area[f, j] if j < 10 else bomba[f]
                best = 1e9
                near_by = dist(p[0] - q[0], p[1] - q[1], p[2] - q[2])
                if a == b or (near_by < 900 and straight(G, lo[0], lo[1], p[0], p[1], p[2], q[0], q[1], q[2])):
                    best = dist(p[0] - q[0], p[1] - q[1], p[2] - q[2])
                else:
                    for u in range(out[a], out[a + 1]):
                        n = oi[u]
                        h = dist(p[0] - PA[n, 0], p[1] - PA[n, 1], p[2] - PA[n, 2]) + C[n]
                        if h >= best: continue
                        for v in range(inn[b], inn[b + 1]):
                            o = ii[v]
                            x = h + D[n, o] + dist(q[0] - PB[o, 0], q[1] - PB[o, 1], q[2] - PB[o, 2])
                            if x < best: best = x
                if best < 60000:
                    if j < 10: W[f, i, j] = int(best)
                    else: Bm[f, i] = int(best)
        t = c = a0 = a1 = tie = 0.0
        ct = 0.0
        for r in range(R):
            if tm[r] < cm[r]:
                t += rw[r]
                if sr[0, r]: a0 += rw[r]
                if sr[1, r]: a1 += rw[r]
            if abs(tm[r] - cm[r]) < 250: tie += rw[r]
            if tm[r] < 700: c += rw[r]
            if cm[r] < 700: ct += rw[r]
        K[f, 0] = t / tot; K[f, 1] = a0 / max(near[0], 1); K[f, 2] = a1 / max(near[1], 1)
        K[f, 3] = tie / tot; K[f, 4] = c / tot; K[f, 5] = ct / tot
    return W, S, Bm, K


class Map:
    def __init__(self, game, name, built, meshes):
        """`built`: the folder build() wrote to. `meshes`: the folder with the .mesh files."""
        from awpy import VisibilityChecker
        z = np.load(f"{built}/{game}_{name}.npz")
        self.z = {k: z[k] for k in z.files}
        self.tree = cKDTree(self.z["pts"] * (1, 1, ZW))
        self.vis = VisibilityChecker(f"{meshes}/{name}.mesh")

    def area(self, p):
        """The navigation area each point is in or closest to, and how far that is."""
        d, i = self.tree.query(np.asarray(p) * (1, 1, ZW))
        return self.z["own"][i], d

    def walk(self, pos, alive, bomb):
        """Walking distances: between players, to sites, to the bomb; and control shares."""
        a = np.zeros(pos.shape[:2], np.int64)
        a[alive] = self.area(pos[alive])[0]
        ok = np.isfinite(bomb).all(1) & (bomb != 0).any(1)
        ba = np.full(len(bomb), -1)
        if ok.any():
            ba[ok] = self.area(bomb[ok])[0]
        z = self.z
        return _walk(pos.astype(np.float32), a, alive, bomb.astype(np.float32), ba, *(z[k] for k in
                     ("D", "PA", "PB", "C", "out", "oi", "inn", "ii", "site", "DR", "DS", "rep", "repa", "rw", "sr", "grid", "lo")))


if __name__ == "__main__":
    import time
    game, d, o = sys.argv[1:4]
    os.makedirs(o, exist_ok=True)
    names = sys.argv[4:] or (CSGO_MAPS if game == "csgo" else [])
    used = f"{o}/seen_links_{game}.json"            # written by learn_links.py
    used = json.load(open(used)) if os.path.exists(used) else {}
    for n in names:
        t = time.time()
        z = build(game, d, n, [tuple(x) for x in used.get(n, [])])
        np.savez(f"{o}/{game}_{n}.npz", **z)
        print(game, n, "areas", len(z["site"]), "crossings", len(z["C"]), "site areas", (z["site"] == 0).sum(), (z["site"] == 1).sum(),
              "unreachable %.3f" % (z["D"] >= INF).mean(), "floor in main part %.3f" % (z["rw"].sum() / 1e6), "%.0fs" % (time.time() - t), flush=True)
