"""Holds the app's input reader against demoparser2, value by value.

    cargo build --release -p cs2-analysis --example inputs
    python parity.py DEMO...        # .dem or .dem.bz2; needs demoparser2, numpy, pandas

demoparser2 shows one row per player and tick: the last command before the
tick's entities are written. Rows are matched by tick and pawn. Prints, per
demo, the values compared and how many differ, and leaves with 1 if any does.
"""
import bz2, functools, operator, os, subprocess, sys, tempfile

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
TOOL = os.path.join(HERE, "../../target/release/examples/inputs")
NAMES = """viewangle_x viewangle_y viewangle_z mouse_dx mouse_dy buttonstate_1 buttonstate_2 buttonstate_3
forward_move left_move impulse weapon_select left_hand_desired consumed_server_angle_changes""".split()
STEP = "when button pressed analog_forward analog_left pitch_delta yaw_delta".split()
MOMENT = "player_tick_count player_tick_fraction render_tick_count render_tick_fraction x y z".split()


def ours(path, tmp):
    print("  " + subprocess.run([TOOL, path, tmp], check=True, capture_output=True, text=True).stdout.strip())
    load = lambda n, w: np.fromfile(f"{tmp}/{n}.f64").reshape(-1, w)
    return load("commands", 22), load("steps", 7), load("moments", 7)


def check(path):
    from demoparser2 import DemoParser

    with tempfile.TemporaryDirectory() as tmp:
        if path.endswith(".bz2"):
            plain = f"{tmp}/demo.dem"
            open(plain, "wb").write(bz2.open(path).read())
            path = plain
        c, steps, moments = ours(path, tmp)
        if not len(c):
            print("  no input data")
            return 0, 0
        cols = ["usercmd_" + n for n in NAMES]
        df = DemoParser(path).parse_ticks(cols + ["usercmd_input_history", "usercmd_subtick_moves", "CCSPlayerController.m_hPlayerPawn"])
    df = df[df["usercmd_mouse_dx"].notna()]
    tick, pawn = df["tick"].to_numpy(), df["CCSPlayerController.m_hPlayerPawn"].to_numpy().astype(np.int64) & 0x3FFF
    # A player's pawn can stay blank for part of a match: it is the one they have later.
    known = dict(zip(df["steamid"][pawn != 0x3FFF], pawn[pawn != 0x3FFF]))
    pawn = np.where(pawn == 0x3FFF, [known.get(s, 0x3FFF) for s in df["steamid"]], pawn)
    at_step, at_moment = np.cumsum(c[:, 20]) - c[:, 20], np.cumsum(c[:, 21]) - c[:, 21]
    # The last of our commands per pawn up to each tick.
    key = c[:, 16].astype(np.int64) << 32 | c[:, 1].astype(np.int64)
    order = np.argsort(key, kind="stable")
    want = pawn << 32 | tick
    found = np.searchsorted(key[order], want, "right") - 1
    row = order[found]
    ok = (found >= 0) & (c[row, 16] == pawn)
    lost = int((~ok).sum())
    row, d = row[ok], df[ok]
    values = differ = 0
    for i, n in enumerate(NAMES):
        a, b = c[row, 2 + i], d["usercmd_" + n].to_numpy().astype(np.float64)
        if n.startswith("buttonstate"):
            b = np.nan_to_num(b)  # demoparser2 shows no value for a command without buttons
        bad = int((a != b).sum())
        values, differ = values + len(a), differ + bad
        if bad:
            print(f"  {n}: {bad} of {len(a)} differ")
    for name, fields, table, at, n in (("usercmd_subtick_moves", STEP, steps, at_step, c[:, 20]), ("usercmd_input_history", MOMENT, moments, at_moment, c[:, 21])):
        theirs = d[name].to_list()
        if name == "usercmd_subtick_moves":
            # A command that clears the list leaves demoparser2 0.42.2 showing the list before it.
            # Take that as known where our list is empty, and count how often a list fits the
            # command's own changed buttons, which both readers agree on.
            changed = c[row, 8].astype(np.int64)
            union = np.array([functools.reduce(operator.or_, (int(e["button"]) for e in x), 0) for x in theirs], np.int64)
            mine = np.array([functools.reduce(operator.or_, map(int, steps[int(a) : int(a + m), 1]), 0) for a, m in zip(at[row], n[row])], np.int64)
            stale = (n[row] == 0) & (np.array([len(x) for x in theirs]) > 0)
            fit = lambda u: f"{((u & changed) == changed).mean():.4%} hold every changed button, {((u != 0) & (changed == 0)).sum()} name a button when none changed"
            print(f"  {stale.sum()} lists kept after being cleared. Theirs: {fit(union)}. Ours: {fit(mine)}")
            theirs = [[] if s else x for x, s in zip(theirs, stale)]
        sizes = np.array([len(x) for x in theirs])
        same = sizes == n[row]
        bad = int((~same).sum())
        flat = np.array([[e[f] for f in fields] for x, s in zip(theirs, same) if s for e in x], float).reshape(-1, len(fields))
        rows = np.concatenate([np.arange(int(at[r]), int(at[r] + n[r])) for r, s in zip(row, same) if s] or [[]]).astype(int)
        wrong = int((flat != table[rows]).sum())
        values, differ = values + flat.size + len(same), differ + wrong + bad
        if wrong or bad:
            print(f"  {name}: {bad} lists of another length, {wrong} of {flat.size} values differ")
    print(f"  {len(d)} player ticks, {values} values, {differ} differ, {lost} ticks without a command of ours")
    return values, differ + lost


if __name__ == "__main__":
    total = bad = 0
    for path in sys.argv[1:]:
        print(os.path.basename(path), flush=True)
        v, b = check(path)
        total, bad = total + v, bad + b
    print(f"{total} values, {bad} differ")
    sys.exit(bad > 0)
