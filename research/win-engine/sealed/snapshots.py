"""Turns matches into the engine's snapshots (research/win-engine/ENGINE.md):
ESTA's CS:GO files, and CS2 demos after research/win-engine/data/cs2.py.

The outcome never goes into a snapshot. One state every 2 s, as in the trial.
"""
import json
import lzma
import os

import numpy as np
import orjson

from sealed import is_sealed

STEP = 4  # both sources have 2 moments a second
SMOKE_SECONDS = 18
CLOSE = {"SMG", "Heavy"}
PRIMARY = ("none", "close", "rifle", "scout", "sniper")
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


def cs2(path):
    """The same for one CS2 match in the format of research/win-engine/data/FORMAT.md."""
    z = np.load(path)
    info = json.loads(str(z["info"]))
    a = {k: z[k] for k in z.files if k != "info"}
    col = {c: i for i, c in enumerate(a["p_cols"])}
    fires = {}
    for f, *at in a["fi"].tolist():
        fires.setdefault(int(f), []).append(at)
    out = []
    first = np.searchsorted(a["f_round"], np.arange(len(a["r_num"])))
    for f, r in enumerate(a["f_round"].tolist()):
        tick = int(a["f_tick"][f])
        if (f - first[r]) % STEP or tick >= a["r_end_tick"][r] or a["r_bots"][r]:
            continue
        rows = a["p"][f].tolist()
        nt, nct = (sum(p[col["hp"]] > 0 for p in team) for team in (rows[:5], rows[5:]))
        down = int(a["f_bomb_state"][f]) == 2
        if nct == 0 or (nt == 0 and not down):
            continue  # decided
        bomb = {"state": ("carried", "dropped", "planted")[int(a["f_bomb_state"][f])]}
        if bomb["state"] != "carried":
            bomb["at"] = a["f_bomb"][f].tolist()
        if down:
            bomb["seconds"] = float(a["f_plant"][f])
        smokes = [s[3:] for s in a["s"].tolist() if s[0] == r and s[1] <= tick < s[2]]
        players = []
        for i, p in enumerate(rows):
            v = lambda name: p[col[name]]
            players.append({
                "side": "T" if i < 5 else "CT", "health": v("hp"), "armor": v("armor"), "helmet": v("helmet") > 0, "kit": v("kit") > 0,
                "equipment": v("eq"), "primary": PRIMARY[int(v("primary"))],
                "smoke": int(v("smoke")), "flash": int(v("flash")), "he": int(v("he")), "fire": int(v("fire")),
                "bomb": v("bomb") > 0, "blinded": v("blind") > 0, "scoped": v("scoped") > 0, "defusing": v("defusing") > 0,
                "at": [v("x"), v("y"), v("z")], "yaw": v("yaw"), "velocity": [v("vx"), v("vy")],
            })
        out.append(({"map": info["map"], "seconds": float(a["f_sec"][f]), "bomb": bomb, "smokes": smokes,
                     "fires": fires.get(f, []), "players": players}, bool(a["r_t_win"][r]), nt, nct, down, r))
    return info["series"] or info["match"], out


def off_limits(path):
    """Whether the seal covers a file. A converted match is known by its source, not by its file name."""
    if not path.endswith(".npz"):
        return is_sealed(path)
    with np.load(path) as z:
        info = json.loads(str(z["info"]))
    if not info["source"]:
        raise ValueError(f"{path} does not say where it comes from")
    return is_sealed(path) or is_sealed(info["source"], event=info["event"], hltv=info["series"])
