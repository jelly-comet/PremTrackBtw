"""Turns ESTA matches into the engine's snapshots (research/win-engine/ENGINE.md).

The outcome never goes into a snapshot. One state every 2 s, as in the trial.
"""
import lzma
import os

import orjson

STEP = 4  # ESTA has 2 frames a second
SMOKE_SECONDS = 18
CLOSE = {"SMG", "Heavy"}
SNIPERS = {"AWP", "G3SG1", "SCAR-20"}


def primary(inventory):
    names = {i["weaponName"] for i in inventory}
    if names & SNIPERS:
        return "sniper"
    if "SSG 08" in names:
        return "scout"
    if any(i["weaponClass"] == "Rifle" for i in inventory):
        return "rifle"
    if any(i["weaponClass"] in CLOSE for i in inventory):
        return "close"
    return "none"


def grenades(inventory, *names):
    # A second flashbang is held as reserve ammunition.
    return sum(max(1, i["ammoInMagazine"] + i["ammoInReserve"]) for i in inventory if i["weaponName"] in names)


def player(p, side):
    inv = p.get("inventory") or []
    return {
        "side": side, "health": p["hp"], "armor": p["armor"], "helmet": p["hasHelmet"], "kit": p["hasDefuse"],
        "equipment": p["equipmentValue"], "primary": primary(inv),
        "smoke": grenades(inv, "Smoke Grenade"), "flash": grenades(inv, "Flashbang"), "he": grenades(inv, "HE Grenade"),
        "fire": grenades(inv, "Molotov", "Incendiary Grenade"), "bomb": p["hasBomb"], "blinded": p["isBlinded"],
        "scoped": p["isScoped"], "defusing": p["isDefusing"], "at": [p["x"], p["y"], p["z"]], "yaw": p["viewX"],
        "velocity": [p["velocityX"], p["velocityY"]],
    }


def esta(path):
    """The states of one match: (snapshot, T won, T alive, CT alive, planted, round index), and its series."""
    d = orjson.loads(lzma.decompress(open(path, "rb").read()))
    rate = d.get("tickRate") or 128
    out = []
    for number, r in enumerate(d.get("gameRounds") or []):
        won = r.get("winningSide")
        if r.get("isWarmup") or won not in ("T", "CT"):
            continue
        end, plant, live = r.get("endTick") or 1e12, r.get("bombPlantTick"), r["freezeTimeEndTick"]
        for k, f in enumerate(r.get("frames") or []):
            tick = f["tick"]
            if k % STEP or tick >= end:
                continue
            t, ct = ((f.get(s) or {}).get("players") or [] for s in ("t", "ct"))
            if len(t) != 5 or len(ct) != 5:
                continue
            down = bool(f.get("bombPlanted"))
            nt, nct = (sum(p["hp"] > 0 for p in team) for team in (t, ct))
            if nct == 0 or (nt == 0 and not down):
                continue  # decided
            b = f.get("bomb") or {}
            at = [b.get("x") or 0, b.get("y") or 0, b.get("z") or 0]
            if down:
                bomb = {"state": "planted", "at": at, "seconds": max(0, tick - plant) / rate if plant else 0}
            elif any(p["hasBomb"] and p["hp"] > 0 for p in t):
                bomb = {"state": "carried"}
            else:
                bomb = {"state": "dropped", "at": at}
            smokes = {s["grenadeEntityID"]: [s["x"], s["y"], s["z"]] for s in f.get("smokes") or []
                      if 0 <= tick - s["startTick"] <= SMOKE_SECONDS * rate}
            snapshot = {
                "map": d["mapName"], "seconds": max(0, tick - live) / rate, "bomb": bomb,
                "smokes": list(smokes.values()), "fires": [[x["x"], x["y"], x["z"]] for x in f.get("fires") or []],
                "players": [player(p, "T") for p in t] + [player(p, "CT") for p in ct],
            }
            out.append((snapshot, won == "T", nt, nct, down, number))
    return d.get("matchId") or os.path.basename(path), out
