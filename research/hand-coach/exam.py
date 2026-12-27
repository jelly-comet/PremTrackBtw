"""Judges the hand's numbers by EXAM.md, from what crates/analysis/examples/hand_exam.rs prints.

    python exam.py DIR [DIR_WHOSE_PLAYERS_DONT_COUNT]     # one .jsonl per match in each
"""
import glob, json, os, sys

import numpy as np

UP = {"fast": -1, "prompt": 1, "wait": -1, "late": -1, "low": -1, "miss": -1, "uneven": -1, "climb": -1}


def read(folder):
    return [[json.loads(l) for l in open(f)] for f in sorted(glob.glob(os.path.join(folder, "*.jsonl")))]


def judge(name, matches, known, rng):
    seats = []   # match, rating, events, weights
    for m, players in enumerate(matches):
        for p in players:
            if p["rating"] and p["mouse"] is not False and p["player"] not in known and p[name]:
                e = np.array(p[name], float).reshape(len(p[name]), -1)
                seats.append((m, p["rating"] / 5000, e[:, 0], e[:, 1] if e.shape[1] > 1 else np.ones(len(e))))
    mean = np.array([np.average(x, weights=w) for _, _, x, w in seats])
    n, r, m = np.array([w.sum() for *_, w in seats]), np.array([s[1] for s in seats]), np.array([s[0] for s in seats])
    parts = np.array([[(n * v)[m == i].sum() for v in (1, r, mean, r * mean, r * r)] for i in range(len(matches))])
    slope = lambda s: (s[3] - s[1] * s[2] / s[0]) / (s[4] - s[1] ** 2 / s[0])
    drawn = [slope(parts[rng.integers(len(parts), size=len(parts))].sum(0)) for _ in range(4000)]
    low, high = np.percentile(drawn, [2.5, 97.5])
    halves = []
    for _ in range(100):
        a = []
        for _, _, x, w in seats:
            if len(x) >= 6:
                i = rng.permutation(len(x))
                a.append([np.average(x[h], weights=w[h]) for h in (i[::2], i[1::2])] + [w.sum()])
        a = np.array(a)
        c = np.cov(a[:, 0], a[:, 1], aweights=a[:, 2])
        halves.append(c[0, 1] / np.sqrt(c[0, 0] * c[1, 1]))
    half = np.mean(halves)
    # The halves are half of a match of those with enough events; ten matches of an average player are this many times that.
    k = 10 * n.mean() / (a[:, 2].mean() / 2)
    ten = k * half / (1 + (k - 1) * half)
    s = slope(parts.sum(0))
    ok = ten >= 0.7 and (low > 0 if UP[name] > 0 else high < 0)
    return dict(players=len(seats), events=sum(len(x) for *_, x, _ in seats), mean=np.average(mean, weights=n), half=half, ten=ten, slope=s, low=low, high=high, passed=ok)


if __name__ == "__main__":
    matches = read(sys.argv[1])
    known = {p["player"] for players in (read(sys.argv[2]) if sys.argv[2:] else []) for p in players}
    print(f"{len(matches)} matches, {sum(p['rating'] is not None for m in matches for p in m)} rated player-matches\n")
    print("| Number | Players | Events | Mean | Half a match | Ten matches | Per 5,000 points | 95% range | |\n| --- | --- | --- | --- | --- | --- | --- | --- | --- |")
    for name in UP:
        j = judge(name, matches, known, np.random.default_rng(1))
        print(f"| `{name}` | {j['players']} | {j['events']} | {j['mean']:.3f} | {j['half']:.2f} | {j['ten']:.2f} | {j['slope']:+.4f} | {j['low']:+.4f} to {j['high']:+.4f} | {'passes' if j['passed'] else 'fails'} |")
