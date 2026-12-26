"""Turns one ESTA file (pro CS:GO) into the format in FORMAT.md.

    python esta.py RAW_DIR OUT_DIR PROCS [--sealed]      RAW_DIR holds <id>.json.xz files
"""
import glob, lzma, os, re, sys
from multiprocessing import Pool
import numpy as np
import orjson
from common import P, P_COLS, REASON, hash_id, refuse_sealed, save

WHY = {"TargetBombed": "bomb", "BombDefused": "defuse", "CTWin": "ct_kill", "TerroristsWin": "t_kill", "TargetSaved": "time"}
NADE = {"Smoke Grenade": "smoke", "Flashbang": "flash", "HE Grenade": "he", "Molotov": "fire", "Incendiary Grenade": "fire"}
SNIPER = {"AWP", "G3SG1", "SCAR-20"}
SMOKE_LIFE, NEVER = 18.0, 10 ** 9


def primary(w):
    if w["weaponName"] == "SSG 08":
        return 3
    if w["weaponName"] in SNIPER:
        return 4
    return {"Rifle": 2, "SMG": 1, "Heavy": 1}.get(w["weaponClass"], 0)


def row(q, a):
    if q["hp"] <= 0:
        return
    inv = q.get("inventory") or []
    a[:12] = (q["hp"], q["armor"], q["hasHelmet"], q["hasDefuse"], q["equipmentValue"], q["x"], q["y"], q["z"], (q["viewX"] + 180) % 360 - 180,
              (q["viewY"] + 180) % 360 - 180, q["velocityX"], q["velocityY"])
    held = 0
    for w in inv:
        a[P["primary"]] = max(a[P["primary"]], primary(w))
        n = NADE.get(w["weaponName"])
        if n:
            a[P[n]] += max(1, w["ammoInMagazine"] + w["ammoInReserve"]) if n == "flash" else 1
        if w["weaponName"] == q["activeWeapon"]:
            held = 1 if w["weaponClass"] == "Grenade" else 2 if w["weaponClass"] == "Pistols" else 3 if primary(w) else 0
    a[P["active"]] = held
    a[P["bomb"]:] = (q["hasBomb"], q["isBlinded"], q["isScoped"], q["isDefusing"], q["isPlanting"], q["isDucking"])


def convert(path, out, sealed=False):
    raw = lzma.decompress(open(path, "rb").read())
    m = re.findall(rb'"competitionName": ?"([^"]*)"', raw[-3000:])
    event = m[-1].decode() if m else ""
    refuse_sealed(path, sealed, event=event)
    if not event:
        return 0
    d = orjson.loads(raw)
    rate = d.get("tickRate") or 128
    rate = 128 if 120 < rate < 135 else rate
    F = {k: [] for k in ("round", "tick", "sec", "plant", "bomb", "bomb_state", "spot")}
    PL, R, SM, FI, K, order, teams = [], [], [], [], [], {}, []
    for r in d.get("gameRounds") or []:
        win, live, end = r.get("winningSide"), r.get("freezeTimeEndTick"), r.get("endTick")
        if r.get("isWarmup") or win not in ("T", "CT") or not live or not end or end <= live:
            continue
        frames = [f for f in r.get("frames") or [] if live <= f["tick"] < end]
        sides = lambda f: [(f.get(s) or {}).get("players") or [] for s in ("t", "ct")]
        roster = next(([sorted(q["steamID"] for q in s) for s in sides(f)] for f in frames[:4] if all(len(s) == 5 for s in sides(f))), None)
        if not roster or len(frames) < 4:
            continue
        roster = roster[0] + roster[1]
        at = {s: i for i, s in enumerate(roster)}
        if len(at) < 10:
            continue
        pt = r.get("bombPlantTick")
        ev = [b for b in r.get("bombEvents") or [] if b.get("bombAction") == "plant"]
        ev = ev[0] if ev and pt else None
        ri, base, seen = len(R), len(F["tick"]), {}
        for f in frames:
            A = np.zeros((10, len(P_COLS)), np.float32)
            spot = np.zeros((5, 5), np.uint8)
            for s in sides(f):
                for q in s:
                    j = at.get(q["steamID"])
                    if j is None:
                        continue
                    row(q, A[j])
                    for by in q.get("spotters") or () if q["hp"] > 0 else ():
                        i = at.get(by)
                        if i is not None and (i < 5) != (j < 5):
                            spot[min(i, j), max(i, j) - 5] |= 1 if j < 5 else 2
            up = A[:, 0] > 0
            spot[~up[:5]] = 0
            spot[:, ~up[5:]] = 0
            t = f["tick"]
            down = bool(ev) and t >= pt
            b = f.get("bomb") or {}
            b = (ev["playerX"], ev["playerY"], ev["playerZ"]) if down else (b.get("x") or 0, b.get("y") or 0, b.get("z") or 0)
            F["round"].append(ri); F["tick"].append(t); F["sec"].append((t - live) / rate); F["plant"].append((t - pt) / rate if down else -1)
            F["bomb"].append(b); F["bomb_state"].append(2 if down else 0 if A[:, P["bomb"]].any() else 1); F["spot"].append(spot)
            # ESTA can list a smoke before it starts: keep its own start, and give it 18 s.
            for s in f.get("smokes") or ():
                if s["startTick"] <= end:
                    seen[s["grenadeEntityID"]] = (ri, s["startTick"], min(end, s["startTick"] + SMOKE_LIFE * rate), s["x"], s["y"], s["z"])
            FI += [(base + len(PL) - base, x["x"], x["y"], x["z"]) for x in f.get("fires") or ()]
            PL.append(A)
        SM += [s for s in seen.values() if s[2] > live]
        for k in r.get("kills") or ():
            if live <= k["tick"] <= end and k["victimSteamID"] in at:
                K.append((ri, k["tick"], at.get(k["attackerSteamID"], -1), at[k["victimSteamID"]], k["isHeadshot"], k["isWallbang"], k["thruSmoke"],
                          *((k[f"{w}{c}"] or 0) for w in ("attacker", "victim") for c in "XYZ")))
        for s in roster:
            order.setdefault(s, len(order))
        tm = [str(r.get(k) or "") for k in ("tTeam", "ctTeam")]
        teams += [t for t in dict.fromkeys(tm) if t not in teams]
        R.append(dict(num=r["roundNum"], t_win=win == "T", t_score=r.get("tScore") or 0, ct_score=r.get("ctScore") or 0, t_eq=r.get("tFreezeTimeEndEqVal") or 0,
                      ct_eq=r.get("ctFreezeTimeEndEqVal") or 0, reason=REASON.get(WHY.get(r.get("roundEndReason")), 0),
                      site="AB".index(ev["bombSite"]) if ev and ev.get("bombSite") in ("A", "B") else -1, live_tick=live, plant_tick=pt if ev else -1, end_tick=end,
                      player=[order[s] for s in roster], team=[teams.index(t) for t in tm], bots=0))
    if not R:
        return 0
    name = os.path.basename(path).split(".")[0]
    hltv = re.search(r"/matches/(\d+)", d.get("hltvUrl") or "")
    info = dict(game="csgo", source="esta/" + name, match=name, series=hltv[1] if hltv else str(d.get("matchId")), event=event, level="pro", map=d["mapName"],
                date=np.datetime_as_string(np.datetime64(int(d["matchDate"]), "ms"), "D") if d.get("matchDate") else "", tick_rate=rate, spot=True, rating=None)
    F["bomb"], F["spot"] = np.array(F["bomb"]), np.array(F["spot"])
    save(out, info, R, F, np.array(PL), SM, FI, K, [hash_id(s) for s in order], teams)
    return len(R)


def one(a):
    path, out, sealed = a
    if os.path.exists(out):
        return "done", 0
    try:
        return "ok", convert(path, out, sealed)
    except PermissionError:
        return "sealed", 0
    except Exception as e:
        return f"{type(e).__name__} {e} {os.path.basename(path)}"[:200], 0


if __name__ == "__main__":
    raw, out, n = sys.argv[1], sys.argv[2], int(sys.argv[3])
    jobs = [(f, f"{out}/{os.path.basename(f).split('.')[0]}.npz", "--sealed" in sys.argv) for f in sorted(glob.glob(raw + "/*.json.xz"))]
    from collections import Counter
    c, rounds = Counter(), 0
    with Pool(n) as pool:
        for i, (r, k) in enumerate(pool.imap_unordered(one, jobs, 4), 1):
            c[r] += 1
            rounds += k
            if i % 100 == 0 or i == len(jobs):
                print(i, dict(c), rounds, "rounds", flush=True)
