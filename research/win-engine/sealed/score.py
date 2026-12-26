"""Scores a frozen engine against the app's formula and its own version without positions.

    python score.py FILES.txt ENGINE_COMMAND > table.md

FILES.txt lists match files, one path per line: ESTA's .json.xz, or CS2
demos turned into .npz by research/win-engine/data/cs2.py. The engine command reads
one snapshot per line and writes one {"full": p, "no_positions": p} per line.
It gets the moments of all matches in random order, without outcomes.

Sealed files are refused unless --open "reason" is given, which first adds a
row to openings.md. Only the table is printed.
"""
import argparse
import datetime
import os
import subprocess
import sys
import tempfile
from multiprocessing import Pool

import numpy as np
import orjson

from snapshots import cs2, esta, off_limits

HERE = os.path.dirname(os.path.abspath(__file__))
RESAMPLES = 2000
LOW, HIGH = 1e-4, 1 - 1e-4


def app_formula(t, ct, planted):
    """t_win_probability in crates/analysis/src/impact.rs."""
    lead, down = (t - ct).astype(float), planted.astype(float)
    p = 1 / (1 + np.exp(-(-0.0517 + 0.4948 * lead + 0.8138 * down + 0.3014 * down * lead + 3.6613 * lead / (t + ct))))
    p[ct == 0] = 1
    p[(t == 0) & (down == 0)] = 0
    return p


def read(path):
    """One match, with its snapshots already as JSON lines."""
    series, states = (cs2 if path.endswith(".npz") else esta)(path)
    return series, [orjson.dumps(s[0]) for s in states], np.array([s[1:] for s in states], float).reshape(-1, 5)


def loss(p, y):
    p = p.clip(LOW, HIGH)
    return -(y * np.log(p) + (1 - y) * np.log(1 - p))


def auc(p, y):
    """The chance that a won moment is rated above a lost one; ties count half."""
    _, inverse, count = np.unique(p, return_inverse=True, return_counts=True)
    rank = (np.cumsum(count) - (count - 1) / 2)[inverse]
    won = y.sum()
    return (rank[y == 1].sum() - won * (won + 1) / 2) / (won * (len(y) - won))


def calibration(p, y, bins=15):
    b = np.minimum((p * bins).astype(int), bins - 1)
    return sum(abs(y[b == i].mean() - p[b == i].mean()) * (b == i).mean() for i in range(bins) if (b == i).any())


def resampled(value, keep, series, draws):
    """The mean of `value` over the kept moments, and its 95% range over whole series."""
    n = draws.shape[1]
    total, count = np.bincount(series, value * keep, n), np.bincount(series, keep, n)
    means = total[draws].sum(1) / count[draws].sum(1)
    return total.sum() / count.sum(), *np.percentile(means, [2.5, 97.5])


def table(p, y, five, series):
    draws = np.random.default_rng(0).integers(0, series.max() + 1, (RESAMPLES, series.max() + 1))
    out = ["| Forecast | Log loss | AUC | Calibration error | 5v5, bomb not down: log loss | AUC |", "| --- | --- | --- | --- | --- | --- |"]
    for name, q in p.items():
        out.append(f"| {name} | {loss(q, y).mean():.4f} | {auc(q, y):.4f} | {calibration(q, y):.4f} | "
                   f"{loss(q[five], y[five]).mean():.4f} | {auc(q[five], y[five]):.4f} |")
    out += ["", "| Gain in log loss (more is better) | All moments (95% range) | 5v5, bomb not down (95% range) |", "| --- | --- | --- |"]
    names = list(p)
    for a, b in ((names[0], names[2]), (names[0], names[1]), (names[1], names[2])):
        gain = loss(p[a], y) - loss(p[b], y)
        cells = ["%.4f (%.4f to %.4f)" % resampled(gain, keep, series, draws) for keep in (np.ones(len(y)), five.astype(float))]
        out.append(f"| {b} over {a[0].lower() + a[1:]} | {cells[0]} | {cells[1]} |")
    return "\n".join(out)


def main():
    args = argparse.ArgumentParser()
    args.add_argument("files")
    args.add_argument("engine", help="shell command; empty scores the formula against itself")
    args.add_argument("--open", metavar="REASON", help="allow sealed files, and log it")
    args.add_argument("--set", default="", help="name of the set, for the log")
    args.add_argument("--commit", default="", help="commit of the frozen engine, for the log")
    a = args.parse_args()
    paths = open(a.files).read().split()
    sealed = [f for f in paths if off_limits(f)]
    if sealed and not a.open:
        sys.exit(f"{len(sealed)} of {len(paths)} files are sealed. Nothing was opened.")
    if sealed:
        if not a.commit or not a.set:
            sys.exit("Opening sealed files needs --set and --commit.")
        now = datetime.datetime.now(datetime.timezone.utc)
        with open(os.path.join(HERE, "openings.md"), "a") as log:
            log.write(f"| {now:%Y-%m-%d %H:%M} | {a.set}, {len(sealed)} maps | {a.commit} | {a.open} |\n")

    with Pool() as pool:
        matches = [m for m in pool.imap(read, paths) if m[1]]
    ids = {s: i for i, s in enumerate(dict.fromkeys(m[0] for m in matches))}
    lines = [line for m in matches for line in m[1]]
    facts = np.concatenate([m[2] for m in matches])
    series = np.repeat([ids[m[0]] for m in matches], [len(m[1]) for m in matches])
    y, t, ct, planted = facts[:, 0], facts[:, 1], facts[:, 2], facts[:, 3]
    formula = app_formula(t, ct, planted)

    order = np.random.default_rng(1).permutation(len(lines))
    full, plain = formula, formula
    if a.engine:
        with tempfile.TemporaryFile() as given:
            given.write(b"\n".join(lines[i] for i in order) + b"\n")
            given.seek(0)
            run = subprocess.run(a.engine, shell=True, stdin=given, stdout=subprocess.PIPE, check=True)
        answers = [orjson.loads(x) for x in run.stdout.splitlines()]
        if len(answers) != len(lines):
            sys.exit(f"The engine answered {len(answers)} of {len(lines)} moments.")
        full, plain = np.empty(len(lines)), np.empty(len(lines))
        full[order] = [x["full"] for x in answers]
        plain[order] = [x["no_positions"] for x in answers]
        if not (np.isfinite(full).all() and np.isfinite(plain).all()):
            sys.exit("The engine gave something that is not a number.")

    rounds = sum(len(np.unique(m[2][:, 4])) for m in matches)
    print(f"{len(matches)} maps from {len(ids)} series, {rounds} rounds, {len(lines)} moments.\n")
    print(table({"App's formula today": formula, "Engine without positions": plain, "Engine": full},
                y, (t == 5) & (ct == 5) & (planted == 0), series))


if __name__ == "__main__":
    main()
