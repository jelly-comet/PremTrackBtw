"""What the hand does in a flick: the aim movement that ends in a shot at an enemy.

    python flicks.py extract          # one small file per match in CACHE (about 2 s a match, two at a time)
    python flicks.py                  # the table, from the cache
    python flicks.py match FILE.npz   # one match's flicks per seat, to compare with examples/hand_moments.rs

A flick, as in crates/analysis/src/hand/flicks.rs:
- The first shot of a burst (half a second without one before it) of a rifle, pistol or SMG, in a live round.
- The view is read at the player's own frames (`moments`), at their own times. The ends of the commands
  have the time between frames in them: three times rougher, and rougher the fewer frames a player has.
- The main movement is the fastest one of the last half second: from where it rises above 15% of its top
  speed to where it falls below that, or dips below half of it and picks up again, or to the shot.
  It's 2 to 20 degrees long.
- The target is the enemy nearest to the crosshair at the shot, within 6 degrees of the line from their
  head to their chest, where they were 7 ticks earlier: what a hit's shooter saw (ping and interpolation;
  the hits on enemies who run sideways fit that best).

Steadiness: a player's match is split in random halves of its rounds, 40 times; `r1` is what the
correlation makes for a whole match (Spearman-Brown), `r10` for ten. `cross` is the correlation between
different matches of the same player. The slope is per 5,000 Premier points, its range from drawing
whole matches again. Definitions were chosen on one half of the matches (`half` 0) and confirmed on the other.
"""
import glob
import hashlib
import os
import sys
from multiprocessing import Pool

import numpy as np

from pack import load

DATA, CACHE = "/home/user/data/dev-npz", "/home/user/data/work-flicks/events"
GUNS = [{"ak47", "m4a1", "m4a1_silencer", "galilar", "famas", "aug", "sg556"},
        {"glock", "usp_silencer", "hkp2000", "p250", "fiveseven", "tec9", "cz75a", "deagle", "revolver", "elite"},
        {"mac10", "mp9", "mp7", "ump45", "p90", "bizon", "mp5sd"},
        {"awp", "ssg08", "g3sg1", "scar20", "negev", "m249", "nova", "xm1014", "sawedoff", "mag7"}]
SMOOTH = np.exp(-0.5 * np.arange(-3, 4) ** 2)
SMOOTH /= SMOOTH.sum()
SHOT, WINDOW, LAG = 128, 64, 7          # samples of half a tick: 64 ticks to the shot, the last 32 searched
COLUMNS = ["tick", "slot", "person", "rating", "round", "gun", "distance", "size", "past", "below", "miss", "speed",
           "peak", "corrections", "after", "whole", "jerk", "aside", "fps", "counts"]


def wrap(a):
    return (a + 180) % 360 - 180


def flicks(m):
    """Every flick of a match, as rows of COLUMNS."""
    info, c, t = m.info, m.c, m.t
    keep = t["tick"] % 2 == 0
    first, slots = t["tick"].min() // 2, 1 + max(t["slot"].max(), c["slot"].max())
    where = (t["tick"][keep] // 2 - first, t["slot"][keep])
    feet = np.full((where[0].max() + 2, slots, 3), np.nan)
    tall, team = np.zeros(feet.shape[:2]), np.zeros(feet.shape[:2], int)
    feet[where] = np.stack([t["x"], t["y"], t["z"]], 1)[keep]
    tall[where] = np.where(t["ducked"], 46.0, 64.0)[keep]
    team[where] = t["team"][keep]

    def at(slot, tick, share=1.0):
        """Where a player's eyes are, or a share of that height."""
        i = int(np.floor(tick / 2))
        w, i = tick / 2 - i, i - first
        if not 0 <= i < len(feet) - 1 or np.isnan(feet[i, slot, 0]):
            return None
        a, b = (feet[k, slot] + [0, 0, tall[k, slot] * share] for k in (i, i + 1))
        return a if np.isnan(b[0]) else a * (1 - w) + b * w

    def offset(me, enemy, tick, yaw, pitch):
        """How far left of the enemy the view is, how far below their head, how far off the line from head to chest, in degrees; and how far away they are."""
        eye, head, chest = at(me, tick), at(enemy, tick - LAG), at(enemy, tick - LAG, 0.7)
        if eye is None or head is None:
            return None
        flat = np.hypot(*(head - eye)[:2])
        up = [-np.degrees(np.arctan2((p - eye)[2], flat)) for p in (head, chest)]
        x = wrap(yaw - np.degrees(np.arctan2(*(head - eye)[1::-1]))) * np.cos(np.radians(pitch))
        return x, pitch - up[0], pitch - np.clip(pitch, up[0], up[1]), float(np.linalg.norm(head - eye))

    series = {}
    for s in np.unique(c["slot"]):
        k = np.flatnonzero(c["slot"] == s)
        n = c["moments"][k].astype(int)
        start = np.r_[0, np.cumsum(n)]
        mo = m.moments[np.repeat(c["moment_at"][k] - start[:-1], n) + np.arange(n.sum())].astype("f8")
        time = np.repeat(c["client_tick"][k], n) + mo[:, 0] + mo[:, 1]
        counts = np.cumsum(np.abs(c["dx"][k]) + np.abs(c["dy"][k]))
        series[s] = c["tick"][k], c["attack"][k], start, np.repeat(np.arange(len(k)), n), time, mo[:, 5], mo[:, 4], counts

    live = [(next(x for x in (r[2], r[1], r[3]) if x is not None), r[3], r[0]) for r in info["rounds"] if not r[4]]
    seats, rows, last = sorted(info["seats"]), [], {}
    for tick, code, weapon, *_ in sorted((s for s in info["shots"] if s[1]), key=lambda s: s[0]):
        gun = next((g for g, names in enumerate(GUNS) if weapon.removeprefix("weapon_").removesuffix("_off") in names), None)
        if gun is None:
            continue
        before, last[code] = last.get(code, -999), tick
        number = next((n for a, b, n in live if a <= tick <= b), None)
        slot = next((s for a, s, p in reversed(seats) if a <= tick and p == code), None)
        if gun == 3 or tick - before < 32 or number is None or slot not in series:
            continue
        ticks, attack, start, owner, time, yaw, pitch, counts = series[slot]
        i = np.arange(np.searchsorted(ticks, tick), np.searchsorted(ticks, tick, "right"))
        if not len(i):
            continue
        fired = [start[j] + attack[j] for j in i if attack[j] >= 0]
        shot = fired[0] if fired else start[i[0] + 1] - 1
        a, b = shot, shot
        while a > 0 and time[a] > time[shot] - SHOT / 2 - 2:
            a -= 1
        while b < len(time) - 1 and time[b] < time[shot] + 2:
            b += 1
        x, step = time[a : b + 1], np.diff(time[a : b + 1])
        if len(x) < 2 or step.min() < -0.001 or step.max() > 4 or x[0] > time[shot] - SHOT / 2 - 2:
            continue
        # Degrees left and down of the view at the shot, every half tick, smoothed.
        view = np.r_[0, np.cumsum(wrap(np.diff(yaw[a : b + 1])))]
        view = (view - view[shot - a]) * np.cos(np.radians(pitch[shot]))
        down = pitch[a : b + 1] - pitch[shot]
        grid = time[shot] + np.arange(-SHOT - 3, 5) / 2
        px, py = (np.convolve(np.interp(grid, x, v), SMOOTH, "valid") for v in (view, down))
        speed = np.hypot(np.diff(px), np.diff(py)) * 128
        peak = SHOT - WINDOW + int(np.argmax(speed[SHOT - WINDOW : SHOT]))
        slow = max(0.15 * speed[peak], 4.0)
        begin = peak
        while begin > 0 and speed[begin - 1] >= slow:
            begin -= 1
        end = peak + 1
        while end < SHOT and not (speed[end] < slow or speed[end] < 0.5 * speed[peak] and speed[end] <= speed[end - 1] and speed[end] < speed[end + 1]):
            end += 1
        size = np.hypot(px[end] - px[begin], py[end] - py[begin])
        begun = shot - a
        while begun > 0 and x[begun] > time[shot] + (begin - SHOT) / 2:
            begun -= 1
        moved = counts[owner[shot]] - counts[max(owner[a + begun] - 1, 0)]
        if not 2 <= size < 20 or moved == 0:
            continue
        near = None
        i = int(np.floor((tick - LAG) / 2)) - first
        for enemy in range(slots):
            if not 0 <= i < len(feet) or team[i, enemy] not in (2, 3) or team[i, enemy] == team[min(tick // 2 - first, len(feet) - 1), slot] or enemy == slot:
                continue
            o = offset(slot, enemy, tick, yaw[shot], pitch[shot])
            if o and (near is None or np.hypot(o[0], o[2]) < np.hypot(near[1][0], near[1][2])):
                near = enemy, o
        if near is None or np.hypot(near[1][0], near[1][2]) >= 6:
            continue
        o = offset(slot, near[0], tick + (end - SHOT) / 2, yaw[shot] + px[end] / np.cos(np.radians(pitch[shot])), pitch[shot] + py[end])
        if o is None:
            continue
        ux, uy = (px[end] - px[begin]) / size, (py[end] - py[begin]) / size
        after = speed[end + 1 : SHOT]
        bumps = (after > 6) & (after > speed[end:SHOT - 1]) & (after >= speed[end + 2 : SHOT + 1])
        rank = info["ranks"].get(code, {})
        rows.append([tick, slot, int(code, 16), rank.get("before", 0) if rank.get("kind") == 11 else 0, number, gun, near[1][3], size,
                     o[0] * ux + o[2] * uy, o[1], np.hypot(near[1][0], near[1][1]), speed[SHOT - 2 : SHOT + 1].mean(), speed[peak],
                     bumps.sum(), (SHOT - end) / 0.128, (SHOT - begin) / 0.128,
                     np.log(np.sum(np.diff(speed[SHOT - WINDOW : SHOT + 1] * 128, 2) ** 2) / speed[peak] ** 2 + 1e-3), abs(o[0] * uy - o[2] * ux),
                     2 * np.sum((x > time[shot] - 32) & (x <= time[shot])), moved])
    return np.array(rows).reshape(-1, len(COLUMNS))


def extract(path):
    out = f"{CACHE}/{os.path.basename(path)[:-4]}.npy"
    if not os.path.exists(out):
        try:
            rows = flicks(load(path))
        except (EOFError, OSError, ValueError, KeyError) as e:   # still being written
            return print("skipped", os.path.basename(path), repr(e))
        np.save(out, rows)


# What was measured of a flick: its value per flick, then its plain words. The first four were picked on
# half 0; "ended low" and "miss" held on half 1 and ship, the other two didn't.
METRICS = {
    "ended low": (lambda e: e["below"] > 1, "main movement ended more than 1 degree below the head"),
    "stopped short": (lambda e: e["past"] < -0.2 * e["size"], "main movement ended short of the enemy by over a fifth of its length"),
    "mouse still": (lambda e: e["speed"] < 3, "shot fired with the view under 3 degrees a second"),
    "miss": (lambda e: np.minimum(e["miss"], 3), "degrees from the head at the shot, 3 at most"),
    "went past": (lambda e: e["past"] > 0.2 * e["size"], "main movement ended past the enemy by over a fifth"),
    "past deg": (lambda e: np.clip(e["past"], -3, 3), "signed error of the main movement, 3 at most"),
    "corrections": (lambda e: e["corrections"], "speed bumps between the main movement and the shot"),
    "end to shot ms": (lambda e: e["after"], "from the main movement's end to the shot"),
    "start to shot ms": (lambda e: e["whole"], "from the main movement's start to the shot"),
    "peak speed": (lambda e: np.log2(e["peak"]), "top speed, in doublings"),
    "peak per degree": (lambda e: np.log2(e["peak"] / e["size"]), "top speed for the length, in doublings"),
    "aside": (lambda e: np.minimum(e["aside"], 3), "error across the main movement's direction"),
    "jerk": (lambda e: e["jerk"], "roughness of the speed over the last half second"),
    "speed at shot": (lambda e: np.log2(1 + e["speed"]), "speed at the shot, in doublings"),
}


def score(v, e, chosen, adjust=None, least=8, seed=1):
    """Steadiness and slope of a value per flick over the matches `chosen`."""
    rng = np.random.default_rng(seed)
    v, e = np.asarray(v, float)[chosen], {k: x[chosen] for k, x in e.items()}
    if adjust is not None:
        z = np.column_stack([np.ones(len(v)), adjust[chosen]])
        v = v - z @ np.linalg.lstsq(z, v, rcond=None)[0] + v.mean()
    who, g = np.unique(np.stack([e["match"], e["person"]], 1), axis=0, return_inverse=True)
    g, n = g.ravel(), np.bincount(g.ravel())
    ok, mean = n >= least, np.bincount(g, v) / n
    rs = []
    for _ in range(40):
        half = rng.random((len(n), 64)).argsort(1).argsort(1)[g, e["round"].astype(int) % 64] % 2 == 0
        a, b = (np.bincount(g[h], minlength=len(n)) for h in (half, ~half))
        x, y = np.bincount(g[half], v[half], len(n)) / np.maximum(a, 1), np.bincount(g[~half], v[~half], len(n)) / np.maximum(b, 1)
        k = ok & (a >= 3) & (b >= 3)
        rs.append(np.corrcoef(x[k], y[k])[0, 1])
    r = np.mean(rs)
    r1 = 2 * r / (1 + r)
    pairs = [(mean[i], mean[j]) for i in range(len(n)) for j in range(len(n)) if i != j and who[i, 1] == who[j, 1] and ok[i] and ok[j]]
    rating = np.zeros(len(n))
    rating[g] = e["rating"] / 5000
    q = ok & (rating > 0)
    x, y, w, games = rating[q], mean[q], np.minimum(n[q], 60.0), np.unique(who[q, 0], return_inverse=True)[1]

    def slope(w):
        d = x - np.average(x, weights=w)
        return (w * d * y).sum() / (w * d * d).sum()

    draws = [slope(w * np.bincount(rng.integers(0, games.max() + 1, games.max() + 1), minlength=games.max() + 1)[games]) for _ in range(1000)]
    return {"players": int(ok.sum()), "rated": int(q.sum()), "flicks": int(n[ok].sum()), "mean": mean[ok].mean(), "r1": r1, "r10": 10 * r1 / (1 + 9 * r1),
            "cross": np.corrcoef(np.array(pairs).T)[0, 1] if len(pairs) > 5 else np.nan, "pairs": len(pairs) // 2,
            "slope": slope(w), "low": np.percentile(draws, 2.5), "high": np.percentile(draws, 97.5)}


def events():
    files = sorted(glob.glob(CACHE + "/*.npy"))
    parts = [np.load(f) for f in files]
    a = np.concatenate(parts)
    e = {k: a[:, i] for i, k in enumerate(COLUMNS)}
    e["match"] = np.repeat(np.arange(len(parts)), [len(p) for p in parts])
    half = [hashlib.md5(os.path.basename(f)[:-4].encode()).digest()[0] & 1 for f in files]
    e["half"] = np.repeat(half, [len(p) for p in parts])
    return e


def table():
    e = events()
    print(len(np.unique(e["match"])), "matches,", len(e["tick"]), "flicks")
    far = np.log2(np.maximum(e["distance"], 50))
    fair = np.column_stack([e["gun"] == 1, e["gun"] == 2, np.log2(e["size"]), far, far**2])
    setup = np.column_stack([fair, np.log2(np.maximum(e["fps"], 20)), np.log2(e["counts"] / e["size"])])
    print(f"{'':28s}{'players':>8s}{'rated':>6s}{'flicks':>7s}{'mean':>8s}{'r1':>6s}{'r10':>6s}{'cross':>7s}{'slope':>9s}  95% range")
    for name, (f, _) in METRICS.items():
        v = f(e)
        cuts = [("chosen on", e["half"] == 0, None), ("confirmed on", e["half"] == 1, None), ("all", e["half"] >= 0, None)]
        if name in list(METRICS)[:4]:
            cuts += [("rifles", e["gun"] == 0, None), ("same gun, size, distance", e["half"] >= 0, fair), ("and fps, mouse counts", e["half"] >= 0, setup)]
        print(name)
        for label, chosen, adjust in cuts:
            s = score(v, e, chosen, adjust, 6 if label == "rifles" else 8)
            print(f"   {label:25s}{s['players']:8d}{s['rated']:6d}{s['flicks']:7d}{s['mean']:8.3f}{s['r1']:6.2f}{s['r10']:6.2f}{s['cross']:7.2f}{s['slope']:+9.4f}  [{s['low']:+.4f}, {s['high']:+.4f}]")


if __name__ == "__main__":
    if sys.argv[1:2] == ["extract"]:
        os.makedirs(CACHE, exist_ok=True)
        with Pool(2) as p:
            p.map(extract, sorted(glob.glob(DATA + "/*.npz")), chunksize=1)
    elif sys.argv[1:2] == ["match"]:
        for r in flicks(load(sys.argv[2])):
            print(*(int(v) for v in r[:2]), *(f"{v:.4f}" for v in r[7:12]))
    else:
        table()
