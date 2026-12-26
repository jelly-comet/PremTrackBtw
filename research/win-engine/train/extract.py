"""ESTA matches to flat rows of numbers, one file per match.

    python -I extract.py RAW_DIR OUT_DIR

A row is one moment, every second or so of every decided round: HEAD numbers,
then 10 players (T first) of PLAYER numbers each. `rows.rs` in crates/engine
reads the same layout, so change both together. META says which round each row
is from, who won it, and which frame it was.
"""
import glob, lzma, os, sys
from multiprocessing import Pool

import numpy as np
import orjson

HEAD, PLAYER, CLOUDS = 57, 20, 8
SMOKE_SECONDS = 18
EVERY = 2  # frames; ESTA has two a second
RIFLES = {"AK-47", "M4A4", "M4A1", "M4A1-S", "Galil AR", "FAMAS", "AUG", "SG 553"}
SNIPERS = {"AWP", "G3SG1", "SCAR-20"}
MAPS = ["de_ancient", "de_dust2", "de_inferno", "de_mirage", "de_nuke", "de_overpass", "de_train", "de_vertigo", "de_anubis", "de_cache", "other"]


def primary(inventory):
    best = 0
    for item in inventory:
        name, kind = item["weaponName"], item["weaponClass"]
        rank = 4 if name in SNIPERS else 3 if name == "SSG 08" else 2 if name in RIFLES else 1 if kind in ("SMG", "Heavy") else 0
        best = max(best, rank)
    return best


def player(p):
    if p["hp"] <= 0:
        return [0.0] * PLAYER
    inv = p.get("inventory") or []
    held = {}
    for i in inv:
        held[i["weaponName"]] = held.get(i["weaponName"], 0) + max(1, i.get("ammoInMagazine", 1) + i.get("ammoInReserve", 0) if i["weaponClass"] == "Grenade" else 1)
    count = lambda *names: sum(held.get(n, 0) for n in names)
    return [p["hp"], p["armor"], p["hasHelmet"], p["hasDefuse"], p["equipmentValue"], primary(inv),
            count("Smoke Grenade"), count("Flashbang"), count("HE Grenade"), count("Molotov", "Incendiary Grenade"),
            p["hasBomb"], p["isBlinded"], p["isScoped"], p["isDefusing"],
            p["x"], p["y"], p["z"], p["viewX"], p["velocityX"], p["velocityY"]]


def clouds(points):
    points = list(dict.fromkeys(points))[:CLOUDS]
    flat = [c for p in points for c in p]
    return [len(points)] + flat + [0.0] * (3 * CLOUDS - len(flat))


def match(path):
    d = orjson.loads(lzma.decompress(open(path, "rb").read()))
    assert "stockholm" not in (d["competitionName"] or "").lower(), "sealed"
    if d["mapName"] not in MAPS[:8]:
        return None
    rate, rows, meta = d.get("tickRate") or 128, [], []
    for number, r in enumerate(d.get("gameRounds") or []):
        won = r.get("winningSide")
        if r.get("isWarmup") or won not in ("T", "CT"):
            continue
        # A frame's own `seconds` starts over when the bomb is planted.
        live, end, plant = r["freezeTimeEndTick"], r.get("endTick") or 1e12, r.get("bombPlantTick")
        for k, f in enumerate(r.get("frames") or []):
            if k % EVERY or not live <= f["tick"] < end:
                continue
            t, ct = ((f.get(s) or {}).get("players") or [] for s in ("t", "ct"))
            if len(t) != 5 or len(ct) != 5:
                continue
            planted = bool(f.get("bombPlanted"))
            nt, nc = sum(p["hp"] > 0 for p in t), sum(p["hp"] > 0 for p in ct)
            if not nc or (not nt and not planted):
                continue
            tick, bomb = f["tick"], f.get("bomb") or {}
            state = 2 if planted else 0 if any(p["hasBomb"] and p["hp"] > 0 for p in t) else 1
            head = [MAPS.index(d["mapName"]), (tick - live) / rate, state, (tick - plant) / rate if planted and plant else 0,
                    bomb.get("x") or 0, bomb.get("y") or 0, bomb.get("z") or 0]
            head += clouds([(s["x"], s["y"], s["z"]) for s in f.get("smokes") or [] if 0 <= tick - s["startTick"] <= SMOKE_SECONDS * rate])
            head += clouds([(s["x"], s["y"], s["z"]) for s in f.get("fires") or []])
            for p in t + ct:
                head += player(p)
            rows.append(head)
            meta.append([number, won == "T", tick, k])
    if not rows:
        return None
    name = [d["mapName"], d["competitionName"] or "", d["matchName"] or "", str(d.get("matchDate")), os.path.basename(path)[:-3]]
    return np.array(rows, np.float32), np.array(meta, np.int32), np.array(name)


def one(job):
    path, out = job
    try:
        got = match(path)
    except (KeyError, TypeError, ValueError, lzma.LZMAError) as e:
        return f"failed {os.path.basename(path)}: {e!r}"
    if got is None:
        return "skipped"
    np.savez(out + ".tmp.npz", rows=got[0], meta=got[1], name=got[2])
    os.rename(out + ".tmp.npz", out)
    return "ok"


if __name__ == "__main__":
    raw, out = sys.argv[1:]
    jobs = [(f, f"{out}/{os.path.basename(f)[:-3]}.npz") for f in sorted(glob.glob(raw + "/*.xz"))]
    jobs = [j for j in jobs if not os.path.exists(j[1])]
    with Pool() as pool:
        results = list(pool.imap_unordered(one, jobs, 2))
    print({r: results.count(r) for r in ("ok", "skipped")}, [r for r in results if r.startswith("failed")][:10])
