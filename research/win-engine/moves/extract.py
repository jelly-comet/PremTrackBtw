"""Download ESTA matches and reduce each to one array per second of play.

    python extract.py LIST RAW_DIR NPZ_DIR PROCS

LIST holds paths such as lan/<id>.json.xz. The competition name is the only thing read
before a match is accepted: a sealed match is deleted there and then, unparsed.
"""
import lzma
import os
import re
import sys
import urllib.request
from multiprocessing import Pool
import numpy as np
import orjson

URL = "https://raw.githubusercontent.com/pnxenopoulos/esta/main/data/"
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "sealed"))
from sealed import is_sealed
STEP = 2  # ESTA has two frames a second; keep one
# columns of S, per player
COLS = ["alive", "x", "y", "z", "yaw", "hp", "armor", "helmet", "eq", "util", "kit", "bomb",
        "rifle", "awp", "vx", "vy", "blind", "spotted", "lx", "ly", "lz", "lage"]
# columns of M, per second
MCOLS = ["round", "sec", "planted", "since_plant", "bx", "by", "bz", "smokes", "fires", "frame"]


def competition(raw):
    names = re.findall(rb'"competitionName": ?"([^"]*)"', raw[-3000:])
    return names[-1].decode() if names else None


def live_smokes(fr, rate):
    """ESTA frames can list a smoke before it is thrown, and twice. Count those burning now, once each."""
    t = fr["tick"]
    return len({(s["startTick"], s["x"], s["y"]) for s in fr.get("smokes") or [] if 0 <= t - s["startTick"] <= 18 * rate})


def parse(d):
    S, M, R, ids = [], [], [], []
    rate = d.get("tickRate") or 128
    for ri, r in enumerate(d.get("gameRounds") or []):
        win = r.get("winningSide")
        if r.get("isWarmup") or win not in ("T", "CT"):
            continue
        plant, end, roster, seen = r.get("bombPlantTick"), r.get("endTick") or 10**12, None, {}
        n0 = len(S)
        for k, fr in enumerate(r.get("frames") or []):
            if fr["tick"] >= end:
                break
            sides = [(fr.get(s) or {}).get("players") or [] for s in ("t", "ct")]
            if any(len(p) != 5 for p in sides):
                continue
            sides = [sorted(p, key=lambda q: q["steamID"]) for p in sides]
            now = [[p["steamID"] for p in s] for s in sides]
            if roster is None:
                roster = now
            if now != roster:
                continue
            t = fr["tick"] / rate
            row = []
            for a in (0, 1):
                enemy = set(now[1 - a])
                for p in sides[a]:
                    sp = sum(s in enemy for s in p.get("spotters") or [])
                    if sp and p["hp"] > 0:
                        seen[p["steamID"]] = (p["x"], p["y"], p["z"], t)
                    l = seen.get(p["steamID"])
                    g = p.get("inventory") or []
                    row.append([p["hp"] > 0, p["x"], p["y"], p["z"], p["viewX"], p["hp"], p["armor"], p["hasHelmet"],
                                p["equipmentValue"], p["totalUtility"], p["hasDefuse"], p["hasBomb"],
                                any(i["weaponClass"] == "Rifle" for i in g), any(i["weaponName"] == "AWP" for i in g),
                                p["velocityX"], p["velocityY"], p["isBlinded"], sp,
                                *(l[:3] if l else (0, 0, 0)), t - l[3] if l else 999])
            if k % STEP:
                continue
            alive = [sum(q[0] for q in row[:5]), sum(q[0] for q in row[5:])]
            pl = bool(fr.get("bombPlanted"))
            if not alive[1] or (not alive[0] and not pl):
                continue
            b = fr.get("bomb") or {}
            S.append(row)
            M.append([len(R), float(fr.get("seconds") or 0), pl, (fr["tick"] - plant) / rate if pl and plant else 0,
                      b.get("x") or 0, b.get("y") or 0, b.get("z") or 0, live_smokes(fr, rate),
                      len(fr.get("fires") or []), k])
        if len(S) > n0:
            sites = [(e["bombSite"] == "B", e["playerX"], e["playerY"], e["playerZ"]) for e in r.get("bombEvents") or []
                     if e.get("bombAction") == "plant" and e.get("bombSite") in ("A", "B")]
            R.append([ri, win == "T", r.get("tScore") or 0, r.get("ctScore") or 0, r.get("tFreezeTimeEndEqVal") or 0,
                      r.get("ctFreezeTimeEndEqVal") or 0, *(sites[0] if sites else (-1, 0, 0, 0))])
            ids.append([str(r.get("tTeam")), str(r.get("ctTeam"))])
    return S, M, R, ids


def one(args):
    path, raw_dir, out = args[:3]
    holder = len(args) > 3  # only the thread that holds the sealed matches sets this, through run_test.py
    if is_sealed(path) and not holder:
        return "sealed"
    name = os.path.basename(path)[:-8]
    o = f"{out}/{name}.npz"
    if os.path.exists(o):
        return "done"
    f = path if holder else f"{raw_dir}/{name}.xz"
    try:
        if not os.path.exists(f):
            for i in range(4):
                try:
                    urllib.request.urlretrieve(URL + path, f + ".part")
                    os.rename(f + ".part", f)
                    break
                except Exception:
                    if i == 3:
                        raise
        raw = lzma.decompress(open(f, "rb").read())
        comp = competition(raw)
        if comp is None or (is_sealed(path, event=comp) and not holder):
            if not holder:
                os.remove(f)
            return "sealed" if comp else "no competition name"
        d = orjson.loads(raw)
        S, M, R, ids = parse(d)
        if not S:
            return "empty"
        info = [str(d.get("mapName")), comp, str(d.get("matchName")), str(d.get("matchDate")), name]
        np.savez(o, S=np.array(S, np.float32), M=np.array(M, np.float32), R=np.array(R, np.float32),
                 teams=np.array(ids), info=np.array(info))
        return "ok"
    except Exception as e:
        return "error " + type(e).__name__


if __name__ == "__main__":
    lst, raw_dir, out, n = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])
    jobs = [(p.strip(), raw_dir, out) for p in open(lst) if p.strip()]
    from collections import Counter
    c = Counter()
    with Pool(n) as pool:
        for i, r in enumerate(pool.imap_unordered(one, jobs, 1), 1):
            c[r] += 1
            if i % 50 == 0 or i == len(jobs):
                print(i, dict(c), flush=True)
