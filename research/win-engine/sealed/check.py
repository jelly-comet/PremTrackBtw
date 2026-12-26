"""Checks the scoring on made-up and development matches. No sealed file is read.

    python check.py DEVELOPMENT_FILES.txt

It runs score.py with a stand-in engine that works out the app's formula from
the snapshot alone. Its log loss must equal the formula's to the last digit,
which fails if answers and moments are ever mixed up. Its second answer adds
total health, so it must differ.
"""
import json
import math
import os
import subprocess
import sys
import tempfile

import numpy as np

from sealed import is_sealed

HERE = os.path.dirname(os.path.abspath(__file__))


def stand_in():
    for line in sys.stdin:
        s = json.loads(line)
        assert set(s) == {"map", "seconds", "bomb", "smokes", "fires", "players"}, "a snapshot holds something new"
        alive = {side: [p["health"] for p in s["players"] if p["side"] == side and p["health"] > 0] for side in ("T", "CT")}
        t, ct, down = len(alive["T"]), len(alive["CT"]), s["bomb"]["state"] == "planted"
        x = -0.0517 + 0.4948 * (t - ct) + 0.8138 * down + 0.3014 * down * (t - ct) + 3.6613 * (t - ct) / (t + ct)
        health = (sum(alive["T"]) - sum(alive["CT"])) / 500
        print(json.dumps({"no_positions": 1 / (1 + math.exp(-x)), "full": 1 / (1 + math.exp(-x - health))}))


def main(files):
    run = lambda *a: subprocess.run([sys.executable, f"{HERE}/score.py", *a], capture_output=True, text=True)
    done = run(files, f"{sys.executable} {HERE}/check.py --stand-in")
    if done.returncode:
        sys.exit(done.stderr)
    rows = {r.split(" | ")[0][2:]: r.split(" | ")[1:] for r in done.stdout.splitlines() if r.startswith("| ")}
    formula, plain, full = (rows[k] for k in ("App's formula today", "Engine without positions", "Engine"))
    assert plain == formula, (plain, formula)
    assert full != formula, "the health term changed nothing"

    # Sealed files are refused before anything is read or logged: these paths do not exist.
    # A converted CS2 match is known by the source written in it, whatever its file is called.
    names = json.load(open(f"{HERE}/sealed.json"))
    log = open(f"{HERE}/openings.md").read()
    with tempfile.TemporaryDirectory() as tmp:
        lists = [[f"/nowhere/{names['csgo']['files'][0]}.json.xz"]]
        for n, (source, event, series) in enumerate((
                ("dkmgaming/cs2-demos/" + names["cs2_premier"]["files"]["dkmgaming/cs2-demos"][0], "", ""),
                ("elsewhere/a.dem", "IEM Cologne Major 2026", ""),
                ("elsewhere/a.dem", "", names["cs2_pro"]["hltv_matches"][0]),
                ("CS2CD/x/no_cheater_present/0", "", "") if is_sealed("no_cheater_present/0") else ("no_cheater_present/1", "", ""))):
            np.savez(f"{tmp}/{n}.npz", info=json.dumps({"source": source, "event": event, "series": series}))
            lists.append([f"{tmp}/{n}.npz"])
        for paths in lists:
            with open(f"{tmp}/list.txt", "w") as f:
                f.write("\n".join(paths))
            for extra in ([], ["--open", "test"]):
                refused = run(f"{tmp}/list.txt", "", *extra)
                assert refused.returncode and not refused.stdout and "sealed" in refused.stderr, (paths, refused.stderr)
    assert open(f"{HERE}/openings.md").read() == log, "a refused run was logged"
    print(done.stdout + "\nAll checks passed.")


if __name__ == "__main__":
    stand_in() if sys.argv[1] == "--stand-in" else main(sys.argv[1])
