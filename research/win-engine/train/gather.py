"""Joins the matches' rows into one file, with the split by event.

    python gather.py ROWS_DIR OUT_DIR [EVERY]

OUT_DIR gets rows.f32 (crates/engine/examples/features.rs reads it) and
meta.npz. Split 2 is the trial's four test events, opened long ago; 1 decides
when training stops; 0 trains.
"""
import glob, re, sys

import numpy as np

# The trial's test events, and events held back to stop training.
DEV = {"IEM Fall Europe 2021", "BLAST Premier Fall 2021", "IEM Katowice 2022", "DreamHack Masters Spring 2021"}
STOP = 0.08


def event(name):
    """The trial's event names: one for all stages of an event."""
    year = re.search(r"20\d\d", name)
    name = re.sub(r"20\d\d|Season|Play-In|Group.*|Final.*|Main.*|Qualif.*|Challengers.*|Legends.*|Champions Stage.*|Showdown.*", "", name)
    return " ".join(name.split()[:3]) + " " + (year.group(0) if year else "")


if __name__ == "__main__":
    import hashlib
    from collections import Counter

    src, out, every = sys.argv[1], sys.argv[2], int((sys.argv[3:] or [4])[0])
    matches = []
    for f in sorted(glob.glob(src + "/*.npz")):
        if not f.endswith(".tmp.npz"):
            z = np.load(f)
            matches.append((z["name"], z["meta"], z["rows"]))
    size = Counter(event(m[0][1]) for m in matches)
    split, stop = {e: 2 for e in size if e in DEV}, 0
    for e in sorted(size, key=lambda e: hashlib.md5(("stop" + e).encode()).hexdigest()):
        if e not in split:
            split[e] = 1 if stop < STOP * len(matches) else 0
            stop += size[e] * split[e]
    print({q: [(e, size[e]) for e in size if split[e] == q] for q in (2, 1, 0)})
    series = {s: i for i, s in enumerate(dict.fromkeys(m[0][2] for m in matches))}
    meta = []
    with open(out + "/rows.f32", "wb") as o:
        for i, (name, m, rows) in enumerate(matches):
            keep = m[:, 3] % every == 0
            rows[keep].tofile(o)
            m = m[keep]
            meta.append(np.column_stack([np.full(len(m), i), m[:, 0], m[:, 1], np.full(len(m), split[event(name[1])]), np.full(len(m), series[name[2]]), m[:, 2:]]))
    np.savez(out + "/meta.npz", meta=np.concatenate(meta).astype(np.int32), names=np.array([m[0] for m in matches]))
    print(len(matches), "matches", sum(map(len, meta)), "moments")
