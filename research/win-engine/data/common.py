"""What every converter shares: the columns, the seal check and the file writer. See FORMAT.md."""
import hashlib, json, os, sys
import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "sealed"))
from sealed import is_sealed  # noqa: E402

FORMAT = 1
EVERY = 0.5  # seconds between moments
P_COLS = ("hp armor helmet kit eq x y z yaw pitch vx vy primary active smoke flash he fire bomb blind scoped "
          "defusing planting duck").split()
K_COLS = "round tick killer victim headshot wallbang smoke kx ky kz vx vy vz".split()
P = {c: i for i, c in enumerate(P_COLS)}
REASON = {"t_kill": 1, "ct_kill": 2, "bomb": 3, "defuse": 4, "time": 5}


def refuse_sealed(path, allow=False, **known):
    """Stops on a sealed match. Only the thread that holds the sealed matches passes allow."""
    if not allow and is_sealed(path, **known):
        raise PermissionError(f"sealed: {path}")


def hash_id(x):
    return hashlib.sha1(str(x).encode()).hexdigest()[:12]


def save(path, info, rounds, frames, players, smokes, fires, kills, names, teams):
    """rounds: list of dicts, one per round; frames: dict of f_ arrays; players: F x 10 x len(P_COLS)."""
    a = {"info": np.array(json.dumps({"format": FORMAT, **info})), "p_cols": np.array(P_COLS), "k_cols": np.array(K_COLS),
         "players": np.array(names or [""]), "teams": np.array(teams or [""])}
    kinds = {"num": np.int16, "t_win": np.int8, "t_score": np.int8, "ct_score": np.int8, "t_eq": np.int32, "ct_eq": np.int32,
             "reason": np.int8, "site": np.int8, "live_tick": np.int32, "plant_tick": np.int32, "end_tick": np.int32,
             "player": np.int16, "team": np.int8, "bots": np.int8}
    for k, t in kinds.items():
        a["r_" + k] = np.array([r[k] for r in rounds], t)
    a["f_round"] = np.asarray(frames["round"], np.int16)
    a["f_tick"] = np.asarray(frames["tick"], np.int32)
    a["f_sec"] = np.asarray(frames["sec"], np.float32)
    a["f_plant"] = np.asarray(frames["plant"], np.float32)
    a["f_bomb"] = np.asarray(frames["bomb"], np.float32).reshape(-1, 3)
    a["f_bomb_state"] = np.asarray(frames["bomb_state"], np.int8)
    a["p"] = np.asarray(players, np.float32)
    a["spot"] = np.asarray(frames["spot"], np.uint8)
    a["s"] = np.asarray(smokes, np.float32).reshape(-1, 6)
    a["fi"] = np.asarray(fires, np.float32).reshape(-1, 4)
    a["k"] = np.asarray(kills, np.float32).reshape(-1, len(K_COLS))
    os.makedirs(os.path.dirname(path) or ".", exist_ok=True)
    with open(path + ".part", "wb") as f:
        np.savez_compressed(f, **a)
    os.replace(path + ".part", path)
