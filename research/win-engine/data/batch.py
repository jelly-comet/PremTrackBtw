"""Converts every CS2 demo in a list, several at a time.

    python batch.py LIST OUT_DIR PROCS [pro|ranked]

LIST holds Hugging Face paths, owner/collection/path. Sealed ones are refused, finished ones skipped.
Each demo is downloaded, converted and deleted, so little disk is needed.
"""
import os, re, subprocess, sys, tempfile, time
from concurrent.futures import ThreadPoolExecutor
from common import is_sealed

HERE = os.path.dirname(os.path.abspath(__file__))


def name(src):
    owner, col, rest = src.split("/", 2)
    return owner + "/" + re.sub(r"\.dem.*", "", re.sub(r"^(demos|cac2026)/", "", rest)).replace("/", "__") + ".npz"


def series(src):
    m = re.search(r"/(\d{7})(?=[-/])", src)
    return m[1] if m else re.sub(r"(-m\d.*)?\.dem.*", "", os.path.basename(src))


def events(srcs):
    """chimera-cs2 names no events. HLTV numbers its matches in order, so a gap of 150 is taken as a new event."""
    ids = sorted({int(series(s)) for s in srcs if series(s).isdigit()})
    ev, first = {}, None
    for a, b in zip([None] + ids, ids):
        first = b if a is None or b - a > 150 else first
        ev[str(b)] = f"hltv block {first}"
    return lambda s: "CAC 2026" if "/cac2026/" in s else ev.get(series(s), "unknown" if "chimera" in s else "")


COPIES = {l.split()[0] for l in open(HERE + "/duplicates.txt")}      # the same match under a second name, found by check_files.py


def one(src, out, level, ev):
    o = os.path.join(out, name(src))
    if os.path.exists(o):
        return "done"
    if is_sealed(src):
        return "sealed"
    if src in COPIES:
        return "copy"
    owner, col, rest = src.split("/", 2)
    r = subprocess.run([sys.executable, HERE + "/cs2.py", f"https://huggingface.co/datasets/{owner}/{col}/resolve/main/{rest}", o, "--source", src,
                        "--series", series(src), "--level", level, "--event", ev(src)], capture_output=True, text=True, timeout=1500,
                       env={**os.environ, "RAYON_NUM_THREADS": "2", "POLARS_MAX_THREADS": "2"})
    return r.stdout.strip()[-60:] if r.returncode == 0 else r.stderr.strip()[-250:] if "SKIPPED" in r.stderr else "ERROR " + src + " " + r.stderr.strip()[-200:]


if __name__ == "__main__":
    lst, out, n = sys.argv[1], sys.argv[2], int(sys.argv[3])
    t = time.time()
    srcs = [l.strip() for l in open(lst) if l.strip()]
    ev = events(srcs)
    with ThreadPoolExecutor(n) as ex:
        for i, r in enumerate(ex.map(lambda s: one(s, out, sys.argv[4], ev), srcs), 1):
            print(i, round(time.time() - t), r, flush=True)
