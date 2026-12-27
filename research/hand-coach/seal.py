"""Which Valve matches the hand coach may be built on, and which are kept for its exam.

    python seal.py < listing.json     # one line per match: dev or sealed, tab, path

listing.json is Hugging Face's file listing of dkmgaming/cs2-demos. Matches
sealed for the win-chance engine are left out altogether. Of the others, 30%
are sealed here, by hash of the file's name, chosen on 27 December 2026 before
any of them was opened. Whole ESEA matches are sealed too, as a source nobody
building this has seen: `is_sealed` covers both.
"""
import hashlib
import json
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "win-engine", "sealed"))
from sealed import is_sealed as engine_sealed


def is_sealed(path):
    """Whether a match is off limits while building: sealed here or for the win-chance engine."""
    name = str(path).split("/")[-1].split(".")[0]
    if engine_sealed(f"dkmgaming/cs2-demos/demos/{name}.dem.bz2") or engine_sealed(path) or "esea" in str(path).lower():
        return True
    return int.from_bytes(hashlib.sha256(f"hand-coach/{name}".encode()).digest()[:4], "big") / 2**32 < 0.30


if __name__ == "__main__":
    for f in json.load(sys.stdin):
        if not engine_sealed("dkmgaming/cs2-demos/" + f["path"]):
            print("sealed" if is_sealed(f["path"]) else "dev", f["path"], sep="\t")
