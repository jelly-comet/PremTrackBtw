"""How a player's sprays drift: research behind crates/analysis/src/hand/sprays.rs.

    python sprays.py extract      # sprays of the development matches, into the cache (minutes)
    python sprays.py              # the table, from the cache (about a minute)
"""
import glob, os, pickle, sys
from concurrent.futures import ProcessPoolExecutor

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from pack import load
from seal import is_sealed

NPZ, DEMOS, CACHE = "/home/user/data/dev-npz", "/home/user/data/dev", "/home/user/data/work-sprays"
# Rifles: the most ticks between two bullets of held fire.
GAP = {"ak47": 8, "m4a1": 7, "m4a1_silencer": 8, "galilar": 7, "famas": 7}
MIN_BULLETS = 5
# Ticks between where the server has an enemy and what the shooter sees: hits line up best at 7.
LAG = 7


def short(w):
    return w.removeprefix("weapon_").removesuffix("_off")


def wrap(a):
    return (a + 180) % 360 - 180


def punches(name, m):
    """Every bullet the game reported as a hit: gun, recoil index and punch. The shot it belongs to has the view it was fired at."""
    from demoparser2 import DemoParser
    d = DemoParser(f"{DEMOS}/{name}.dem").parse_event("bullet_damage")
    at = {}
    for tick, _, w, p, y in m.info["shots"]:
        if p is not None:
            at.setdefault(tick, []).append((short(w), p, y))
    out = []
    for r in d.itertuples():
        for w, p, y in at.get(r.tick, []):
            if abs(p + r.aim_punch_x - r.shoot_ang_x) + abs(wrap(y + r.aim_punch_y - r.shoot_ang_y)) < 0.05:
                out.append((w, r.recoil_index, r.aim_punch_x, r.aim_punch_y, r.tick))
                break
    return out


def extract(path):
    name = os.path.basename(path)[:-4]
    out = f"{CACHE}/v1/{name}.pkl"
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
    V = table([t["pitch"], t["yaw"], t["recoil"], np.hypot(t["vx"], t["vy"]), t["ducked"], t["on_ground"], t["scoped"], t["flash"], t["penalty"]])
    c = m.c
    M = np.zeros((slots, n, 2), "f4")
    ok = (c["tick"] >= 0) & (c["tick"] < n) & (c["slot"] < slots)
    np.add.at(M, (c["slot"][ok], c["tick"][ok]), np.stack([c["dx"][ok], c["dy"][ok]], 1))
    slot = {code: s for _, s, code in info["seats"] if code}
    live = [(r[2], r[3]) for r in info["rounds"] if not r[4]]
    hits = {}
    for tick, a, v, w, dmg, hg in info["damages"]:
        hits.setdefault((a, tick), []).append((slot.get(v, -1), dmg, hg))
    by = {}
    for s in info["shots"]:
        if s[1] in slot and s[3] is not None:
            by.setdefault(s[1], []).append(s)
    sprays = []
    for code, shots in by.items():
        s0 = slot[code]
        shots.sort(key=lambda s: s[0])
        i = 0
        while i < len(shots):
            gun = short(shots[i][2])
            j = i + 1
            while j < len(shots) and short(shots[j][2]) == gun and shots[j][0] - shots[j - 1][0] <= GAP.get(gun, 0):
                j += 1
            run, before = shots[i:j], shots[i - 1][0] if i else -9999
            i = j
            a, z = run[0][0], run[-1][0]
            if gun not in GAP or len(run) < 3 or z + 1 >= n or not any(f <= a and z <= e for f, e in live) or a < 20:
                continue
            ticks = np.array([s[0] for s in run])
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
            sprays.append(dict(code=code, gun=gun, tick=a, gap=a - before, ticks=ticks - a, view=np.array([s[3:5] for s in run]), index=V[s0, a - 1, 2],
                               path=V[s0, a - 4:z + 1, :2].copy(), mouse=M[s0, a - 4:z + 1].copy(), state=V[s0, ticks, 3:].copy(), foes=foes,
                               pos=eye.astype("f4"), hits=[(k, *h) for k, x in enumerate(ticks) for h in hits.get((code, int(x)), [])]))
    ranks = {k: (r["before"], r["wins"]) for k, r in info["ranks"].items() if r["kind"] == 11 and r["before"] > 0}
    rec = dict(name=name, map=info["map"], ranks=ranks, sprays=sprays, punches=punches(name, m), tickrate=info["tickrate"], players=list(by))
    with open(out + ".part", "wb") as f:
        pickle.dump(rec, f)
    os.rename(out + ".part", out)
    return name, len(sprays)


if __name__ == "__main__":
    os.makedirs(f"{CACHE}/v1", exist_ok=True)
    with ProcessPoolExecutor(2) as pool:
        for r in pool.map(extract, sorted(glob.glob(f"{NPZ}/*.npz"))):
            print(*r, flush=True)
