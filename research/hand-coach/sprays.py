"""How a player's sprays drift: research behind crates/analysis/src/hand/sprays.rs.

    python sprays.py extract        # sprays of the development matches, into the cache (minutes)
    python sprays.py [find|check]   # the table, from the cache (under a minute): on the half of the
                                    # matches the numbers were chosen on, on the other half, or both
    python sprays.py recoil         # every gun's recoil, as the Rust table has it
    python sprays.py match NAME     # one match's sprays, to compare with examples/hand_moments.rs

A bullet flies along the view plus the gun's recoil, which is the same in every spray of held fire.
So the bullets' path is known to the hundredth of a degree, but for the gun's random spread.

Chosen on the "find" half, before the "check" half was looked at: UNEVEN, SLIP and CLIMB, out of about
75 definitions (the table keeps those worth knowing about; the others were variants of them).
"""
import collections, glob, hashlib, os, pickle, sys
from concurrent.futures import ProcessPoolExecutor

import numpy as np
import pandas as pd

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from pack import load
from seal import is_sealed

NPZ, DEMOS, CACHE = "/home/user/data/dev-npz", "/home/user/data/dev", "/home/user/data/work-sprays"
# Rifles: ticks between two bullets of held fire (0.1 or 0.09 seconds).
CYCLE = {"ak47": 6.4, "m4a1": 5.76, "m4a1_silencer": 6.4, "galilar": 5.76, "famas": 5.76}
MIN_BULLETS = 5
# Bullets followed. Few sprays are longer, and the recoil has little left to climb.
MAX_BULLETS = 10
# Ticks without a shot before a spray, for the recoil to be back at its start.
REST = 48
# Ticks between where the server has an enemy and what the shooter sees: hits line up best at 7.
LAG = 7


def short(w):
    return w.removeprefix("weapon_").removesuffix("_off")


def is_gun(w):
    return not any(x in w for x in ("knife", "bayonet", "grenade", "flashbang", "molotov", "inferno", "decoy", "taser", "c4"))


def wrap(a):
    return (a + 180) % 360 - 180


def punches(name, m):
    """Every bullet the game reported as a hit: gun, recoil index and punch. Its gun is that of the shot in the same tick with about the same view."""
    from demoparser2 import DemoParser
    d = DemoParser(f"{DEMOS}/{name}.dem").parse_event("bullet_damage")
    at = {}
    for tick, _, w, p, y in m.info["shots"]:
        if p is not None:
            at.setdefault(tick, []).append((short(w), p, y))
    out = []
    for r in d.itertuples():
        for w, p, y in at.get(r.tick, []):
            view = r.shoot_ang_x - r.aim_punch_x, wrap(r.shoot_ang_y - r.aim_punch_y)
            if abs(p - view[0]) + abs(wrap(y - view[1])) < 2:
                out.append((w, r.recoil_index, r.aim_punch_x, r.aim_punch_y))
                break
    return out


def looks(m, slot):
    """Where a player looked at each of their frames, by their own clock (in ticks), and that clock at the trigger pulls, by tick."""
    c, view = m.c, m.moments
    rows = np.flatnonzero(c["slot"] == slot)
    count, at = c["moments"][rows].astype(int), c["moment_at"][rows]
    k = np.repeat(at - np.r_[0, np.cumsum(count)[:-1]], count) + np.arange(count.sum())
    clock = np.repeat(c["client_tick"][rows], count) + view[k, 0].astype(float) + view[k, 1]
    order = np.argsort(clock, kind="stable")
    pulls = {}
    for i in rows[(c["attack"][rows] >= 0) & (count > 0)]:
        j = c["moment_at"][i] + min(c["attack"][i], c["moments"][i] - 1)
        pulls[int(c["tick"][i])] = c["client_tick"][i] + float(view[j, 0]) + float(view[j, 1])
    return clock[order], view[k][order][:, 4:6].astype(float), pulls


def fired_at(clock, view, when):
    """The view at a moment: on the way from the frame before to the one after. Held fire has a bullet every
    cycle from the trigger pull, whatever the tick, and this gives the angle the game says they were fired at."""
    i = np.clip(np.searchsorted(clock, when, side="right"), 1, len(clock) - 1)
    share = np.clip((when - clock[i - 1]) / np.maximum(clock[i] - clock[i - 1], 1e-9), 0, 1)
    step = view[i] - view[i - 1]
    step[:, 1] = wrap(step[:, 1])
    return view[i - 1] + step * share[:, None]


def extract(path):
    name = os.path.basename(path)[:-4]
    out = f"{CACHE}/{name}.pkl"
    assert not is_sealed(name)
    if os.path.exists(out):
        return name, "cached"
    try:
        m = load(path)
    except Exception as e:
        return name, f"not ready: {e}"
    t, info = m.t, m.info
    n = int(t["tick"].max()) + 2
    slots = int(t["slot"].max()) + 1
    def table(cols):
        a = np.full((slots, n, len(cols)), np.nan, "f4")
        a[t["slot"], t["tick"]] = np.stack([c.astype("f4") for c in cols], 1)
        return a
    P = table([t["x"], t["y"], t["z"], np.where(t["ducked"], 46.0, 64.0), t["team"]])
    # The app has positions on even ticks only. Odd ones lie halfway, or are the one before when a player is gone after.
    after = np.full_like(P[:, 1::2], np.nan)
    after[:, :P[:, 2::2].shape[1]] = P[:, 2::2]
    before = P[:, 0::2][:, :after.shape[1]]
    P[:, 1::2] = np.where(np.isnan(after), before, (before + after) / 2)
    c = m.c
    M = np.zeros((slots, n, 2), "f4")
    ok = (c["tick"] >= 0) & (c["tick"] < n) & (c["slot"] < slots)
    np.add.at(M, (c["slot"][ok], c["tick"][ok]), np.stack([c["dx"][ok], c["dy"][ok]], 1))
    slot = {code: s for _, s, code in info["seats"] if code}
    live = [(next(t for t in (r[2], r[1], r[3]) if t is not None), r[3]) for r in info["rounds"] if not r[4]]
    hits = {}
    for tick, a, v, w, *_ in info["damages"]:
        if is_gun(w):
            hits.setdefault((a, tick), []).append(slot.get(v, -1))
    by = {}
    for s in info["shots"]:
        if s[1] in slot and s[3] is not None and is_gun(s[2]):
            by.setdefault(s[1], []).append(s)
    sprays = []
    for code, shots in by.items():
        s0 = slot[code]
        clock, view, pulls = looks(m, s0)
        shots.sort(key=lambda s: s[0])
        i = 0
        while i < len(shots):
            gun = short(shots[i][2])
            j = i + 1
            while j < len(shots) and short(shots[j][2]) == gun and abs(shots[j][0] - shots[i][0] - (j - i) * CYCLE.get(gun, 99)) < 1:
                j += 1
            run, before = shots[i:j], shots[i - 1][0] if i else -9999
            i = j
            a, z = run[0][0], run[-1][0]
            if gun not in CYCLE or len(run) < 3 or z + 1 >= n or not any(f <= a and z <= e for f, e in live) or a < 20:
                continue
            pull = pulls.get(a, pulls.get(a - 1))
            if pull is None:
                continue
            ticks = np.array([s[0] for s in run])
            when = pull + np.arange(len(run)) * CYCLE[gun]
            f, l = np.searchsorted(clock, [pull, when[-1]])
            me = P[s0, ticks]
            eye = me[:, :3] + me[:, 3:4] * [0, 0, 1]
            foes = []
            for s in range(slots):
                if s == s0 or not np.nanmax(P[s, a - 10:z + 1, 4], initial=-1) == 5 - me[0, 4]:
                    continue
                q = P[s, ticks - LAG]
                alive = ~np.isnan(P[s, ticks, 0])
                d = q[:, :3] - eye
                flat = np.hypot(d[:, 0], d[:, 1])
                yaw = np.degrees(np.arctan2(d[:, 1], d[:, 0]))
                head = -np.degrees(np.arctan2(d[:, 2] + q[:, 3], flat))
                chest = -np.degrees(np.arctan2(d[:, 2] + 0.7 * q[:, 3], flat))
                foes.append((s, np.where(alive[:, None], np.stack([head, chest, yaw, flat], 1), np.nan).astype("f4")))
            sprays.append(dict(code=code, gun=gun, tick=a, gap=a - before, ticks=ticks - a, view=fired_at(clock, view, when), looks=np.c_[clock[f:l + 2] - pull, view[f:l + 2]],
                               mouse=M[s0, a:z + 1].copy(), foes=foes, hits=[(k, h) for k, x in enumerate(ticks) for h in hits.get((code, int(x)), [])]))
    ranks = {k: r["before"] for k, r in info["ranks"].items() if r["kind"] == 11 and r["before"] > 0}
    rec = dict(name=name, ranks=ranks, sprays=sprays, punches=punches(name, m))
    with open(out + ".part", "wb") as f:
        pickle.dump(rec, f)
    os.rename(out + ".part", out)
    return name, len(sprays)


def follow(s, recoil):
    """A spray's bullets until it ends, turns to someone else or reaches MAX_BULLETS: the view, the bullets' path and the enemy shot at."""
    n = min(len(s["ticks"]), MAX_BULLETS)
    if n < MIN_BULLETS or s["gap"] < REST:
        return None
    view = s["view"][:n].astype(float)
    view[:, 1] = view[0, 1] + wrap(view[:, 1] - view[0, 1])
    path = view + recoil[s["gun"]][:n]
    # How far each bullet is from each enemy: beside the body, and above the head or below the chest.
    foes = {}
    for slot, f in s["foes"]:
        f = f[:n].astype(float)
        side = wrap(path[:, 1] - f[:, 2]) * np.cos(np.radians(path[:, 0]))
        up = path[:, 0] - np.clip(path[:, 0], f[:, 0], f[:, 1])
        foes[slot] = (np.hypot(side, up), side, up, f)
    hits = collections.Counter(h[1] for h in s["hits"] if h[0] < n and h[1] in foes)
    target = None
    if hits:
        target = max(hits, key=hits.get)
    else:
        near = {k: f[0][:4].mean() for k, f in foes.items() if not np.isnan(f[0][:4]).any()}
        if near and min(near.values()) < 4:
            target = min(near, key=near.get)
    end = n
    if target is not None:
        off = foes[target][0]
        others = np.array([f[0] for k, f in foes.items() if k != target] + [np.full(n, 99.0)])
        away = (np.nan_to_num(others, nan=99).min(0) < off) & (off > 1.5)
        stop = np.isnan(off) | (away & np.append(away[1:], True))
        end = int(stop.argmax()) if stop.any() else n
    turn = np.hypot(*np.diff(view, axis=0).T) > 8
    if turn.any():
        end = min(end, int(turn.argmax()) + 1)
    if end < MIN_BULLETS:
        return None
    return end, view[:end], path[:end], None if target is None else [x[:end] for x in foes[target]]


def features(rec, recoil):
    """Every spray of a match with every number tried on it."""
    rows = []
    half = "check" if hashlib.sha256(("sprays/" + rec["name"]).encode()).digest()[0] & 1 == 0 else "find"
    for s in rec["sprays"]:
        got = follow(s, recoil)
        if not got:
            continue
        n, view, path, target = got
        punch = path - view
        step = np.diff(path, axis=0)
        up = -step[:, 0]
        off = path - path[0]
        q = dict(match=rec["name"], half=half, code=s["code"], rating=rec["ranks"].get(s["code"], np.nan), gun=s["gun"], tick=s["tick"], bullets=n, steps=n - 1,
                 seen=target is not None)
        # Shipped: what the hand left of the recoil from bullet to bullet, up and down.
        q |= {"SLIP: up per bullet": np.maximum(up, 0).mean(), "UNEVEN: up or down per bullet": np.abs(up).mean(), "CLIMB: up less down": up.mean()}
        q |= {"down per bullet": np.maximum(-up, 0).mean(), "share of bullets that rise": (up > 0).mean(), "sideways per bullet": np.abs(step[:, 1]).mean(),
              "any way per bullet": np.hypot(*step.T).mean(), "up/down per degree of recoil": np.abs(up).sum() / -np.diff(punch[:, 0]).sum(),
              "vertical, from 1st bullet": np.abs(off[1:, 0]).mean(), "vertical, signed": off[1:, 0].mean(), "sideways, from 1st bullet": np.abs(off[1:, 1]).mean(),
              "vertical scatter": path[:, 0].std(), "sideways scatter": path[:, 1].std(), "sideways drift": abs(np.polyfit(range(n), path[:, 1], 1)[0]),
              "scatter around vertical drift": (path[:, 0] - np.polyval(np.polyfit(range(n), path[:, 0], 1), range(n))).std(),
              "jitter up/down": np.abs(np.diff(step[:, 0])).mean(), "jitter sideways": np.abs(np.diff(step[:, 1])).mean()}
        pull = (view[1:, 0] - view[0, 0]) @ -punch[1:, 0] / (punch[1:, 0] @ punch[1:, 0])
        q |= {"pull, share of recoil": pull, "pull, off from right": abs(pull - 1)}
        # Between the bullets, from the view at every frame and the mouse of every tick.
        frames = s["looks"][s["looks"][:, 0] <= (n - 1) * CYCLE[s["gun"]]]
        when, down = frames[:, 0] * 15.625, frames[:, 1] - view[0, 0]
        moved = np.diff(frames[:, 1])
        moved = moved[moved != 0]
        mouse = s["mouse"][: s["ticks"][n - 1] + 1]
        first = lambda hit: when[hit.argmax()] if hit.any() else np.nan
        late = (view[1:, 0] - view[0, 0]) - np.interp(np.arange(1, n) * CYCLE[s["gun"]] - 6.4, np.arange(n) * CYCLE[s["gun"]], -punch[:, 0])
        q |= {"pull starts, ms (0.1 deg)": first(down > 0.1), "pull starts, ms (0.3 deg)": first(down > 0.3), "pull starts, ms (1 deg)": first(down > 1),
              "ticks without mouse": (np.abs(mouse[1:]).sum(1) == 0).mean(), "pull reverses": (moved[1:] * moved[:-1] < 0).mean() if len(moved) > 1 else np.nan,
              "off a pull 100 ms late": np.abs(late).mean(), "way up and down, less the straight one": np.abs(moved).sum() - abs(moved.sum())}
        if target:
            miss, side, high, foe = target
            unit = np.radians(foe[:, 3])
            on = (np.abs(side) * unit < 12) & (high * unit > -10) & (high * unit < 30)
            mine = np.stack([path[:, 0] - (foe[:, 0] + foe[:, 1]) / 2, side], 1)
            q |= {"distance": foe[:, 3].mean(), "enemy: miss, deg": miss[1:].mean(), "enemy: miss sideways, deg": np.abs(side[1:]).mean(), "enemy: miss up/down, deg": np.abs(high[1:]).mean(),
                  "enemy: miss, units": (miss * unit)[1:].mean(), "enemy: scatter": np.sqrt(mine.var(0).sum()), "enemy: per bullet": np.hypot(*np.diff(mine, axis=0).T).mean(),
                  "enemy: up per bullet": np.maximum(-np.diff(mine[:, 0]), 0).mean(), "enemy: bullets on body": on[1:].mean(),
                  "enemy: bullet it leaves the body": np.append(~on[1:], True).argmax() + 1.0 if on[0] else np.nan}
        rows.append(q)
    return rows


def recoils(recs):
    """The median punch at every whole recoil index, per gun: the same to the hundredth in held fire."""
    seen = collections.defaultdict(list)
    for r in recs:
        for gun, index, pitch, yaw in r["punches"]:
            if gun in CYCLE and abs(index - round(index)) < 0.12:
                seen[gun, round(index)].append((pitch, yaw))
    out = {}
    for gun in CYCLE:
        known = [i for i in range(MAX_BULLETS) if (gun, i) in seen]
        middle = np.array([np.median(seen[gun, i], axis=0) for i in known])
        out[gun] = np.stack([np.interp(range(MAX_BULLETS), known, middle[:, k]) for k in (0, 1)], 1).round(2)
    return out, seen


def level(d, name):
    """The number with what the gun, the spray's length and the distance explain taken out."""
    x = [(d.gun == g).astype(float) for g in CYCLE] + [np.log(d.bullets), d.seen.astype(float), np.log(d.distance / 750).fillna(0)]
    x = np.stack(x, 1)
    w = np.sqrt(d.steps.values)
    y = d[name].astype(float)
    return y - x @ np.linalg.lstsq(x * w[:, None], y * w, rcond=None)[0] + np.average(y, weights=d.steps)


def table(d, names, level=level, seed=1):
    rng = np.random.default_rng(seed)
    out = []
    for name in names:
        s = d[d[name].notna()].copy()
        if s[name].nunique() > 30:
            s[name] = s[name].clip(*s[name].quantile([0.01, 0.99]))
        s["y"], s["w"] = level(s, name), s.steps
        # Steady: random halves of a player's sprays in a match, then 10 matches' worth of an average player's by Spearman-Brown.
        games = [(g.y.values, g.w.values) for _, g in s.groupby(["match", "code"])]
        full = [g for g in games if len(g[0]) >= 8]
        rs = []
        for _ in range(30):
            a, b = [], []
            for y, w in full:
                i = rng.permutation(len(y))
                for part, half in ((a, i[: len(i) // 2]), (b, i[len(i) // 2:])):
                    part.append(np.average(y[half], weights=w[half]))
            rs.append(np.corrcoef(a, b)[0, 1])
        r = np.mean(rs)
        k = 10 * np.mean([len(g[0]) for g in games]) / np.mean([len(g[0]) / 2 for g in full])
        # The same player in two matches: other days, other enemies.
        z = s.assign(wy=s.w * s.y).groupby(["code", "match"]).agg(wy=("wy", "sum"), w=("w", "sum"), n=("y", "size"), rating=("rating", "first")).reset_index()
        z["y"] = z.wy / z.w
        again = z[z.n >= 4].sort_values("match").groupby("code").y.agg(["first", "last", "size"])
        again = again[again["size"] > 1]
        # Per 5,000 points: a line through the player-matches, whole matches resampled.
        z = z[z.rating > 0]
        x, v = z.rating / 5000, z.n / (z.n + 8)
        m = pd.DataFrame(dict(match=z.match, a=v, b=v * x, c=v * z.y, d=v * x * x, e=v * x * z.y)).groupby("match").sum().values
        line = lambda t: (t[..., 0] * t[..., 4] - t[..., 1] * t[..., 2]) / (t[..., 0] * t[..., 3] - t[..., 1] ** 2)
        lots = line(m[rng.integers(0, len(m), (1000, len(m)))].sum(1))
        out.append((name, len(s), len(games), np.average(s[name], weights=s.w), len(full), r, k * r / (1 + (k - 1) * r), len(again),
                    again["first"].corr(again["last"]) if len(again) > 5 else np.nan, line(m.sum(0)), *np.percentile(lots, [2.5, 97.5]), line(m.sum(0)) / lots.std()))
    return pd.DataFrame(out, columns="number sprays players mean halves r_half r_10 repeats r_repeat slope low high z".split())


if __name__ == "__main__":
    what = sys.argv[1] if len(sys.argv) > 1 else "all"
    if what == "extract":
        os.makedirs(CACHE, exist_ok=True)
        with ProcessPoolExecutor(2) as pool:
            for r in pool.map(extract, sorted(glob.glob(f"{NPZ}/*.npz"))):
                print(*r, flush=True)
        sys.exit()
    recs = [pickle.load(open(f, "rb")) for f in sorted(glob.glob(f"{CACHE}/*.pkl"))]
    recoil, seen = recoils(recs)
    if what == "recoil":
        for gun in CYCLE:
            print(f'"{gun}" =>', "[" + ", ".join(f"[{p:.2f}, {y:.2f}]" for p, y in recoil[gun]) + "],", "// hits:", [len(seen[gun, i]) for i in range(MAX_BULLETS)])
    elif what == "match":
        r = next(r for r in recs if r["name"] == sys.argv[2])
        for s in sorted(r["sprays"], key=lambda s: (s["tick"], s["gun"])):
            if got := follow(s, recoil):
                up = -np.diff(got[2][:, 0])
                print(s["tick"], s["gun"], got[0], f"{np.maximum(up, 0).sum():.3f} {np.maximum(-up, 0).sum():.3f}")
    else:
        d = pd.DataFrame([q for r in recs for q in features(r, recoil)])
        d = d if what == "all" else d[d.half == what]
        names = [c for c in d if c not in ("match", "half", "code", "rating", "gun", "tick", "bullets", "steps", "seen", "distance")]
        print(f"{d.match.nunique()} matches, {d.code.nunique()} players, {len(d)} sprays")
        print(table(d, names).round(3).to_string(index=False))
