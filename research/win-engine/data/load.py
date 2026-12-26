"""Reading the converted matches.

    for m in matches("/mnt/project-files/win-engine-data/cs2"): m.info, m["p"], m.col("hp")
"""
import glob, json, os
import numpy as np


class Match(dict):
    def __init__(self, path, geo=None):
        """path: a raw file. geo: the folder with the derived files, or None."""
        super().__init__(np.load(path))
        self.path, self.info = path, json.loads(str(self["info"]))
        self.cols = {str(c): i for i, c in enumerate(self["p_cols"])}
        if geo:
            self.update(np.load(geo))

    def col(self, name):
        """One player column, F x 10."""
        return self["p"][..., self.cols[name]]

    def alive(self):
        return self["p"][..., 0] > 0

    def t_wins(self):
        """The label: 1 if T won the round, for every moment."""
        return self["r_t_win"][self["f_round"]]

    def smokes_up(self):
        """F x S: which rows of `s` are up at each moment."""
        s, t = self["s"], self["f_tick"][:, None]
        return (s[None, :, 0] == self["f_round"][:, None]) & (s[None, :, 1] <= t) & (t < s[None, :, 2])

    def last_seen(self):
        """What each team knows of each enemy: F x 10 x 4, last spotted x, y, z and seconds since (999 if never)."""
        F, pos, spot = len(self["p"]), self["p"][..., 5:8], self["spot"]
        now = np.concatenate([(spot & 1).any(2), (spot & 2).any(1)], 1)
        out = np.zeros((F, 10, 4), np.float32)
        out[..., 3] = 999
        for f in range(F):
            if f and self["f_round"][f] == self["f_round"][f - 1]:
                out[f] = out[f - 1]
                k = out[f, :, 3] < 999
                out[f, k, 3] += self["f_sec"][f] - self["f_sec"][f - 1]
            out[f, now[f], :3], out[f, now[f], 3] = pos[f, now[f]], 0
        return out


def matches(folder, geo=None):
    for f in sorted(glob.glob(folder + "/**/*.npz", recursive=True)):
        g = os.path.join(geo, os.path.relpath(f, folder)) if geo else None
        yield Match(f, g if g and os.path.exists(g) else None)
