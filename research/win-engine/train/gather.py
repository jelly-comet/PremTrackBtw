"""Joins the matches' rows into one file, with the split by event.

    python gather.py ESTA_ROWS_DIR CS2_ROWS_DIR OUT_DIR [EVERY]

OUT_DIR gets rows.f32 (crates/engine/examples/features.rs reads it) and
meta.npz. Split 2 is the trial's four test events, opened long ago; 1 decides
when training stops; 0 trains. CS2 matches of ordinary players are split by a
hash of their file's name: 3 is a quarter of them, held out. 4 is the pro
event CAC 2026, held out whole; other pro matches train. The replay thread checks the engine on some of
3 and 4, so they never train.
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

    esta, cs2, out = sys.argv[1:4]
    every = int((sys.argv[4:] or [4])[0])
    matches = []
    for f in sorted(glob.glob(esta + "/*.npz")):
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
    split = [split[event(m[0][1])] for m in matches]
    for f in sorted(glob.glob(cs2 + "/*.npz")):
        z = np.load(f)
        place = hashlib.md5(str(z["name"][4]).split("/", 2)[2].encode()).digest()[0] / 256
        if z["name"][1] == "CAC 2026":
            split.append(4)
        elif z["name"][3] == "pro":
            # Whole blocks of matches stop the training; "unknown" may belong to any block.
            block = hashlib.md5(z["name"][1].encode()).digest()[0] / 256
            split.append(int(z["name"][1] != "unknown" and block < 0.12))
        else:
            split.append(3 if place < 0.25 else 1 if place < 0.35 else 0)
        matches.append((z["name"], z["meta"], z["rows"]))
    print("CS2", Counter(q for q, m in zip(split, matches) if m[2][0, 0] >= 100))
    series = {s: i for i, s in enumerate(dict.fromkeys(m[0][2] for m in matches))}
    meta = []
    with open(out + "/rows.f32", "wb") as o:
        for i, (name, m, rows) in enumerate(matches):
            keep = m[:, 3] % every == 0
            rows[keep].tofile(o)
            m = m[keep]
            meta.append(np.column_stack([np.full(len(m), i), m[:, 0], m[:, 1], np.full(len(m), split[i]), np.full(len(m), series[name[2]]), m[:, 2:]]))
    np.savez(out + "/meta.npz", meta=np.concatenate(meta).astype(np.int32), names=np.array([m[0] for m in matches]))
    print(len(matches), "matches", sum(map(len, meta)), "moments")
