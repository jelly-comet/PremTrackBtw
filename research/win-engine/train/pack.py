"""Writes trained trees in the form crates/engine/src/trees.rs reads.

    python pack.py OUT.bin MODEL.lgb...

Several models become one that gives their average.
"""
import struct, sys

import lightgbm as lgb
import numpy as np


def down(x):
    """The largest 32-bit float at most x, so that comparisons come out the same."""
    f = np.float32(x)
    return f if float(f) <= x else np.nextafter(f, np.float32(-np.inf))


def pack(models):
    trees = [t for m in models for t in m.dump_model()["tree_info"]]
    out = struct.pack("<h", len(trees))
    for tree in trees:
        nodes, leaves = [], []

        def add(node):
            if "leaf_value" in node:
                leaves.append(node["leaf_value"] / len(models))
                return ~(len(leaves) - 1)
            assert node["decision_type"] == "<=" and node["missing_type"] == "None", node
            i = len(nodes)
            nodes.append(None)
            nodes[i] = (node["split_feature"], down(node["threshold"]), add(node["left_child"]), add(node["right_child"]))
            return i

        add(tree["tree_structure"])
        out += struct.pack("<h", len(nodes)) + b"".join(struct.pack("<hfhh", *n) for n in nodes) + struct.pack(f"<{len(leaves)}f", *leaves)
    return out


if __name__ == "__main__":
    out, *models = sys.argv[1:]
    open(out, "wb").write(pack([lgb.Booster(model_file=m) for m in models]))
