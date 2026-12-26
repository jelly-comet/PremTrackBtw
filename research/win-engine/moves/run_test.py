"""Run the frozen better-move test on a folder of raw ESTA matches and write only the summary table.

    python run_test.py RAW_DIR OUT.txt [PROCS]

Every choice (moments, matching, move length, margin, pass mark) is fixed in frozen/ and in this
commit. Nothing is fitted here. Working files go to a temporary folder that is removed at the end.
"""
import glob
import json
import os
import subprocess
import sys
import tempfile
from multiprocessing import Pool

HERE = os.path.dirname(os.path.abspath(__file__))
os.environ["MOVE_SECONDS"] = str(json.load(open(HERE + "/frozen/choice.json"))["move_seconds"])  # build.py reads it on import
import numpy as np
import build
from extract import one
from freeze import load
from model import Data, apply
from score import report

if __name__ == "__main__":
    raw, out, n = sys.argv[1], sys.argv[2], int(sys.argv[3]) if len(sys.argv) > 3 else 4
    M, geo, c = load(HERE + "/frozen")
    files = sorted(glob.glob(raw + "/*.xz"))
    with tempfile.TemporaryDirectory() as tmp, Pool(n) as pool:
        got = pool.map(one, [(f, None, tmp, True) for f in files], 1)
        npz = sorted(glob.glob(tmp + "/*.npz"))
        infos = [[str(x) for x in np.load(f)["info"]] for f in npz]
        build.build(npz, infos, geo, tmp + "/rows.npz", pool)
        D = Data(tmp + "/rows.npz", geo)
        L, ok, _, _ = report(D, apply(M, D, np.arange(len(D.y)), (c["way"],)), c["way"], c["margin"])
    commit = subprocess.run(["git", "-C", HERE, "rev-parse", "HEAD"], capture_output=True, text=True).stdout.strip()
    unread = {r: got.count(r) for r in set(got) if r != "ok"}
    head = [f"Better-move test, commit {commit}", f"way {c['way']}, moves of {c['move_seconds']} s, margin {c['margin']}",
            f"files {len(files)}, read {got.count('ok')}, not read {unread}, on a known map {len(D.info)}"]
    open(out, "w").write("\n".join(head + L) + "\n")
    print("\n".join(head + L))
