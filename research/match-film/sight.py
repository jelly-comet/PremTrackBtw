"""Who could see whom: rays through awpy's collision mesh and smoke, written apart from the Rust.

No tree: the triangles near a stretch of play are picked once, then every one is tried.
"""
import functools
from pathlib import Path

import numpy as np
from numba import njit

SIDE, UP = 53.0, 37.0
SMOKE_RADIUS = 140.0


@njit(cache=True)
def _blocked(a, b, corner, edge1, edge2):
    way = b - a
    for i in range(len(corner)):
        px = way[1] * edge2[i, 2] - way[2] * edge2[i, 1]
        py = way[2] * edge2[i, 0] - way[0] * edge2[i, 2]
        pz = way[0] * edge2[i, 1] - way[1] * edge2[i, 0]
        det = edge1[i, 0] * px + edge1[i, 1] * py + edge1[i, 2] * pz
        if abs(det) < 1e-9:
            continue
        sx, sy, sz = a[0] - corner[i, 0], a[1] - corner[i, 1], a[2] - corner[i, 2]
        u = (sx * px + sy * py + sz * pz) / det
        if u < 0.0 or u > 1.0:
            continue
        qx = sy * edge1[i, 2] - sz * edge1[i, 1]
        qy = sz * edge1[i, 0] - sx * edge1[i, 2]
        qz = sx * edge1[i, 1] - sy * edge1[i, 0]
        v = (way[0] * qx + way[1] * qy + way[2] * qz) / det
        if v < 0.0 or u + v > 1.0:
            continue
        if 0.0 < (edge2[i, 0] * qx + edge2[i, 1] * qy + edge2[i, 2] * qz) / det < 1.0:
            return True
    return False


class Sight:
    def __init__(self, facts, maps):
        self.facts = facts
        data = (Path(maps) / f"{facts.map}.mesh").read_bytes()
        assert data[:4] == b"AWMH"
        points, triangles = np.frombuffer(data, "<u4", 2, 8)
        vertices = np.frombuffer(data, "<f4", 3 * points, 16).reshape(-1, 3).astype(np.float64)
        corners = np.frombuffer(data, "<u4", 3 * triangles, 16 + 12 * int(points)).reshape(-1, 3)
        self.mesh = vertices[corners]
        self.low, self.high = self.mesh.min(1), self.mesh.max(1)
        self.near, self.box = None, None
        # The slow questions are asked of the same moments again and again.
        self.seen_by = functools.lru_cache(100_000)(self.seen_by)
        self.opened = functools.lru_cache(10_000)(self.opened)
        self.line = functools.lru_cache(200_000)(self.line)

    def _triangles(self, a, b):
        """Those that could be between two points, kept for the next rays nearby."""
        low, high = np.minimum(a, b), np.maximum(a, b)
        if self.box is None or (low < self.box[0]).any() or (high > self.box[1]).any():
            self.box = low - 200, high + 200
            some = self.mesh[(self.low <= self.box[1]).all(1) & (self.high >= self.box[0]).all(1)]
            self.near = [np.ascontiguousarray(x) for x in (some[:, 0], some[:, 1] - some[:, 0], some[:, 2] - some[:, 0])]
        return self.near

    def eye(self, tick, who, share=1.0):
        feet, duck = self.facts.feet(tick, who), self.facts.get("duck", tick, who) or 0.0
        return None if feet is None else feet + [0, 0, share * (64.0 - 18.0 * duck)]

    def line(self, tick, a, b):
        """A clear line from a's eyes to b's eyes or chest."""
        return self.clear(tick, (tick, a), (tick, b))

    def clear(self, tick, a, b):
        """The same with each where they were at a tick of their own: `(tick, player)`."""
        start = self.eye(*a)
        smokes = self.facts.smokes(tick)
        for share in (1.0, 0.7):
            end = self.eye(*b, share)
            if start is None or end is None:
                return False
            if not any(self._through(start, end, s) for s in smokes) and not _blocked(start, end, *self._triangles(start, end)):
                return True
        return False

    @staticmethod
    def _through(a, b, middle):
        way = b - a
        share = np.clip(np.dot(middle - a, way) / max(np.dot(way, way), 1e-6), 0, 1)
        return np.linalg.norm(a + share * way - middle) <= SMOKE_RADIUS

    def aim(self, tick, who, at):
        """Degrees from the view to the other's head, and whether it is on the screen."""
        way = self.eye(tick, at) - self.eye(tick, who)
        yaw, pitch = np.degrees(np.arctan2(way[1], way[0])), -np.degrees(np.arctan2(way[2], np.hypot(way[0], way[1])))
        mine = self.facts.get("yaw", tick, who), (self.facts.get("pitch", tick, who) + 180) % 360 - 180
        look = lambda yaw, pitch: np.array([np.cos(pitch) * np.cos(yaw), np.cos(pitch) * np.sin(yaw), -np.sin(pitch)])
        cos = np.dot(look(*np.radians(mine)), look(*np.radians((yaw, pitch))))
        aside = abs((mine[0] - yaw + 180) % 360 - 180)
        return float(np.degrees(np.arccos(np.clip(cos, -1, 1)))), bool(aside <= SIDE and abs(mine[1] - pitch) <= UP)

    def seen_by(self, tick, who):
        side = self.facts.side(self.facts.round_at(tick), who)
        return {e for e in self.facts.living(tick, 5 - side) if self.aim(tick, e, who)[1] and self.line(tick, e, who)}

    def opened(self, a, b, before, longest=1920):
        """When the line that was open just before `before` opened: shut for a second is a new one."""
        first, tick = None, before - 1
        while tick > before - longest and (first or before) - tick <= 64:
            if self.line(tick, a, b):
                first = tick
            tick -= 1
        return first

    def across(self, tick, a, b):
        """How fast `a` goes across the view of `b`, either way."""
        way = (self.facts.feet(tick, b) - self.facts.feet(tick, a))[:2]
        v = self.facts.velocity(tick, a)
        return abs(v[0] * way[1] - v[1] * way[0]) / max(np.hypot(*way), 1.0)

    def who_opened(self, a, b, opened, back=16):
        """Whose steps opened the line: does it open with only one of them moved from a quarter second before?
        `(a's alone, b's alone)`."""
        then = opened - back
        return self.clear(opened, (opened, a), (then, b)), self.clear(opened, (then, a), (opened, b))
