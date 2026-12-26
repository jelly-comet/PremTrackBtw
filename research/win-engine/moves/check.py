"""Score the frozen version on the check events. Every run is logged in METHOD.md.

    MOVE_SECONDS=<as frozen> python check.py ROWS.npz PLACES.pkl FROZEN_DIR
"""
import pickle
import sys
import numpy as np
from build import WINDOW
from freeze import load
from model import Data, apply
from score import report

if __name__ == "__main__":
    M, _, c = load(sys.argv[3])
    assert c["move_seconds"] == WINDOW
    D = Data(sys.argv[1], pickle.load(open(sys.argv[2], "rb")))
    T = apply(M, D, np.flatnonzero(D.check), (c["way"],))
    print(f"way {c['way']}, moves of {WINDOW} s, margin {c['margin']}")
    print("\n".join(report(D, T, c["way"], c["margin"])[0]))
