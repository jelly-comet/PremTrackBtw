"""Runs the frozen test on a folder of matches in the match data format and writes only the summary table.

    python run_test.py MATCHES_DIR WORK_DIR OUT.txt sealed OPEN_DIR
    python run_test.py - WORK_DIR OUT.txt check OPEN_DIR

OPEN_DIR holds the open matches (/mnt/project-files/win-engine-data has them under csgo/ and cs2/); they only help to fit
the forecast and who follows. With `check` the open matches never used for moves are the ones scored.
If it is cut off, run the same command again: it goes on where it stopped, with the same result.
Every choice is in frozen/ and in this commit. Needs Rust, numpy, lightgbm and scikit-learn.
"""
import hashlib
import json
import os
import subprocess
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from test import Data, forecast, pick, selftest, verdict

if __name__ == "__main__":
    src, work, out, mode, opened = sys.argv[1:6]
    choice = json.load(open(HERE + "/frozen/choice.json"))
    tables = choice["tables"]
    assert hashlib.sha256(open(tables, "rb").read()).hexdigest() == choice["tables_sha256"], "not the frozen tables"
    subprocess.run(["cargo", "build", "--release", "-q"], cwd=HERE, check=True)
    tool = HERE + "/target/release/win-engine-advice"
    os.makedirs(work + "/fits", exist_ok=True)

    def decide(folder, name, records):
        """Decisions of the matches in `records`, kept in WORK_DIR."""
        with open(f"{work}/{name}.txt", "w") as f:
            f.writelines(r["file"] + "\n" for r in records)
        subprocess.run([tool, "advise", folder, f"{work}/{name}.txt", tables, HERE + "/frozen/guess.bin", f"{work}/{name}", str(choice["seconds"])], check=True)
        return f"{work}/{name}", folder, records

    def flat(folder, name, *more):
        if not os.path.exists(f"{work}/{name}.rows/index.json"):
            subprocess.run([sys.executable, HERE + "/prep.py", folder, f"{work}/{name}.rows", *more], check=True)
        return f"{work}/{name}.rows", json.load(open(f"{work}/{name}.rows/index.json"))

    rows, index = flat(opened, "open", "--split")
    parts = [(*decide(rows, "tune", [r for r in index if r["split"] in (1, 2)]), False),
             (*decide(rows, "check", [r for r in index if r["split"] in (3, 4)]), mode == "check")]
    if mode == "sealed":
        rows, index = flat(src, "scored")
        parts.append((*decide(rows, "sealed", index), True))
    D = Data(parts)
    D.keep = work + "/fits"
    p = forecast(D)
    L, ok, picked = verdict(D, p, choice["how"], choice["margin"], sealed=mode == "sealed")
    q, y, c = p[D.score], D.y[D.score], np.clip(D.c("chance")[D.score], .001, .999)
    ll = lambda q: -np.mean(y * np.log(q) + (1 - y) * np.log(1 - q))
    commit = subprocess.run(["git", "-C", HERE, "rev-parse", "HEAD"], capture_output=True, text=True).stdout.strip()
    head = [f"Better-move advice, second try, {mode}, commit {commit}",
            f"moves of {choice['seconds']} s, ranked by {choice['how']}, margin {choice['margin']:.4f}",
            f"log loss: engine {ll(c):.4f}, forecast used here {ll(q):.4f}"]
    text = "\n".join(head + L + selftest(D, p, picked)) + "\n"
    open(out, "w").write(text)
    print(text)
