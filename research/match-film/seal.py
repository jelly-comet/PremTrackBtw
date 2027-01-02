"""Which demos the match film may be built on, and which are kept for its exam.

    python seal.py < listing.json      # one line per Valve match: dev or sealed, tab, path
    from seal import status            # status(path) -> "off limits" | "sealed" | "dev"

listing.json is Hugging Face's file listing of dkmgaming/cs2-demos at REV in
research/hand-coach/fetch.py. Set on 30 December 2026 from file names only,
before any of these demos was opened for the film.

- "off limits": sealed for the win-chance engine, or kept back by the hand
  coach or the grenade finder. Nobody opens these for the film.
- "sealed": the film's exam. Only the examiner opens them, who builds nothing,
  once per release candidate, and passes back scores, not matches:
  * the Dust2, Inferno and Nuke matches of awpy-fixtures (used in earlier
    jobs, never for films);
  * 40% of the Valve matches of dkmgaming/cs2-demos that are not off limits.
- "dev": the rest, and the two Mirage matches of awpy-fixtures.
"""
import hashlib
import importlib.util
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = "dkmgaming/cs2-demos"
FIXTURES_DEV = {"valve-de_mirage-472514809", "faceit-de_mirage-6de46e85"}
FIXTURES_SEALED = {"esea-de_dust2-2c5bdd12", "hltv-de_inferno-2395492", "hltv-de_nuke-221001"}


def _load(name, *path):
    # The three jobs' files share the name seal.py.
    spec = importlib.util.spec_from_file_location(name, os.path.join(HERE, "..", *path))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


_grenades = _load("grenades_seal", "grenades", "seal.py")


def status(path):
    name = str(path).split("/")[-1].split(".")[0]
    if name in FIXTURES_DEV:
        return "dev"
    if name in FIXTURES_SEALED:
        return "sealed"
    # Says "off limits" for the engine's and the hand coach's as well.
    if _grenades.status(f"{REPO}/demos/{name}.dem.bz2") != "dev" or _grenades.status(str(path)) == "off limits":
        return "off limits"
    share = int.from_bytes(hashlib.sha256(f"match-film/{name}".encode()).digest()[:4], "big") / 2**32
    return "sealed" if share < 0.40 else "dev"


if __name__ == "__main__":
    for f in json.load(sys.stdin):
        if f["path"].endswith(".dem.bz2"):
            s = status(f"{REPO}/{f['path']}")
            if s != "off limits":
                print(s, f["path"], sep="\t")
