"""From mouse counts to view turn: each player's sensitivity, and whether their mouse explains their view.

    python turn.py [--matches 10] [--skip 0] [--scoped] [--out players.json]

What the commands hold, found by this script and checked by it:
- The view turns in whole mouse counts, each `sensitivity * m_yaw` degrees (pitch: `m_pitch`; both are 0.022 unless
  changed). A turn divided by that step is the count, so the step is found as the turns' largest common divisor.
- `dx/dy` is not the tick's mouse movement. It is the counts of the command's last frame alone, already times the
  sensitivity, and cut to a whole number. Frames before the last one leave no counts, only the views in `moments`.
- That last frame can be seen when the next command's first moment is the view just before it: it then lies on the
  way from this command's last moment to its end. `moments` skips some frames, so elsewhere its start is unknown.
"""
import argparse, collections, glob, json, os, time
from concurrent.futures import ProcessPoolExecutor

import numpy as np

from pack import load

DEV = "/home/user/data/dev-npz/*.npz"
UNIT = 0.022  # the game's default m_yaw and m_pitch: degrees per count at sensitivity 1
NEAR = 5e-4  # degrees off a whole number of counts: the f32 angles' own error, well under a step
KEYS = 3 << 7  # turn left, turn right
FOV = {9: (40, 10), 40: (40, 15), 38: (40, 15), 11: (40, 15), 8: (45,), 39: (45,)}  # by weapon and zoom level; 90 unscoped


def wrap(a):
    return (a + 180) % 360 - 180


def step(turns):
    """The step the turns are whole multiples of, in degrees, and how well it fits: 1 exactly, 0 as by chance."""
    a = np.abs(turns)
    a = a[a > 9e-4]
    if len(a) < 200:
        return np.nan, 0.0
    b = np.sort(a[:: -(-len(a) // 1000)])
    steps = np.exp(np.arange(np.log(0.0011), np.log(0.4), 0.0015))
    fit = np.zeros(len(steps))
    for j, q in enumerate(steps):
        x = b[: np.searchsorted(b, 20 * q)] / q
        if len(x) >= max(60, len(b) // 10):
            # A turn under half a step isn't a multiple of it.
            fit[j] = 1 - 4 * np.minimum(np.abs(x - np.maximum(np.round(x), 1)), 0.5).mean()
    # Half or a third of the step fits as well, and scopes or a changed setting add steps of their own that share a
    # smaller one. So it's the largest step that fits far better than chance.
    if fit.max() < 0.35:
        return np.nan, 0.0
    j = np.flatnonzero(fit >= 0.35)[-1]
    j = max(range(max(0, j - 14), j + 1), key=lambda k: fit[k])
    q = steps[j]
    # Longer turns pin it down further: first those near enough, then those on it, as another step's turns pull it off.
    on = [(m, 2 * NEAR) for m in (5, 10, 20, 50, 100, 200, 400, 400)]
    for most, off in [(m, 0.15 * q) for m in (5, 10, 20)] + on:
        x = a[a < most * q]
        n = np.round(x / q)
        ok = (n > 0) & (np.abs(x - n * q) < min(off, 0.15 * q))
        if not ok.any():
            return np.nan, 0.0
        q = (n[ok] * x[ok]).sum() / (n[ok] ** 2).sum()
    return q, fit[j]


def steps(turn, tilt):
    """The steps sideways and up or down that go together: a sensitivity changed during the match has two of each."""
    yaw = step(turn)[0]
    if not yaw > 0:
        return np.nan, np.nan
    return yaw, step(tilt[(turn != 0) & on_step(turn, yaw)])[0]


def on_step(turns, q):
    return np.abs(turns / q - np.round(turns / q)) * q < NEAR


def seated(info, c):
    who = np.full(len(c["slot"]), "", "U16")
    for s in np.unique(c["slot"]):
        i, seats = c["slot"] == s, [x for x in info["seats"] if x[1] == s]
        if seats:
            at = np.searchsorted([x[0] for x in seats], c["tick"][i], "right") - 1
            who[i] = np.array([x[2] or "" for x in seats])[np.maximum(at, 0)]
    return who


def state(m):
    """Zoom level (-1: dead), scoped and weapon by slot and tick."""
    c, t = m.c, m.t
    size = (64, max(t["tick"].max(), c["tick"].max()) + 2)
    zoom, scoped, weapon = np.full(size, -1, "i1"), np.zeros(size, bool), np.zeros(size, "i2")
    at = t["slot"], t["tick"]
    zoom[at], scoped[at], weapon[at] = np.maximum(t["zoom"], 0), t["scoped"], t["weapon"]
    return zoom, scoped, weapon


def players(path, with_scopes):
    m = load(path)
    c, M = m.c, m.moments
    zoom, scoped, weapon = state(m)
    who = seated(m.info, c)
    out = []
    for s in np.unique(c["slot"]):
        for code in np.unique(who[c["slot"] == s]):
            i = np.flatnonzero((c["slot"] == s) & (who == code))
            if code and len(i) >= 3000:
                out.append(player({k: v[i] for k, v in c.items()}, M, zoom[s], scoped[s], weapon[s], with_scopes) | {"code": str(code), "match": path})
    return out


def player(c, M, zoom, scoped, weapon, with_scopes):
    change = lambda k: np.diff(c[k], prepend=c[k][0])
    yaw, pitch, dx, dy = -c["yaw"].astype(float), c["pitch"].astype(float), c["dx"], c["dy"]  # right and down: positive, as the counts are
    turn, tilt = wrap(np.diff(yaw, prepend=yaw[0])), np.diff(pitch, prepend=pitch[0])
    # Commands in a row, and nothing but the player turned the view.
    row = (change("number") == 1) & (change("server_turns") == 0) & (change("pawn") == 0)
    z = zoom[c["tick"]]
    calm = lambda x: ~np.convolve(x, np.ones(5), "same").astype(bool)  # nor right before or after
    plain = row & calm(z != 0)
    key = c["held"] & KEYS != 0
    keyed = ~calm(key)
    moved = plain & ((turn != 0) | (tilt != 0))
    hand = moved & ~keyed
    r = {"commands": len(row), "moved": int(moved.sum()), "keyed": float((moved & key).sum() / max(1, moved.sum()))}
    half = np.arange(len(row)) < len(row) // 2
    qy, qp = steps(turn[hand], tilt[hand])
    r |= {"yaw": qy / UNIT, "pitch": qp / UNIT}
    if not (qy > 0 and qp > 0):
        return r | {"grid": 0.0}
    # Turns on the step, and on others: a sensitivity changed during the match.
    on = on_step(turn, qy) & on_step(tilt, qp)
    r["grid1"], r["others"] = float(on[hand].mean()), []
    while len(r["others"]) < 4 and (~on & hand).sum() > 0.02 * hand.sum():
        a, b = steps(turn[hand & ~on], tilt[hand & ~on])
        if not (a > 0 and b > 0):
            break
        on |= on_step(turn, a) & on_step(tilt, b)
        r["others"].append(b / UNIT)
    r["grid"] = float(on[hand].mean())
    first = steps(turn[hand & half], tilt[hand & half])
    r["half"] = [q / UNIT for q in first]
    later = hand & ~half & (turn != 0)
    r["half_grid"] = float(on_step(turn[later], first[0]).mean()) if first[0] > 0 and later.any() else None
    r["chance"] = min(1.0, 2 * NEAR / qy)

    # The last frame of the commands where it can be seen, from the views alone.
    k = np.flatnonzero((plain & ~keyed)[1:-1] & row[2:] & (c["moments"][1:-1] > 0) & (c["moments"][2:] > 0)) + 1
    last, first_next = c["moment_at"][k] + c["moments"][k] - 1, c["moment_at"][k + 1]
    view = lambda at: np.stack([-M[at, 5].astype(float), M[at, 4].astype(float)], 1)
    a, b, e = view(last), view(first_next), np.stack([yaw[k], pitch[k]], 1)
    frame, before = wrap(e - b), wrap(b - a)
    seen = (np.abs(frame).max(1) > 0.0015) & (np.abs(before).max(1) > 0.0015) & ((frame * before).sum(1) >= 0)
    r["seen"] = float(seen.sum() / max(1, (moved & ~keyed)[k].sum()))
    k, frame = k[seen], frame[seen]
    # Rebuild its turn from its counts, with the sensitivity fitted on the match's other half.
    other = [steps(turn[hand & h], tilt[hand & h]) for h in (half, ~half)]
    n, ok2, ok, exact = 0, 0, 0, 0
    for h, (sy, sp) in ((~half, other[0]), (half, other[1])):
        use = h[k] & (dx[k] != 0)
        if not (sy > 0 and sp > 0 and use.any()):
            continue
        # The sensitivity comes from the pitch: dx is before m_yaw, which some players change.
        sens, counted, real = sp / UNIT, np.abs(dx[k][use]), frame[use, 0] * np.sign(dx[k][use])
        # The counts that times the sensitivity cut to dx; below a sensitivity of 1 several do: their middle.
        low, high = np.ceil(counted / sens - 1e-3), np.ceil((counted + 1) / sens - 1e-3) - 1
        guess = np.maximum((low + np.maximum(low, high)) / 2, 1) * sy
        off = np.abs(guess - real)
        n += len(off)
        ok2 += int((off <= 0.02 * np.abs(real) + 0.001).sum())  # 0.001: the moments' own rounding
        ok += int((off <= np.maximum(0.02 * np.abs(real), UNIT * sy / sp) + 0.001).sum())
        exact += int((np.abs(np.abs(real) / (sy / sens) - counted - 0.5) < 0.6).sum())
    r |= {"frames": n, "within2": ok2, "within": ok, "cut": exact}
    # The crude way: a whole tick's turn as its dx times one number, fitted on the first half.
    use = hand & (dx != 0) & (turn != 0)
    if (use & half).sum() > 50 and (use & ~half).sum() > 50:
        ratio = np.median(turn[use & half] / dx[use & half])
        t = use & ~half
        r["crude"] = float((np.abs(dx[t] * ratio - turn[t]) <= 0.02 * np.abs(turn[t])).mean())
    # Do the counts go where the view goes, over windows of 16 commands? And is it the other axis they go with?
    big = lambda x: np.clip(x, -5, 5)
    sums = lambda x: np.add.reduceat(np.where(hand, x, 0), np.arange(0, len(x), 16)).astype(float)
    X, Y, U, V = sums(np.clip(dx, -200, 200)), sums(np.clip(dy, -200, 200)), sums(big(turn)), sums(big(tilt))
    cor = lambda p, q: float(np.corrcoef(p, q)[0, 1]) if p.std() > 0 and q.std() > 0 else 0.0
    r["along"], r["across"] = (cor(X, U) + cor(Y, V)) / 2, (abs(cor(X, V)) + abs(cor(Y, U))) / 2
    both = hand & (np.abs(turn) > 0.1) & (dx != 0)
    r["same_way"] = float((np.sign(dx[both]) == np.sign(turn[both])).mean()) if both.any() else 0.0
    big_turn = hand & (np.abs(turn) > 0.1)
    r["counted"] = float((dx[big_turn] != 0).mean()) if big_turn.any() else 0.0

    if with_scopes:
        w = weapon[c["tick"]]
        still = np.convolve(np.abs(np.diff(z.astype(int) * 1000 + w, prepend=0)) + ~scoped[c["tick"]], np.ones(33), "same") == 0
        r["scopes"] = []
        for gun, fovs in FOV.items():
            for level, fov in enumerate(fovs, 1):
                x = row & still & (z == level) & (w == gun)
                q, f = step(turn[x])
                if q > 0 and f > 0.9 and (turn[x] != 0).sum() >= 300:
                    r["scopes"].append([gun, level, q / qy, q / qy * 90 / fov, int(x.sum())])
    return r


def verdict(p):
    """The rule crates/analysis/src/hand/turn.rs has too."""
    if p["moved"] < 1000:
        return "too little"
    if p["keyed"] > 0.05:
        return "turn keys"
    if p["grid"] < 0.7 or p["counted"] < 0.1 or p["same_way"] < 0.95:
        return "unmatched"
    return "mouse"


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--matches", type=int, default=10)
    a.add_argument("--skip", type=int, default=0)
    a.add_argument("--scoped", action="store_true")
    a.add_argument("--out")
    a = a.parse_args()
    paths = sorted(p for p in glob.glob(DEV) if time.time() - os.path.getmtime(p) > 60)  # not one still being written
    paths = paths[a.skip : a.skip + a.matches]
    with ProcessPoolExecutor(2) as pool:
        rows = [p for ps in pool.map(players, paths, [a.scoped] * len(paths)) for p in ps]
    for p in rows:
        p["verdict"] = verdict(p)
    if a.out:
        json.dump(rows, open(a.out, "w"))
    report(rows, len(paths))


def report(rows, matches):
    good = [p for p in rows if p["verdict"] == "mouse"]
    q = lambda v: "median {:.3f}, 5% {:.3f}, worst {:.3f}".format(*np.quantile([x for x in v if x is not None], [0.5, 0.05, 0]))
    share = lambda k: sum(p.get(k, 0) for p in good) / max(1, sum(p.get("frames", 0) for p in good))
    print(f"{matches} matches, {len(rows)} seats, {len({p['code'] for p in rows})} players")
    print("verdicts, seats:", dict(collections.Counter(p["verdict"] for p in rows)))
    print("the rest is over the 'mouse' seats")
    print("turns that are whole counts of a step fitted on the first half, second half (sensitivity unchanged):", q([p["half_grid"] for p in good if not p["others"]]))
    print("  by chance:", "median {:.3f}".format(np.median([p["chance"] for p in good])))
    print(f"last frames rebuilt from dx, step from the other half: {sum(p['frames'] for p in good)} frames")
    print(f"  within 2%: {share('within2'):.3f}, within 2% or one unit of dx: {share('within'):.3f}, dx is the cut of the exact turn: {share('cut'):.3f}")
    print("  within 2% or a unit, by seat:", q([p["within"] / p["frames"] for p in good if p["frames"] >= 100]))
    print("  commands with a last frame that can be seen:", q([p["seen"] for p in good]))
    print("a whole tick as dx times one number, within 2%:", q([p.get("crude") for p in good]))
    by = collections.defaultdict(list)
    for p in good:
        by[p["code"]].append(p)
    again = [(x, y) for v in by.values() for x, y in zip(v, v[1:])]
    same = [abs(x["pitch"] - y["pitch"]) for x, y in again]
    kept = [d for d in same if d < 0.004]
    print(f"pairs of matches of one player: {len(again)}, same sensitivity in {len(kept)}, off by at most {max(kept, default=0):.5f}")
    print("sensitivity as pitch says, within 0.0005 of two decimals:", "{:.3f}".format(np.mean([abs(p["pitch"] - round(p["pitch"], 2)) < 5e-4 for p in good])))
    other = [round(float(p["yaw"] / p["pitch"] * UNIT), 4) for p in good if abs(p["yaw"] / p["pitch"] - 1) > 1e-3]
    print("m_yaw other than 0.022:", dict(collections.Counter(other)))
    print("more than one sensitivity in a match:", sum(bool(p["others"]) for p in good))
    said = [p for p in good if p["frames"] >= 30]
    unlike = [p for p in said if p["cut"] < 0.7 * p["frames"]]
    print(f"pitch / 0.022 isn't the sensitivity as dx has another scale: {len(unlike)} of {len(said)} seats")
    scopes = collections.defaultdict(list)
    for p in good:
        for gun, level, _, ratio, _ in p.get("scopes", []):
            scopes[gun, level].append(round(float(ratio), 2))
    for k, v in sorted(scopes.items()):
        print("  weapon, zoom", k, "step / (unscoped step * FOV / 90):", collections.Counter(v).most_common(6), "of", len(v))


if __name__ == "__main__":
    main()
