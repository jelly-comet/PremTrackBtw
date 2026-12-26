"""Walking distance and sight between a map's 40 places, from the match data thread's lookups.

    python tables.py PLACES.pkl MAPS_DIR GEO_DIR DATA_CODE_DIR      adds them to PLACES.pkl

MAPS_DIR: /mnt/project-files/win-engine-data/maps. GEO_DIR: filled by get_assets.sh. DATA_CODE_DIR: research/win-engine/data.
"""
import pickle
import sys
import numpy as np


def tables(m, centres, sites):
    """[P,P+2] walking distance to each place and both sites; [P,P+2] whether standing eyes have a clear line."""
    n, to = len(centres), np.concatenate([centres, sites])
    i, j = (x.ravel() for x in np.meshgrid(np.arange(n), np.arange(n), indexing="ij"))
    pos = np.zeros((len(i), 10, 3), np.float32)
    pos[:, 0], pos[:, 1] = centres[i], centres[j]
    alive = np.zeros((len(i), 10), bool)
    alive[:, :2] = True
    W, S = m.walk(pos, alive, np.zeros((len(i), 3), np.float32))[:2]
    walk = np.full((n, n + 2), np.nan, np.float32)
    walk[i, j] = W[:, 0, 1]
    walk[i[j == 0], n:] = S[j == 0, 0]
    walk[np.arange(n), np.arange(n)] = 0
    walk[walk > 60000] = np.nan
    i, j = (x.ravel() for x in np.meshgrid(np.arange(n), np.arange(n + 2), indexing="ij"))
    eye = np.array([0, 0, 64], np.float32)
    v = np.asarray(m.vis.is_visible_many((centres[i] + eye).astype(np.float32), (to[j] + eye).astype(np.float32)).to_numpy())
    return walk, v.reshape(n, n + 2).astype(np.float32)


if __name__ == "__main__":
    places, built, geo_dir, code = sys.argv[1:5]
    sys.path.insert(0, code)
    from maps import Map
    geo = pickle.load(open(places, "rb"))
    for name, g in geo.items():
        w, v = tables(Map("csgo", name, built, geo_dir), g[2], g[1])
        if name == "de_train":  # the CS2 map differs too much for sight lines
            v[:] = np.nan
        geo[name] = (*g[:3], w, v)
        straight = np.sqrt(((g[2][:, None] - g[2][None]) ** 2).sum(2))
        off = ~np.eye(len(w), dtype=bool)
        print(name, "no route %.2f" % np.isnan(w[:, :-2][off]).mean(), "walk over straight %.2f" % np.nanmedian((w[:, :-2] / np.maximum(straight, 1))[off]),
              "clear lines %.2f" % v[:, :-2][off].mean(), "to sites", np.nanmin(w[:, -2:], 0), flush=True)
    pickle.dump(geo, open(places, "wb"))
