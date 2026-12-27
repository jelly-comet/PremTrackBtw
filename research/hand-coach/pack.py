"""One demo's dump (crates/analysis/examples/hand_dump.rs) as a compact .npz.

    python pack.py DUMP_DIR OUT.npz
    m = load("OUT.npz")     # m.info, m.c (commands), m.t (ticks): dicts of columns; m.steps, m.moments
"""
import json, sys
from types import SimpleNamespace

import numpy as np

INT = {"tick": "i4", "slot": "i1", "pawn": "i2", "dx": "i4", "dy": "i4", "held": "u4", "changed": "u4", "again": "u4", "weapon_select": "i4",
       "server_turns": "i4", "number": "i4", "client_tick": "i4", "attack": "i2", "steps": "i2", "moments": "i2", "step_at": "i4", "moment_at": "i4",
       "team": "i1", "health": "i2", "scoped": "?", "on_ground": "?", "ducked": "?", "walking": "?", "weapon": "i2", "shots_fired": "i2", "zoom": "i1", "ammo": "i2"}


def pack(src, out):
    info = json.load(open(src + "/match.json"))
    d = {"info": json.dumps(info)}
    for k, name, kind in (("c", "command", "f8"), ("t", "tick", "f4")):
        cols = info[name + "_columns"]
        a = np.fromfile(f"{src}/{name}s.f{kind[1:]}".replace(".f8", ".f64").replace(".f4", ".f32"), kind).reshape(-1, len(cols))
        for i, n in enumerate(cols):
            v = a[:, i]
            if n in ("held", "changed", "again"):
                v = v.astype("u8") & 0xFFFFFFFF
            d[f"{k}_{n}"] = v.astype(INT.get(n, "f4"))
    d["steps"] = np.fromfile(src + "/steps.f32", "f4").reshape(-1, 7)
    d["moments"] = np.fromfile(src + "/moments.f32", "f4").reshape(-1, 6)
    np.savez_compressed(out, **d)


def load(path):
    z = np.load(path)
    part = lambda k: {n[2:]: z[n] for n in z.files if n.startswith(k + "_")}
    return SimpleNamespace(info=json.loads(str(z["info"])), c=part("c"), t=part("t"), steps=z["steps"], moments=z["moments"])


if __name__ == "__main__":
    pack(*sys.argv[1:])
