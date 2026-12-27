"""What each number is at each Premier rating, from what crates/analysis/examples/hand_exam.rs prints.

    python baseline.py DIR > baseline.json     # one .jsonl per development match, as for exam.py

A straight line per number, through every rated player-match whose view the
mouse explains, weighted by its events. `spread` is how far one event is from
its player's mean, which says how sure a player's own number is (for a spray's
numbers, one bullet); `between` how far players really are from the line;
`players` how many rated player-matches it is from, `from` and `to` the
ratings the middle 98% of them have.
"""
import json, sys

import numpy as np

from exam import UP, read


def line(name, matches):
    seats = [(p["rating"], np.array(p[name], float).reshape(len(p[name]), -1)) for players in matches for p in players if p["rating"] and p["mouse"] is not False and p[name]]
    x = [e[:, 0] for _, e in seats]
    w = [e[:, 1] if e.shape[1] > 1 else np.ones(len(e)) for _, e in seats]
    rating, n = np.array([r for r, _ in seats], float), np.array([v.sum() for v in w])
    mean = np.array([np.average(a, weights=b) for a, b in zip(x, w)])
    b, a = np.polyfit(rating, mean, 1, w=np.sqrt(n))
    # A weighted event's own spread is this over the root of its weight.
    within = sum((v * (e - m) ** 2).sum() for e, v, m in zip(x, w, mean)) / sum(len(e) - 1 for e in x)
    # What is left of the seats' distance from the line without that (DerSimonian and Laird).
    off = (n * (mean - a - b * rating) ** 2).sum() / within
    between = max(0.0, (off - (len(n) - 2)) / (n.sum() - (n**2).sum() / n.sum())) * within
    low, high = np.percentile(rating, [1, 99])
    return {"at0": a, "per5000": 5000 * b, "spread": within**0.5, "between": between**0.5, "events": int(sum(map(len, x))), "players": len(seats), "from": low, "to": high}


if __name__ == "__main__":
    matches = read(sys.argv[1])
    print(json.dumps({name: line(name, matches) for name in UP}, indent=1))
