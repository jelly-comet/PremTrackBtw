"""Which demos the grenade finder may be built on, and which are kept for its exam.

    python seal.py            # one line per local match: dev or sealed, tab, map, tab, path
    from seal import status   # status(path, map=None) -> "off limits" | "sealed" | "dev"

Set on 28 December 2026 from file names, event names and the app's own list of
matches (map and date), before any demo was opened for this work.

- "off limits": sealed for the win-chance engine or kept back by the hand coach.
  Nobody opens these here, not even for the exam.
- "sealed": this work's exam. Only the examiner opens them, once per release candidate:
  * every demo on Cache, the map that nothing is tuned on;
  * all of CAC 2026 (cs2povarchive/cs2-demos), a whole pro event: landing and discovery.
    The seal follows the match: copies in skkwowee/chimera-cs2 count too;
  * per map, 40% (rounded up) of the owner's own matches up to CUTOFF, by hash of the
    file name. They are the only ones on the current versions of the maps;
  * 35% of the Valve matches of dkmgaming/cs2-demos that are not off limits, by hash.
- "dev": the rest.

No match code is written here: this repository is public.
"""
import hashlib
import json
import math
import os
import re
import sqlite3
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [os.path.join(HERE, "..", "win-engine", "sealed"), os.path.join(HERE, "..", "hand-coach")]
from sealed import is_sealed as engine_sealed  # noqa: E402

MAPS = ["de_ancient", "de_anubis", "de_cache", "de_dust2", "de_inferno", "de_mirage", "de_nuke"]
CUTOFF = 1798412400  # 28 December 2026, 00:00 in Berlin
APP = os.path.expanduser("~/.local/share/prem-track-btw")
CAC = re.compile(r"cac[-_ ]?2026", re.I)
_CAC = json.load(open(os.path.join(HERE, "cac2026.json")))


def _hash(name, salt="grenades"):
    return int.from_bytes(hashlib.sha256(f"{salt}/{name}".encode()).digest()[:4], "big") / 2**32


def _name(path):
    return str(path).split("/")[-1].split(".")[0]


def _cac(path):
    """Whether a pro demo is a CAC 2026 match: by folder, by HLTV number, or, without one, by its two teams."""
    ids = re.findall(r"(?<!\d)\d{7}(?!\d)", path)
    if CAC.search(path) or set(ids) & set(_CAC["hltv"]):
        return True
    base = re.sub(r"-(m\d|mirage|nuke|inferno|dust2|ancient|anubis|overpass)(-.*)?$", "", _name(path))
    pair = sorted(re.sub(r"[^a-z0-9]", "", t) for t in base.split("-vs-"))
    # The collection of July 2025 is older than the event.
    return not ids and "aldigobbler" not in path and pair in _CAC["teams"]


def _numbers(name):
    return {n.lstrip("0") for n in re.findall(r"\d{16,}", name)}


def local_matches():
    """(path, map, played_at) of the app's own matches. Reads its database, never a demo."""
    db = sqlite3.connect(f"file:{APP}/matches.db?mode=ro", uri=True)
    return db.execute("SELECT demo_path, map, played_at FROM matches ORDER BY played_at").fetchall()


def _local_sealed():
    out, by_map = set(), {}
    for path, m, at in local_matches():
        if at < CUTOFF:
            by_map.setdefault(m, []).append(_name(path))
    for names in by_map.values():
        out.update(sorted(names, key=_hash)[: math.ceil(0.4 * len(names))])
    return out


_LOCAL = {_name(p): m for p, m, _ in local_matches()} if os.path.exists(f"{APP}/matches.db") else {}
_SEALED = _local_sealed() if _LOCAL else set()


def status(path, map=None, event=None, hltv=None):
    path, name = str(path), _name(path)
    if engine_sealed(path, event=event, hltv=hltv) or "esea" in path.lower():
        return "off limits"
    # A Valve match number is written with or without leading zeros.
    if any(engine_sealed(n) for n in _numbers(name)):
        return "off limits"
    if name in _LOCAL:
        return "sealed" if name in _SEALED or _LOCAL[name] == "de_cache" else "dev"
    if "dkmgaming" in path:
        # The hand coach's own rule, by the same hash.
        if engine_sealed(f"dkmgaming/cs2-demos/demos/{name}.dem.bz2") or _hash(name, "hand-coach") < 0.30:
            return "off limits"
        return "sealed" if map == "de_cache" or _hash(name) < 0.35 else "dev"
    if map == "de_cache" or "cache" in name.lower() or _cac(path):
        return "sealed"
    return "dev"


if __name__ == "__main__":
    for path, m, _ in local_matches():
        print(status(path, m), m, path, sep="\t")
