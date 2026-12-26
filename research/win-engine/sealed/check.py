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
    sealed = json.load(open(f"{HERE}/sealed.json"))["csgo"]["files"][:2]
    listing = os.path.join(os.path.dirname(os.path.abspath(files)), "sealed-check.txt")
    with open(listing, "w") as f:
        f.write("\n".join(f"/nowhere/{x}.json.xz" for x in sealed))
    log = open(f"{HERE}/openings.md").read()
    for extra in ([], ["--open", "test"]):
        refused = run(listing, "", *extra)
        assert refused.returncode and not refused.stdout, "sealed files were not refused"
    os.remove(listing)
    assert open(f"{HERE}/openings.md").read() == log, "a refused run was logged"
    print(done.stdout + "\nAll checks passed.")


if __name__ == "__main__":
    stand_in() if sys.argv[1] == "--stand-in" else main(sys.argv[1])
