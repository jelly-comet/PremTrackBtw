"""Turns one CS2 demo into the format in FORMAT.md.

    python cs2.py DEMO OUT.npz [--event E] [--series S] [--level pro|ranked] [--source NAME] [--sealed]

DEMO is a .dem or .dem.bz2, or an https link to one. --source is its path in the collection it
came from; the seal is checked on it, on the event and on the file name before the demo is opened.
--sealed is only for the thread that holds the sealed matches.
"""
import argparse, os, re, shutil, subprocess, sys, tempfile
import numpy as np
import polars as pl
from awpy import Demo
from demoparser2 import DemoParser
from common import EVERY, P, P_COLS, REASON, hash_id, refuse_sealed, save

RIFLE = {"ak47", "m4a1", "m4a1_silencer", "galilar", "famas", "aug", "sg556"}
SNIPER = {"awp", "g3sg1", "scar20"}
CLOSE = {"mac10", "mp9", "mp7", "mp5sd", "ump45", "p90", "bizon", "nova", "xm1014", "sawedoff", "mag7", "m249", "negev"}
PISTOL = {"glock", "usp_silencer", "hkp2000", "p250", "tec9", "fiveseven", "cz75a", "elite", "deagle", "revolver"}
NADE = {"smokegrenade", "flashbang", "hegrenade", "molotov", "incendiary", "incgrenade", "decoy"}
PRIMARY = {**{w: 1 for w in CLOSE}, **{w: 2 for w in RIFLE}, "ssg08": 3, **{w: 4 for w in SNIPER}}
ACTIVE = {**{w: 1 for w in NADE}, **{w: 2 for w in PISTOL}, **{w: 3 for w in PRIMARY}}
WHY = {1: "bomb", 7: "defuse", 8: "ct_kill", 9: "t_kill", 12: "time"}
T, CT = "terrorist", "counter-terrorist"


class NoRounds(Exception):
    """The demo was read, but holds nothing to use: another game mode, or a match cut short."""


def spotted(demo, ticks):
    """Who the game marks as spotted by whom at those ticks, and the mean Premier rating before the match."""
    q = DemoParser(demo).parse_ticks(["rank", "comp_rank_type", "approximate_spotted_by", "X", "Y", "health"], ticks=ticks)
    seen = {(int(t), int(s)): {int(x) for x in by} for t, s, by in zip(q["tick"], q["steamid"], q["approximate_spotted_by"]) if len(by)}
    rk = q[(q["comp_rank_type"] == 11) & (q["rank"] > 0)].groupby("steamid")["rank"].first()
    other = pl.DataFrame({"tick": q["tick"].to_numpy().astype(np.int32), "steamid": q["steamid"].to_numpy().astype(np.uint64), "ox": q["X"].to_numpy(dtype=np.float64),
                          "oy": q["Y"].to_numpy(dtype=np.float64), "ohp": q["health"].to_numpy(dtype=np.float64)})
    return seen, int(rk.mean()) if len(rk) >= 5 else None, other


def agree(S, other):
    """awpy loses track of players in some 2024 recordings, so a second reader has to see the same living players."""
    j = other.filter((pl.col("ohp") > 0) & (pl.col("steamid") > 0) & pl.col("ox").is_not_nan())       # a player who left keeps a health but no place
    j = j.join(S.select("tick", "steamid", "x", "y", "health"), on=["tick", "steamid"], how="left")
    bad = j.select((pl.col("x").is_null() | (pl.col("health") != pl.col("ohp")) | ((pl.col("x") - pl.col("ox")).abs() > 40) | ((pl.col("y") - pl.col("oy")).abs() > 40)).fill_null(True).mean()).item()
    if bad > .005:
        raise NoRounds(f"misread: two demo readers disagree on {bad:.1%} of the living players")


def convert(demo, out, source, event="", series="", level="pro", match=""):
    d = Demo(demo)
    d.load("rounds", "kills", "bomb", "smokes", "fires", "blinds", "players")
    return build(d, lambda ticks: spotted(demo, ticks), out, source, event, series, level, match)


def build(d, spotted, out, source, event="", series="", level="pro", match="", date=""):
    """d: an awpy Demo, or anything with the same tables."""
    rate = 64
    if d.header["map_name"].startswith("cs_") or not len(d.bomb):
        raise NoRounds(f"no bomb in this match ({d.header['map_name']})")
    rounds = [r for r in d.rounds.to_dicts() if r["winner"] in (2, 3) and r["freeze_end_tick"] and not r["is_knife_round"]
              and r["end_tick"] > r["freeze_end_tick"] and r["reason"] in WHY]      # not one given up by surrender
    for r in rounds:                          # a recording can begin after its first round did
        r["start_tick"] = r["start_tick"] if r["start_tick"] is not None else r["freeze_end_tick"]
    if not rounds:
        raise NoRounds("the demo holds no finished round")
    step = int(EVERY * rate)
    ticks = [np.arange(r["freeze_end_tick"], r["end_tick"], step) for r in rounds]
    every = np.concatenate(ticks)
    S = d.snapshots(ticks=every.tolist())
    seen, rating, other = spotted(every.tolist())
    if other is not None:
        agree(S, other)
    if S.group_by("tick", "side").len()["len"].max() > 5:      # coaches can stand on a side as a sixth player; they never hold a weapon
        S = S.filter(pl.col("active_weapon").is_not_null().any().over("steamid"))
    S = S.sort("tick", "steamid")
    S = S.with_columns(primary=pl.col("primary_weapon").replace_strict(PRIMARY, default=0, return_dtype=pl.Int32),
                       active=pl.col("active_weapon").replace_strict(ACTIVE, default=0, return_dtype=pl.Int32))
    num = {"hp": "health", "armor": "armor", "helmet": "has_helmet", "kit": "has_defuser", "eq": "equipment_value", "x": "x", "y": "y", "z": "z",
           "yaw": "yaw", "pitch": "pitch", "vx": "velocity_x", "vy": "velocity_y", "primary": "primary", "active": "active", "smoke": "smoke_grenades",
           "flash": "flashbangs", "he": "he_grenades", "fire": "fire_grenades", "bomb": "has_bomb", "scoped": "is_scoped", "defusing": "is_defusing", "duck": "is_crouched"}
    X = np.zeros((len(S), len(P_COLS)), np.float32)
    for k, v in num.items():
        X[:, P[k]] = S[v].cast(pl.Float32).fill_null(0).to_numpy()
    X[X[:, P["hp"]] <= 0] = 0
    ST, SID, SIDE = S["tick"].to_numpy(), S["steamid"].to_numpy(), S["side"].to_list()
    order, team_of, names, teams = {}, {r["steamid"]: r["team_clan_name"] or "" for r in d.players.to_dicts()}, [], []
    ranked = level == "ranked"
    bomb_ev = d.bomb.sort("tick").to_dicts()
    blinds = d.blinds.to_dicts()
    kills = d.kills.to_dicts()
    F = {k: [] for k in ("round", "tick", "sec", "plant", "bomb", "bomb_state", "spot")}
    PL, R, SM, FI, K = [], [], [], [], []
    # A match recorded in parts starts mid-way: richer than any first round. Its score is unknown.
    k = ST == ticks[0][0]
    part = any(X[k & (np.array(SIDE) == side), P["eq"]].sum() > 8000 for side in (T, CT))
    score = {}
    for r, tk in zip(rounds, ticks):
        lo, hi = np.searchsorted(ST, [r["freeze_end_tick"], r["end_tick"]])
        tk = tk[np.isin(tk, ST[lo:hi])]      # recordings can skip ticks: those moments are left out, not filled with the dead
        if not len(tk):
            continue
        first = np.flatnonzero(ST[lo:hi] == tk[0]) + lo
        t = [SID[i] for i in first if SIDE[i] == T]
        ct = [SID[i] for i in first if SIDE[i] == CT]
        win_t = r["winner"] == 2
        # Score follows the five players, since sides swap. A side is known by most of its players.
        def key(side):
            best = max(score, key=lambda s: len(s & set(side)), default=None)
            return best if best and len(best & set(side)) * 2 > len(side) else None
        kt, kc = key(t) or frozenset(t), key(ct) or frozenset(ct)
        st, sc = score.get(kt, 0), score.get(kc, 0)
        score[kt], score[kc] = st + win_t, sc + (not win_t)
        if len(t) != 5 or len(ct) != 5 or len(set(t + ct)) < 10:
            continue
        roster = t + ct
        at = {s: i for i, s in enumerate(roster)}
        for s in roster:
            if s not in order:
                order[s] = len(order)
                names.append(f"p{len(names)}" if ranked else hash_id(s))
        tm = []
        for side in (t, ct):
            n = "" if ranked else max((team_of.get(s, "") for s in side), key=[team_of.get(s, "") for s in side].count)
            if n not in teams:
                teams.append(n)
            tm.append(teams.index(n))
        plant = next((b for b in bomb_ev if b["event"] == "finish_plant" and r["freeze_end_tick"] <= b["tick"] <= r["end_tick"]), None)
        ri, n = len(R), len(tk)
        A = np.zeros((n, 10, len(P_COLS)), np.float32)
        fi = np.searchsorted(tk, ST[lo:hi])
        for i in range(lo, hi):
            j = at.get(SID[i])
            if j is not None:
                A[fi[i - lo], j] = X[i]
        for b in blinds:
            j = at.get(b["victim_steamid"])
            if j is not None and b["tick"] < r["end_tick"] and b["tick"] + b["duration"] * rate > tk[0]:
                A[(tk >= b["tick"]) & (tk < b["tick"] + b["duration"] * rate) & (A[:, j, 0] > 0), j, P["blind"]] = 1
        # Bomb: with its carrier, on the floor where it was last dropped, or planted.
        pos, state, planter = np.zeros((n, 3), np.float32), np.zeros(n, np.int8), {}
        ev = [b for b in bomb_ev if r["start_tick"] <= b["tick"] <= r["end_tick"]]
        for f, now in enumerate(tk):
            c = np.flatnonzero(A[f, :, P["bomb"]] > 0)
            if plant and now >= plant["tick"]:
                pos[f], state[f] = (plant["x"], plant["y"], plant["z"]), 2
            elif len(c):
                pos[f] = A[f, c[0], P["x"]:P["z"] + 1]
            else:
                state[f] = 1
                last = next((b for b in reversed(ev) if b["tick"] <= now and b["event"] == "drop"), None)
                pos[f] = (last["x"], last["y"], last["z"]) if last else pos[f - 1] if f else (0, 0, 0)
        begin = None
        for b in ev:
            if b["event"] == "start_plant":
                begin = b
            elif begin and (b["event"] in ("finish_plant", "drop") or b["event"].startswith("abort")):
                planter[(begin["tick"], b["tick"])] = begin["steamid"]
                begin = None
        for (a, b), who in planter.items():
            if who in at and b - a <= 3.4 * rate:
                A[(tk >= a) & (tk < b), at[who], P["planting"]] = 1
        spot = np.zeros((n, 5, 5), np.uint8)
        for f, now in enumerate(tk):
            for j, sid in enumerate(roster):
                for by in seen.get((int(now), int(sid)), ()) if A[f, j, 0] > 0 else ():
                    i = at.get(by)
                    if i is not None and A[f, i, 0] > 0 and (i < 5) != (j < 5):
                        spot[f, min(i, j), max(i, j) - 5] |= 1 if j < 5 else 2
        base = len(F["tick"])
        F["round"] += [ri] * n; F["tick"] += tk.tolist(); F["sec"] += ((tk - r["freeze_end_tick"]) / rate).tolist()
        F["plant"] += [(x - plant["tick"]) / rate if plant and x >= plant["tick"] else -1 for x in tk]
        F["bomb"].append(pos); F["bomb_state"] += state.tolist(); F["spot"].append(spot)
        PL.append(A)
        for s in d.smokes.to_dicts():
            if s["start_tick"] < r["end_tick"] and (s["end_tick"] or 1e9) > tk[0] and s["start_tick"] >= r["start_tick"]:
                SM.append((ri, s["start_tick"], min(s["end_tick"] or 1e9, r["end_tick"]), s["x"], s["y"], s["z"]))
        for s in d.fires.to_dicts():
            if r["start_tick"] <= s["start_tick"] < r["end_tick"]:
                for f in np.flatnonzero((tk >= s["start_tick"]) & (tk < (s["end_tick"] or s["start_tick"] + 7 * rate))):
                    FI.append((base + f, s["x"], s["y"], s["z"]))
        for k in kills:
            if tk[0] <= k["tick"] <= r["end_tick"] and k["victim_steamid"] in at:
                K.append((ri, k["tick"], at.get(k["attacker_steamid"], -1), at[k["victim_steamid"]], k["headshot"], (k["penetrated"] or 0) > 0, k["thrusmoke"],
                          *((k[f"{w}_{c}"] if k[f"{w}_{c}"] is not None else 0) for w in ("attacker", "victim") for c in "xyz")))
        eq = A[0, :, P["eq"]]
        R.append(dict(num=r["round_num"], t_win=win_t, t_score=-1 if part else st, ct_score=-1 if part else sc, t_eq=eq[:5].sum(), ct_eq=eq[5:].sum(),
                      reason=REASON.get(WHY.get(r["reason"]), 0), site=-1 if not plant or plant["bombsite"] not in ("A", "B") else "AB".index(plant["bombsite"]),
                      live_tick=r["freeze_end_tick"], plant_tick=plant["tick"] if plant else -1, end_tick=r["end_tick"], player=[order[s] for s in roster], team=tm,
                      bots=sum(s == 0 for s in roster)))
    if not R:
        sizes = {(sum(x == T for x in g), sum(x == CT for x in g)) for g in (
            [SIDE[i] for i in np.flatnonzero(ST == tk[0])] for tk in ticks)}
        raise NoRounds(f"{len(rounds)} rounds, none with five a side at the start; players (T, CT): {sorted(sizes)}")
    F["bomb"], F["spot"] = np.concatenate(F["bomb"]), np.concatenate(F["spot"])
    info = dict(game="cs2", source=source, match=match or re.sub(r"\.dem.*", "", os.path.basename(source)), series=series or match, event=event, level=level,
                map=d.header["map_name"], date=date, tick_rate=rate, spot=True, rating=rating, build=d.header["build_num"])
    save(out, info, R, F, np.concatenate(PL), SM, FI, K, names, teams)
    return len(R)


def fetch(src, tmp):
    """A local, unpacked copy of the demo."""
    f = src
    if src.startswith("http"):
        f = os.path.join(tmp, "in" + (".bz2" if src.endswith(".bz2") else ""))
        subprocess.run(["curl", "-sfL", "--retry", "5", "-o", f, src], check=True)
    if f.endswith(".bz2"):
        g = os.path.join(tmp, "demo.dem")
        tool = shutil.which("lbzip2") or "bzip2"
        with open(g, "wb") as o:
            subprocess.run([tool, "-dc", f], stdout=o, check=True)
        if f != src:
            os.remove(f)
        f = g
    return f


if __name__ == "__main__":
    a = argparse.ArgumentParser()
    a.add_argument("demo"); a.add_argument("out")
    a.add_argument("--event", default=""); a.add_argument("--series", default=""); a.add_argument("--level", default="pro")
    a.add_argument("--source", default=""); a.add_argument("--sealed", action="store_true")
    a = a.parse_args()
    for p in {a.demo, a.source or a.demo}:
        refuse_sealed(p, a.sealed, event=a.event)
    with tempfile.TemporaryDirectory(dir=os.environ.get("WIN_TMP")) as tmp:
        try:
            n = convert(fetch(a.demo, tmp), a.out, a.source or a.demo, a.event, a.series, a.level)
        except NoRounds as e:
            sys.exit(f"SKIPPED {a.source or a.demo}: {e}")
    print(a.out, n, "rounds")
