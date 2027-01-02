"""Asks of every picture of a film what its camera can see, apart from the Rust that placed it.

    python -I check_camera.py DEMO FILM.json --maps FOLDER --cache FOLDER

Counted: pictures from inside a wall, from inside a smoke or with smoke before the hero (it is drawn thin
there, so that they can be seen; look at one), the living hero out of sight or out of the
picture (stretches of three and more), and kills of the hero's enemies, or the hero's own death in the
mistake, that no picture near them shows. "aside" counts pictures of somebody else while the hero is out of
sight, which is how the film shows an enemy who waits.
"""
import argparse
import json
import sys
from pathlib import Path

import numpy as np
from numba import njit

sys.path.insert(0, str(Path(__file__).resolve().parent))
from demo_facts import Facts  # noqa: E402
from sight import SMOKE_RADIUS, Sight  # noqa: E402

WIDTH, HEIGHT = 1920, 1080
# A picture this near a kill, in seconds, shows it: before the fall or just after.
NEAR = 0.35


LEAF = 4


class Tree:
    """Boxes in boxes round the map's triangles, so that a ray asks only a few of them."""

    def __init__(self, mesh):
        low, high, middle = mesh.min(1), mesh.max(1), mesh.mean(1)
        order, boxes, spans, stack = np.arange(len(mesh)), [], [], [(0, len(mesh), -1)]
        after = []
        while stack:
            first, last, parent = stack.pop()
            here = len(boxes)
            some = order[first:last]
            boxes.append((*low[some].min(0), *high[some].max(0)))
            spans.append((first, last if last - first <= LEAF else first))
            after.append(0)
            if last - first > LEAF:
                axis = np.ptp(middle[some], 0).argmax()
                order[first:last] = some[np.argsort(middle[some, axis], kind="stable")]
                half = (first + last) // 2
                stack += [(half, last, here), (first, half, here)]
        # Boxes stand in the order they are asked in: where to go on when one is missed.
        size = [1] * len(boxes)
        stack = []
        for i in range(len(boxes) - 1, -1, -1):
            if spans[i][1] == spans[i][0]:
                left, right = stack.pop(), stack.pop()
                size[i] = 1 + size[left] + size[right]
            stack.append(i)
        self.boxes, self.spans = np.array(boxes), np.array(spans, np.int64)
        self.next = np.arange(len(boxes)) + np.array(size)
        kept = mesh[order]
        self.corner, self.edge1, self.edge2 = (np.ascontiguousarray(x) for x in (kept[:, 0], kept[:, 1] - kept[:, 0], kept[:, 2] - kept[:, 0]))

    def ray(self, eye, way, longest):
        return _ray(eye, way, longest, self.boxes, self.spans, self.next, self.corner, self.edge1, self.edge2)

    def clear(self, a, b):
        return self.ray(a, b - a, 1.0) == 0

    def backs(self, eye, every):
        """Of the walls seen each way, how many show their front and how many their back."""
        sides = [self.ray(eye, way, 1e5) for way in every]
        return sides.count(1), sides.count(-1)


@njit(cache=True)
def _ray(eye, way, longest, boxes, spans, after, corner, edge1, edge2):
    """The nearest wall within `longest` times the way: 1 for its front, -1 for its back, 0 for none."""
    best, side, node = longest, 0, 0
    while node < len(boxes):
        near, far = 0.0, best
        for k in range(3):
            if abs(way[k]) < 1e-12:
                if eye[k] < boxes[node, k] or eye[k] > boxes[node, k + 3]:
                    far = -1.0
                continue
            a, b = (boxes[node, k] - eye[k]) / way[k], (boxes[node, k + 3] - eye[k]) / way[k]
            near, far = max(near, min(a, b)), min(far, max(a, b))
        if near > far + 1e-9:
            node = after[node]
            continue
        for i in range(spans[node, 0], spans[node, 1]):
            e1, e2 = edge1[i], edge2[i]
            nx, ny, nz = e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]
            facing = nx * way[0] + ny * way[1] + nz * way[2]
            if abs(facing) < 1e-12:
                continue
            sx, sy, sz = eye[0] - corner[i, 0], eye[1] - corner[i, 1], eye[2] - corner[i, 2]
            t = -(nx * sx + ny * sy + nz * sz) / facing
            if t <= 0.0 or t >= best:
                continue
            # Cramer, with the way crossed with where the ray starts.
            qx, qy, qz = way[1] * sz - way[2] * sy, way[2] * sx - way[0] * sz, way[0] * sy - way[1] * sx
            u = (e2[0] * qx + e2[1] * qy + e2[2] * qz) / facing
            v = -(e1[0] * qx + e1[1] * qy + e1[2] * qz) / facing
            if u >= 0.0 and v >= 0.0 and u + v <= 1.0:
                best, side = t, (1 if facing < 0.0 else -1)
        node += 1
    return side


def ways(count=48):
    n = np.arange(count) + 0.5
    up, turn = 1 - 2 * n / count, n * 2.399963
    flat = np.sqrt(1 - up * up)
    return np.stack([flat * np.cos(turn), flat * np.sin(turn), up], 1)


class Camera:
    def __init__(self, picture, shape):
        c = picture["camera"]
        self.eye, target = np.array(c["eye"]), np.array(c["target"])
        self.ahead = (target - self.eye) / np.linalg.norm(target - self.eye)
        self.right = np.cross(self.ahead, [0.0, 0.0, 1.0])
        self.right /= np.linalg.norm(self.right)
        self.up = np.cross(self.right, self.ahead)
        self.tall = np.tan(np.radians(c["fov"]) / 2)
        self.wide = self.tall * shape

    def frames(self, at):
        way = at - self.eye
        depth = way @ self.ahead
        return depth > 1 and abs(way @ self.right) <= depth * self.wide and abs(way @ self.up) <= depth * self.tall

    def sees(self, tree, player):
        """Any of head, chest and hips in the picture with nothing solid before it."""
        feet, height = np.array(player["at"]), 1 - 0.28 * player["crouch"]
        for up in (62.0, 46.0, 32.0):
            at = feet + [0, 0, up * height]
            if self.frames(at) and tree.clear(self.eye, at):
                return True
        return False


def check(facts, tree, film, shape):
    hero, frames = film["plan"]["hero"], film["frames"]
    scenes = film["plan"]["scenes"]
    out, notes = dict(pictures=len(frames), wall=0, smoke=0, through_smoke=0, aside=0, hidden=0, longest_hidden=0, kills=0, kills_missed=0, deaths=0, deaths_missed=0), []
    every, run = ways(), 0
    cameras = [Camera(f, shape) for f in frames]
    part = lambda n: next((s for s in scenes if s["start"] <= n / film["fps"] < s["end"]), scenes[-1])
    fallen_until, was_aside = 0, False
    for n, (f, c) in enumerate(zip(frames, cameras)):
        gone = {p["player"] for p in frames[n - 1]["players"]} - {p["player"] for p in f["players"]} if n else set()
        if gone and was_aside and frames[n - 1]["round"] == f["round"]:
            fallen_until = n + film["fps"]
        front, back = tree.backs(c.eye, every)
        if back * 20 > (front + back) * 9:
            out["wall"] += 1
            notes.append(f"wall at {n / 30:.2f} s: {back} backs, {front} fronts")
        # The game's smoke is not a ball to its edge: well inside only.
        smokes = facts.smokes(f["tick"])
        if any(np.linalg.norm(c.eye - s) < SMOKE_RADIUS * 0.85 for s in smokes):
            out["smoke"] += 1
            notes.append(f"smoke at {n / 30:.2f} s")
        me = next((p for p in f["players"] if p["player"] == hero), None)
        if me and any(Sight._through(c.eye, np.array(me["at"]) + [0, 0, 46.0], s) for s in smokes):
            if not out["through_smoke"]:
                notes.append(f"through smoke first at {n / 30:.2f} s")
            out["through_smoke"] += 1
        # A shot of somebody else, on purpose: the enemy who waits, before they and the hero meet.
        aside = any(p["player"] != hero and np.linalg.norm(np.array(p["at"]) - c.eye) < 700 and c.sees(tree, p) for p in f["players"])
        aside = n < fallen_until or aside
        was_aside = aside
        out["aside"] += bool(me and aside and not c.sees(tree, me))
        if me and not aside and not c.sees(tree, me):
            run += 1
            out["longest_hidden"] = max(out["longest_hidden"], run)
            out["hidden"] += 3 if run == 3 else run > 3
        else:
            if run >= 3:
                notes.append(f"hidden for {run} pictures up to {n / 30:.2f} s ({part(n - 1)['part']}, {'out of the picture' if not cameras[n - 1].frames(np.array(hero_at) + [0, 0, 46.0]) else 'behind something'})")
            run = 0
        hero_at = me and me["at"]
    # Every passage of a kill through the film: the picture where the tick is first reached.
    for n in range(1, len(frames)):
        a, b = frames[n - 1], frames[n]
        if a["round"] != b["round"] or not 0 < b["tick"] - a["tick"] < 64:
            continue
        for d in facts.deaths:
            if not a["tick"] < d["tick"] <= b["tick"]:
                continue
            mine, died = d["killer"] == hero, d["victim"] == hero
            what = part(n)["part"]
            if not (mine or died) or (mine and what == "Mistake"):
                continue
            kind = "kills" if mine else "deaths"
            out[kind] += 1
            reach = int(NEAR * film["fps"])
            seen = False
            for m in range(max(n - reach, 0), n):
                fallen = next((p for p in frames[m]["players"] if p["player"] == d["victim"]), None)
                seen |= bool(fallen and frames[m]["round"] == b["round"] and cameras[m].sees(tree, fallen))
            if not seen:
                out[f"{kind}_missed"] += 1
                notes.append(f"{kind[:-1]} not shown at {n / 30:.2f} s ({what})")
    return out, notes


if __name__ == "__main__":
    args = argparse.ArgumentParser()
    args.add_argument("demo")
    args.add_argument("films", nargs="+")
    args.add_argument("--maps", required=True)
    args.add_argument("--cache", required=True)
    args.add_argument("--tall", action="store_true")
    args = args.parse_args()
    facts = Facts(args.demo, args.cache)
    tree = Tree(Sight(facts, args.maps).mesh)
    for name in args.films:
        film = json.loads(Path(name).read_text())
        out, notes = check(facts, tree, film, HEIGHT / WIDTH if args.tall else WIDTH / HEIGHT)
        print(json.dumps({"film": Path(name).stem, **out, "notes": notes}))
