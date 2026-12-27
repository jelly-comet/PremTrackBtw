"""Counter-strafing at sub-tick precision: which keys were let go and pressed before a first shot, and when.

    python keys.py extract      # first shots of every finished match into the cache (about 2 s a match)
    python keys.py              # timing check, then the shipped numbers on both halves of the matches
    python keys.py tried        # every definition tried, on the half used for choosing

Times are in ticks here (tick T runs from T to T+1, its recorded speed is the one at its end) and in ms in the
tables. 3 or 4% of the keys have a `when` a little below 0, pressed just before the tick. The recorded speeds show
that the game lets those work from the end of the tick on. Gaps between keys use the time as recorded, everything
about speed uses the time the key worked.
../../crates/analysis/src/hand/keys.rs does the same; `events` and `shipped` are the parts it mirrors.
"""
import glob
import hashlib
import math
import os
import sys
import time

import numpy as np
import pandas as pd

from pack import load

NPZ, CACHE = "/home/user/data/dev-npz", "/home/user/data/work-keys/events"
MS = 1000 / 64
FORWARD, BACK, LEFT, RIGHT = 3, 4, 9, 10
OPPOSITE = {FORWARD: BACK, BACK: FORWARD, LEFT: RIGHT, RIGHT: LEFT}
TURN = {FORWARD: 0, BACK: 180, LEFT: 90, RIGHT: -90}
SPEED = {gun: speed for speed, guns in {
    150: "negev", 195: "m249", 200: "awp", 210: "sg556 sawedoff", 215: "ak47 galilar g3sg1 scar20 xm1014", 220: "famas aug mp7 nova revolver",
    225: "m4a1 m4a1_silencer mag7", 230: "deagle ump45 p90 ssg08", 235: "mp5sd",
    240: "mp9 mac10 bizon glock hkp2000 usp_silencer p250 elite fiveseven tec9 cz75a"}.items() for gun in guns.split()}
RIFLES = "ak47 m4a1 m4a1_silencer galilar famas aug sg556".split()
BURST = 16    # ticks without a shot before a first one
BEFORE = 32   # a run counts if it ended this many ticks before the shot
AFTER = 16    # how long after the shot a stop is still looked for
PAIR = 12     # a release and the opposite press further apart aren't one counter-strafe


def move(v, dt, top, keys, yaw):
    """The game's walking: friction, then acceleration towards the held keys. dt in ticks."""
    x, y = v
    speed = math.hypot(x, y)
    if speed > 0:
        left = max(0.0, speed - max(speed, 80) * 5.2 * dt / 64) / speed
        x, y = x * left, y * left
    f, l = (FORWARD in keys) - (BACK in keys), (LEFT in keys) - (RIGHT in keys)
    if f or l:
        a, n = math.radians(yaw), math.hypot(f, l)
        wx, wy = (f * math.cos(a) - l * math.sin(a)) / n, (f * math.sin(a) + l * math.cos(a)) / n
        gain = min(max(0.0, top - (x * wx + y * wy)), 5.5 * dt / 64 * top)
        x, y = x + gain * wx, y + gain * wy
    return x, y


def walk_tick(v, keys, changes, top, yaw, slow, until=1.0):
    """One tick of `move`, cut where keys change: the speed at `until`, and when it first fell to `slow`."""
    keys, at, fell = set(keys), 0.0, None
    for when, key, down in [*changes, (until, None, None)]:
        when = min(max(when, at), until)
        n = move(v, when - at, top, keys, yaw)
        a, b = math.hypot(*v), math.hypot(*n)
        if fell is None and a > slow >= b:
            fell = at + (when - at) * (a - slow) / (a - b)
        v, at = n, when
        if key:
            (keys.add if down else keys.discard)(key)
    return v, fell


def seats(m):
    """Every player's code with their commands and states by tick."""
    c, t, seated = m.c, m.t, m.info["seats"]
    end = int(max(c["tick"].max(), t["tick"].max())) + 2
    spans = {}
    for i, (tick, slot, code) in enumerate(seated):
        spans.setdefault(code, []).append((tick, next((s[0] for s in seated[i + 1:] if s[1] == slot), end), slot))
    for code, own in spans.items():
        rows = []
        for d in (c, t):
            at = np.full(end + 1, -1, "i4")
            for a, b, slot in own:
                i = np.flatnonzero((d["slot"] == slot) & (d["tick"] >= a) & (d["tick"] < b))
                at[d["tick"][i]] = i
            rows.append(at)
        if code:
            yield code, *rows


def events(m, check=True):
    """The first shots after a run, one row each."""
    c, t = m.c, m.t
    vx, vy = t["vx"].astype(float), t["vy"].astype(float)
    live = [(r[2], r[3]) for r in m.info["rounds"] if not r[4] and None not in r[2:4]]
    shots, out = {}, []
    for tick, code, gun, *_ in m.info["shots"]:
        gun = gun.removeprefix("weapon_").removesuffix("_off")
        if gun in SPEED:
            shots.setdefault(code, []).append((tick, gun))
    for code, ci, ti in seats(m):
        last = -10**6
        for T, gun in shots.get(code, []):
            alone, last = T - last >= BURST, T
            if not alone or not any(a <= T <= b for a, b in live):
                continue
            first = T - BEFORE - 1
            js, ks = ci[first:T + 1], ti[first:T + 1]
            if first < 1 or (js < 0).any() or (ks < 0).any() or t["scoped"][ti[T]]:
                continue
            steps = lambda U: m.steps[c["step_at"][ci[U]]:][:c["steps"][ci[U]]]
            pull = [s[0] for s in steps(T) if s[1] == 0 and s[2] == 1]
            if not pull:
                continue
            shot = T + max(float(pull[-1]), 0.0)
            top, slow = SPEED[gun], 0.34 * SPEED[gun]
            held, changes, stream = {}, {}, []
            for U in range(first, T + AFTER + 1):
                if ci[U] < 0:
                    break
                held[U] = {k for k in OPPOSITE if int(c["held"][ci[U]]) >> k & 1}
                own = [(U + float(s[0]), float(s[0]) if s[0] >= 0 else 1.0, int(s[1]), s[2] == 1) for s in steps(U) if int(s[1]) in OPPOSITE]
                changes[U] = sorted((s[1:] for s in own), key=lambda s: s[0])
                stream += [(at, U + when, key, down, U) for at, when, key, down in own if U > first]
            stream.sort(key=lambda s: s[1])
            start = lambda U: (vx[ti[U - 1]], vy[ti[U - 1]])
            run = lambda U, v, until=1.0: walk_tick(v, held[U - 1], changes[U], top, float(c["yaw"][ci[U]]), slow, until)

            # The last run along each key that ended before the shot; of those the fastest.
            best = None
            for key, other in OPPOSITE.items():
                near = [s for s in stream if shot - BEFORE <= s[1] <= shot]
                presses = [s for s in stream if s[2] == other and s[3] and s[1] <= shot]
                ends = []
                for r in (s for s in near if s[2] == key and not s[3]):
                    p = min(presses, key=lambda s: abs(s[1] - r[1]), default=None)
                    ends.append((r, p if p and abs(p[1] - r[1]) <= PAIR else None))
                if not ends and key in held[T]:
                    ends = [(None, p) for p in presses if p in near]
                for r, p in reversed(ends):
                    began = min(s[1] for s in (r, p) if s)
                    U = int(began)
                    a, v = math.radians(float(c["yaw"][ci[U]]) + TURN[key]), start(U)
                    along = v[0] * math.cos(a) + v[1] * math.sin(a)
                    if along >= top / 2:
                        if not best or along > best[0]:
                            best = (along, key, r, p, began)
                        break
            at_shot = math.hypot(*run(T, start(T), shot - T)[0])
            U0 = int(best[4]) if best else T
            if not best:
                peak = max(math.hypot(vx[k], vy[k]) for k in ks[:-1])
                if peak < top / 2 or at_shot <= slow:
                    continue
            # On foot at full pace from the run to the shot, with no command lost or sent twice.
            i, j = ti[U0 - 1:T + 1], ci[U0 - 1:T + 1]
            if not (t["on_ground"][i].all() and (t["duck"][i] == 0).all() and (t["speed_factor"][i] >= 1).all()) \
                    or (c["held"][j] >> 16 & 1).any() or (np.diff(c["number"][j]) != 1).any():
                continue
            row = dict(player=code, tick=T, gun=gun, shot=shot, speed=at_shot / top)
            out.append(row)
            if not best:
                continue
            _, key, r, p, began = best
            row.update(key=key, began=began, release=r[0] if r else np.nan, press=p[0] if p else np.nan)
            if p:
                row["unpress"] = next((s[0] for s in stream if s[2] == p[2] and not s[3] and s[1] > p[1]), np.nan)
            until = U0
            while until in held and until < T + AFTER and ti[until] >= 0:
                until += 1
            for U in range(U0, until):
                fell = run(U, start(U))[1]
                if fell is not None and U + fell >= began:
                    row["stop"] = U + fell
                    break
            if check:
                row.update(timing(U0, until, began, start, run, slow))
                U = next(s[4] for s in (r, p) if s and s[1] == began)
                if len(changes[U]) == 1 and ti[U - 1] >= 0:
                    row.update(lone_key(changes[U][0], held[U - 1], start(U), start(U + 1), top, float(c["yaw"][ci[U]])))
    return pd.DataFrame(out)


def timing(U0, until, began, start, run, slow):
    """The stop twice more, to check the one used against."""
    row, v = {}, start(U0)
    for U in range(U0, until):   # the stop from the keys and the speed before the first of them, no later speed
        v, fell = run(U, v)
        if fell is not None and U + fell >= began:
            row["predicted"] = U + fell
            break
    for U in range(U0, until):   # the stop on a line between the recorded speeds around it
        a, b = math.hypot(*start(U)), math.hypot(*start(U + 1))
        if a > slow >= b and U + 1 > began:
            row["recorded"] = U + (a - slow) / (a - b)
            break
    return row


def lone_key(change, before, v, end, top, yaw):
    """When the only key change of a tick must have worked for the tick to end at its recorded speed."""
    when, key, down = change
    after = before | {key} if down else before - {key}
    grid = np.linspace(0, 1, 257)
    misses = [math.dist(move(move(v, w, top, before, yaw), 1 - w, top, after, yaw), end) for w in grid]
    return dict(key_error=grid[int(np.argmin(misses))] - when, key_miss=min(misses), key_early=when == 1)


def trigger_errors(m):
    """The trigger's `when` against the frame the shot was fired at. That one is on the player's clock, so what's
    left is each shot against the three before and after it, with the spacing of the frames in it."""
    c, out = m.c, []
    for slot in np.unique(c["slot"]):
        seen = []
        for j in np.flatnonzero((c["slot"] == slot) & (c["attack"] >= 0) & (c["attack"] < c["moments"]) & (c["steps"] > 0)):
            s = m.steps[c["step_at"][j]:][:c["steps"][j]]
            pull = s[(s[:, 1] == 0) & (s[:, 2] == 1)]
            if len(pull) == 1:
                frame = m.moments[c["moment_at"][j] + c["attack"][j]]
                seen.append(float(c["client_tick"][j]) - float(c["tick"][j]) + float(frame[0]) + float(frame[1] - pull[0][0]))
        for i in range(3, len(seen) - 3):
            out.append(seen[i] - np.median(seen[i - 3:i] + seen[i + 1:i + 4]))
    return out


def extract():
    os.makedirs(CACHE, exist_ok=True)
    for path in sorted(glob.glob(NPZ + "/*.npz")):
        out = f"{CACHE}/{os.path.basename(path)[:-4]}.pkl"
        if os.path.exists(out) or time.time() - os.path.getmtime(path) < 60:
            continue
        m = load(path)
        e = events(m)
        ranks = m.info["ranks"]
        e["rating"] = [ranks[p]["before"] if p in ranks and ranks[p]["kind"] == 11 else 0 for p in e.player]
        e.attrs["trigger"] = trigger_errors(m)
        e.to_pickle(out)


def shipped(e):
    """The four numbers, as a value per event: 0/1 for a share, ms for a mean, nan where it doesn't apply."""
    wait, gap = (e.shot - e.stop) * MS, (e.press - e.release) * MS
    fast = e.speed > 0.34
    return {
        "fired too fast": fast.astype(float),
        "fired within 100 ms of stopping": ((wait >= 0) & (wait <= 100) & ~fast).astype(float),
        "wait after stopping, ms": wait.where(wait >= 0),
        "late counter key": (gap > 2).where(gap.notna()).astype(float),
    }


def tried(e):
    """The other definitions looked at while choosing."""
    gap, hold = (e.press - e.release) * MS, (e.unpress - e.press) * MS
    wait, brake, whole = (e.shot - e.stop) * MS, (e.stop - e.began) * MS, (e.shot - e.began) * MS
    ended, pair, fast = e.began.notna(), gap.notna(), e.speed > 0.34
    share = lambda x, where: x.where(where).astype(float)
    early = fast & ~(wait >= 0)
    d = {"gap": gap.clip(-100, 100), "size of gap": gap.abs().clip(0, 100), "same instant": share(gap == 0, pair)}
    d |= {f"gap within {x} ms": share(gap.abs() <= x, pair) for x in (5, 10, 15, 25)}
    d |= {"overlap over 2 ms": share(gap < -2, pair), "overlap over 20 ms": share(gap < -20, pair), "gap over 20 ms": share(gap > 20, pair)}
    d |= {"countered": share(pair, ended), "opposite key pressed": share(e.press.notna(), ended), "still running": (~ended).astype(float)}
    d |= {"too fast, run ended": share(fast, ended), "too fast, countered": share(fast, pair), "over 60% speed": (e.speed > 0.6).astype(float)}
    d |= {"speed": e.speed.clip(0, 1), "speed, run ended": e.speed.where(ended).clip(0, 1)}
    d |= {"before the stop": (early | ~ended).astype(float), "before the stop, countered": share(early, pair), "fast again, countered": share(fast & (wait >= 0), pair)}
    d |= {"signed wait": wait.clip(-100, 300), "distance to 20 ms wait": (wait - 20).abs().clip(0, 200)}
    d |= {"wait 0-60, countered": share((wait >= 0) & (wait <= 60), pair), "wait over 150, countered": share(wait > 150, pair)}
    d |= {"run's end to shot": whole.where(ended), "run's end to shot, countered": whole.where(pair), "slow at shot, countered": share((wait >= 0) & ~fast, pair)}
    d |= {"time to stop": brake.clip(0, 250), "time to stop, countered": brake.where(pair).clip(0, 200), "stop over 90 ms, countered": share(brake > 90, pair)}
    d |= {"counter key held": hold.where(pair).clip(0, 400), "held over 120 ms": share(hold > 120, pair & hold.notna())}
    d |= {"held past the stop": ((e.unpress - e.stop) * MS).where(pair).clip(-100, 200), "let go before the stop": share(e.unpress < e.stop, pair & e.stop.notna())}
    d |= {"sideways": share(e.key.isin([LEFT, RIGHT]), ended)}
    return d


def judge(e, x, rng, splits=20, draws=1000):
    """Steadiness and the slope with rating of one number, with every gun moved to the common mean."""
    d = e[["match", "player", "gun", "rating"]].assign(x=x).dropna(subset="x")
    d["x"] += d.x.mean() - d.groupby("gun").x.transform("mean")
    d["seat"] = d.groupby(["match", "player"]).ngroup()
    each = len(d) / d.seat.nunique()
    halves = []
    for _ in range(splits):
        s = d.iloc[rng.permutation(len(d))]
        a = s.assign(side=s.groupby("seat").cumcount() % 2).groupby(["seat", "side"]).x.agg(["mean", "size"]).unstack()
        a = a[a["size"].min(axis=1) >= 3]
        n = a["size"].sum(axis=1)
        v = np.cov(a["mean"][0], a["mean"][1], aweights=n)
        halves.append((v[0, 1] / math.sqrt(v[0, 0] * v[1, 1]), np.average(n, weights=n) / 2))
    r, n = np.mean(halves, axis=0)
    k = 10 * each / n
    own = d.groupby(["player", "match"]).x.agg(["mean", "size"]).reset_index()
    own = own[own["size"] >= 4]
    twice = own.merge(own, on="player")
    twice = twice[twice.match_x < twice.match_y]
    z = d[d.rating > 0]
    s = z.assign(o=1, rx=z.rating * z.x, rr=z.rating.astype(float) ** 2).groupby("match")[["o", "rating", "x", "rx", "rr"]].sum().to_numpy(float)
    slope = lambda v: 5000 * (v[3] - v[1] * v[2] / v[0]) / (v[4] - v[1] ** 2 / v[0])
    low, high = np.percentile([slope(s[rng.integers(len(s), size=len(s))].sum(axis=0)) for _ in range(draws)], [2.5, 97.5])
    return dict(events=len(d), seats=d.seat.nunique(), a_match=each, mean=d.x.mean(), half_match=r, ten_matches=k * r / (1 + (k - 1) * r),
                across=np.corrcoef(twice.mean_x, twice.mean_y)[0, 1] if len(twice) > 9 else np.nan, pairs=len(twice), slope=slope(s.sum(axis=0)), low=low, high=high)


def table(e, numbers):
    rng = np.random.default_rng(1)
    print(pd.DataFrame({n: judge(e, x, rng) for n, x in numbers.items()}).T.round(3).to_string())


def main():
    pd.set_option("display.width", 220)
    parts = {os.path.basename(p)[:-4]: pd.read_pickle(p) for p in sorted(glob.glob(CACHE + "/*.pkl"))}
    trigger = np.array([x for p in parts.values() for x in p.attrs["trigger"]]) * MS
    for p in parts.values():
        p.attrs = {}
    e = pd.concat([p.assign(match=n) for n, p in parts.items()], ignore_index=True)
    choosing = e.match.map(lambda n: hashlib.sha256(f"keys/{n}".encode()).digest()[0] & 1) == 0
    rifle = e.gun.isin(RIFLES)
    if sys.argv[1:] == ["tried"]:
        return table(e[choosing & rifle], tried(e[choosing & rifle]))
    print(f"{e.match.nunique()} matches, {e.player.nunique()} players, {len(e)} first shots after a run, {rifle.sum()} of them with rifles\n")
    print("Timing, ms: how far off")
    for name, x in {
        "a key's time, from the recorded speeds": e.key_error * MS,
        "the stop predicted from the keys, against recorded speeds": (e.predicted - e.recorded) * MS,
        "the stop used, against recorded speeds": (e.stop - e.recorded) * MS,
        "the trigger, against the frame of the shot": pd.Series(trigger)}.items():
        x = x.dropna()
        q = " ".join(f"{v:7.2f}" for v in np.percentile(x, [2.5, 25, 50, 75, 97.5]))
        print(f"  {name:58} n={len(x):6}  2.5/25/50/75/97.5%: {q}   within 4 ms: {(x.abs() <= 4).mean():.1%}")
    print("\nSpread of the moves, ms (10/25/50/75/90%), rifles")
    r = e[rifle]
    for name, x in {"release to opposite press": r.press - r.release, "opposite key held": r.unpress - r.press, "run's end to stop": r.stop - r.began,
                    "stop to shot": r.shot - r.stop}.items():
        print(f"  {name:28}", np.percentile(x.dropna() * MS, [10, 25, 50, 75, 90]).round(1))
    g = r[r.press.notna() & r.release.notna()]
    same = g.assign(same=g.press == g.release).groupby(["match", "player"]).same.agg(["mean", "size"])
    print(f"  same instant: {(g.press == g.release).mean():.1%} of counter-strafes; seats with 8 or more where most are: {(same['mean'][same['size'] >= 8] > .5).mean():.1%}")
    for name, pick in {"rifles, the half for choosing": choosing & rifle, "rifles, the half for confirming": ~choosing & rifle, "every gun, the half for confirming": ~choosing}.items():
        print(f"\n{name}: {e[pick].match.nunique()} matches, {e[pick].player.nunique()} players")
        table(e[pick], shipped(e[pick]))


if __name__ == "__main__":
    extract() if sys.argv[1:] == ["extract"] else main()
