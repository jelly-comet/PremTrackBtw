"""Tells whether a match is off limits. Call it before opening any file.

    from sealed import is_sealed
    is_sealed("lan/0013db25-4444-452b-980b-7702dc6fb810")          # a path or URL
    is_sealed(path, event="PGL Major Stockholm 2021 Legends Stage")
    is_sealed(path, hltv=2395002)

On the command line it drops sealed paths:  python sealed.py < paths > allowed
"""
import hashlib
import json
import os
import re
import sys

_S = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "sealed.json")))
_ESTA = {f.split("/")[1] for f in _S["csgo"]["files"]}
_HLTV = set(_S["cs2_pro"]["hltv_matches"])
_FILES = {f"{repo}/{f}" for part in ("cs2_pro", "cs2_premier") for repo, fs in _S[part]["files"].items() for f in fs}
_TAILS = {"/".join(f.split("/")[2:]) for f in _FILES}
# A Valve demo's file name is unique, so its bare name is enough.
_NAMES = {f.split("/")[-1].split(".")[0] for f in _S["cs2_premier"]["files"]["dkmgaming/cs2-demos"]}
_VALVE = set(_S["cs2_premier"]["valve_matches"])
_CS2CD = re.compile(r"(no|with)_cheater_present/(\d+)")
_EVENT = re.compile(r"pgl[-_ ]major[-_ ]stockholm|iem[-_ ]cologne[-_ ]major", re.I)


def _cs2cd(folder, number):
    """About a quarter of the CS2CD matches, by hash of folder and number, so new ones are covered too."""
    return hashlib.sha256(f"sealed{folder}/{int(number)}".encode()).digest()[0] % 4 == 0


def is_sealed(path, event=None, hltv=None):
    path = str(path)
    if any(_cs2cd(folder, number) for folder, number in _CS2CD.findall(path)):
        return True
    if _EVENT.search(path) or (event and _EVENT.search(str(event))):
        return True
    if hltv and str(hltv) in _HLTV:
        return True
    if any(n in _HLTV for n in re.findall(r"(?<!\d)\d{7}(?!\d)", path)):
        return True
    if any(n in _VALVE for n in re.findall(r"(?<!\d)\d{16,20}(?!\d)", path)):
        return True
    base = path.split("/")[-1].split(".")[0]
    if base in _ESTA or base in _NAMES:
        return True
    tail = re.sub(r"^.*/resolve/[^/]+/", "", path)
    return tail in _TAILS or any(path.endswith("/" + t) for t in _TAILS)


if __name__ == "__main__":
    for line in sys.stdin:
        if line.strip() and not is_sealed(line.strip()):
            sys.stdout.write(line)
