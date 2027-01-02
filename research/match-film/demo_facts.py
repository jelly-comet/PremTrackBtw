"""What a demo says, read with demoparser2: the checker's own source of truth.

Shares nothing with the Rust it checks. `Facts(demo, cache)` parses once and
keeps the arrays in `cache`; everything is indexed by tick and player.
"""
import functools
import hashlib
import pickle
import re
from pathlib import Path

import numpy as np

VERSION = 7
CT, T = 3, 2
PAWN = "CCSPlayerPawn"
RULES = "CCSGameRulesProxy.CCSGameRules"
PROPS = {
    "X": "x", "Y": "y", "Z": "z", "pitch": "pitch", "yaw": "yaw", "health": "health", "is_alive": "alive",
    "team_num": "team", "duck_amount": "duck", "flash_duration": "flash",
    "active_weapon_name": "weapon", "last_place_name": "place",
    f"{RULES}.m_iRoundTime": "round_time", f"{RULES}.m_fRoundStartTime": "round_start", "game_time": "time",
}
NAMED = ("weapon", "place")
EVENTS = [
    "round_freeze_end", "round_end", "player_death", "player_hurt", "player_blind", "weapon_fire", "smokegrenade_detonate",
    "smokegrenade_expired", "bomb_planted", "bomb_defused", "bomb_exploded", "bomb_begindefuse", "item_pickup",
]

# A weapon's names in the demo's inventory and events, and the one used here.
ITEM = {
    "usps": "usp_silencer", "p2000": "hkp2000", "glock18": "glock", "ak47": "ak47", "ssg08": "ssg08", "deserteagle": "deagle",
    "m4a4": "m4a1", "m4a1s": "m4a1_silencer", "galilar": "galilar", "tec9": "tec9", "fiveseven": "fiveseven", "mac10": "mac10",
    "sg553": "sg556", "dualberettas": "elite", "cz75auto": "cz75a", "r8revolver": "revolver", "ump45": "ump45", "ppbizon": "bizon",
    "mp5sd": "mp5sd", "mag7": "mag7", "sawedoff": "sawedoff", "xm1014": "xm1014", "flashbang": "flashbang", "smokegrenade": "smokegrenade",
    "highexplosivegrenade": "hegrenade", "molotov": "molotov", "incendiarygrenade": "incgrenade", "decoygrenade": "decoy", "c4explosive": "c4",
    "zeusx27": "taser",
}
# Named the same everywhere.
SAME = {"awp", "aug", "famas", "mp7", "mp9", "p90", "p250", "nova", "negev", "m249", "g3sg1", "scar20", "inferno", "hegrenade"}
KNIFE = re.compile(r"knife|bayonet|karambit|daggers|kukri|talon|falchion")


def short(name):
    """One name for a weapon however the demo spells it; every knife is "knife"."""
    if not isinstance(name, str) or not name:
        return ""
    name = name.lower().removeprefix("weapon_")
    if KNIFE.search(name):
        return "knife"
    if name in SAME or name in ITEM.values():
        return name
    plain = ITEM.get(re.sub(r"[^a-z0-9]", "", name))
    if plain:
        return plain
    # A platform's own skins: "AK47_TXZ16".
    parts = name.split("_")
    cuts = ("_".join(parts[:n]) for n in range(len(parts) - 1, 0, -1))
    return next((cut for cut in cuts if cut in SAME or cut in ITEM.values()), name)


def _read(path):
    from demoparser2 import DemoParser

    parser = DemoParser(str(path))
    out = {"map": parser.parse_header()["map_name"], "events": {}}
    for name in EVENTS:
        try:
            table = parser.parse_event(name, other=["total_rounds_played", "is_warmup_period"])
            out["events"][name] = table.to_dict("records") if hasattr(table, "to_dict") else []
        except Exception as why:  # An event that never happened is not an error.
            if "not" not in str(why).lower():
                raise
            out["events"][name] = []
    table = parser.parse_ticks(list(PROPS))
    ids = sorted({int(i) for i in table.steamid.dropna().unique()})
    ticks = np.unique(table.tick.to_numpy())
    row = np.searchsorted(ticks, table.tick.to_numpy())
    column = np.searchsorted(ids, table.steamid.fillna(0).to_numpy(dtype=np.uint64))
    keep = table.steamid.notna().to_numpy() & np.isin(table.steamid.fillna(0).to_numpy(dtype=np.uint64), np.array(ids, dtype=np.uint64))
    out.update(ids=ids, ticks=ticks, grid={}, words={})
    standing = (table["health"].fillna(0) > 0).to_numpy()
    for prop, name in PROPS.items():
        values = table[prop]
        grid = np.full((len(ticks), len(ids)), np.nan, np.float32)
        if name in NAMED:
            codes, words = values.factorize()
            out["words"][name] = [str(w) for w in words]
            values = codes
        else:
            values = values.astype(np.float64).to_numpy() if name in ("time", "round_start") else values.astype(np.float32).to_numpy()
        if name in ("time", "round_start"):
            grid = grid.astype(np.float64)
        # Who took over a bot is there twice: the living one counts.
        for some in (keep & ~standing, keep & standing):
            grid[row[some], column[some]] = values[some]
        out["grid"][name] = grid
    out["names"] = sorted({str(n) for n in table.name.dropna().unique()})
    deaths = [e["tick"] for e in out["events"]["player_death"]]
    wanted = sorted({t - back for t in deaths for back in (1, 2, 16, 32, 64, 96, 128, 192, 256, 320)})
    bags = parser.parse_ticks(["inventory"], ticks=[int(t) for t in wanted])
    out["bags"] = {
        (int(t), int(s)): [short(i) for i in items]
        for t, s, items in zip(bags.tick, bags.steamid, bags.inventory) if items is not None and not isinstance(items, float)
    }
    return out


def number(value):
    """A Steam ID out of an event, or None for the world."""
    # A bot's is 0, written as such; the world's is missing.
    try:
        return int(value)
    except (TypeError, ValueError):
        return None


class Round:
    """One counted round: live from `live`, decided at `end`, shown up to `last`."""

    def __init__(self, number, live, end, winner, reason, last):
        self.number, self.live, self.end, self.winner, self.reason, self.last = number, live, end, winner, reason, last
        self.deaths, self.plant, self.exploded, self.defused = [], None, None, None


METRE = 52.5  # Units.


class Facts:
    def __init__(self, path, cache):
        path = Path(path)
        key = hashlib.sha256(f"{VERSION} {path.name} {path.stat().st_size}".encode()).hexdigest()[:16]
        kept = Path(cache) / f"{key}.pickle"
        if kept.exists():
            raw = pickle.loads(kept.read_bytes())
        else:
            raw = _read(path)
            kept.parent.mkdir(parents=True, exist_ok=True)
            kept.write_bytes(pickle.dumps(raw, protocol=5))
        self.map, self.events, self.ids, self.ticks = raw["map"], raw["events"], raw["ids"], raw["ticks"]
        self.grid, self.words, self.names, self.bags = raw["grid"], raw["words"], raw["names"], raw["bags"]
        self.column = {steamid: i for i, steamid in enumerate(self.ids)}
        self.rate = 64.0
        self.deaths = [self._death(e) for e in self.events["player_death"]]
        # Asked for every sentence.
        for asked in ("round_at", "side", "counts", "score", "kills", "clock"):
            setattr(self, asked, functools.lru_cache(None)(getattr(self, asked)))
        self.rounds = self._rounds()
        self.round_at.cache_clear()
        self.hurts = self._hurts()

    def _death(self, e):
        return {
            "tick": int(e["tick"]), "killer": number(e["attacker_steamid"]), "victim": number(e["user_steamid"]),
            "weapon": short(e["weapon"]), "headshot": bool(e["headshot"]),
        }

    def _rounds(self):
        """The rounds that count, by the game's own counter: a restart or a knife round is overwritten by what follows."""
        # Older recordings give the winner as a number.
        side = {"CT": "CT", "T": "T", "3": "CT", "2": "T", "3.0": "CT", "2.0": "T"}
        ends = sorted((int(e["tick"]), side[str(e.get("winner"))], e.get("reason")) for e in self.events["round_end"] if str(e.get("winner")) in side)
        starts = sorted({int(e["tick"]) for e in self.events["round_freeze_end"] if not e.get("is_warmup_period")})
        found = {}
        for i, live in enumerate(starts):
            following = starts[i + 1] if i + 1 < len(starts) else int(self.ticks[-1]) + 1
            end = next((e for e in ends if live < e[0] < following), None)
            if end is None:
                continue
            played = next(e["total_rounds_played"] for e in self.events["round_freeze_end"] if int(e["tick"]) == live)
            found[int(played) + 1] = Round(int(played) + 1, live, end[0], end[1], end[2], following - 1)
        for r in found.values():
            within = lambda t: r.live <= t <= r.last
            r.deaths = [d for d in self.deaths if within(d["tick"])]
            for name, slot in (("bomb_planted", "plant"), ("bomb_exploded", "exploded"), ("bomb_defused", "defused")):
                hit = next((e for e in self.events[name] if within(int(e["tick"]))), None)
                setattr(r, slot, hit and (int(hit["tick"]), number(hit["user_steamid"])))
        return found

    def _hurts(self):
        """Health really taken: a killing blow counts for what was left."""
        out, left, died, last_round = [], {}, {}, None
        for e in sorted(self.events["player_hurt"], key=lambda e: e["tick"]):
            tick, who = int(e["tick"]), number(e["user_steamid"])
            this = self.round_at(tick)
            if this is not last_round:
                left, died, last_round = {}, {}, this
            if left.get(who) == 0 and tick > died.get(who, tick):
                del left[who]  # On as a bot.
            before = left.get(who, 100)
            left[who] = max(int(e["health"]), 0)
            if not left[who]:
                died[who] = tick
            # A fall takes health without an event: only a killing blow is cut to what was left.
            took = int(e["dmg_health"]) if left[who] else min(int(e["dmg_health"]), before)
            out.append({"tick": tick, "by": number(e["attacker_steamid"]), "who": who, "damage": took, "weapon": short(e["weapon"])})
        return out

    # States: the last one at or before a tick.
    def row(self, tick):
        return max(int(np.searchsorted(self.ticks, tick, side="right")) - 1, 0)

    def get(self, name, tick, who):
        if who not in self.column:
            return None
        value = self.grid[name][self.row(tick), self.column[who]]
        if np.isnan(value):
            return None
        return self.words[name][int(value)] if name in NAMED and value >= 0 else (None if name in NAMED else float(value))

    def feet(self, tick, who):
        at = [self.get(axis, tick, who) for axis in "xyz"]
        return None if None in at else np.array(at)

    def team(self, tick, who):
        return self.get("team", tick, who)

    def lives(self, tick, who):
        """Alive once everything at `tick` has happened."""
        r = self.round_at(tick)
        # Who takes over a bot is alive again: only a death since then counts.
        shown = int(self.ticks[self.row(tick)])
        dead = r and any(d["victim"] == who and shown <= d["tick"] <= tick for d in r.deaths)
        return bool(self.get("alive", tick, who)) and not dead

    def side(self, r, who):
        """The side someone plays in a round."""
        row = [self.team(r.live + step, who) for step in (0, 64, 640)]
        return next((t for t in row if t in (T, CT)), None)

    def living(self, tick, team):
        return [i for i in self.ids if self.team(tick, i) == team and self.lives(tick, i)]

    def counts(self, tick, who):
        """Living on the player's side, themselves counted, and against them."""
        side = self.side(self.round_at(tick), who)
        return len(self.living(tick, side)), len(self.living(tick, 5 - side))

    def round_at(self, tick):
        return next((r for r in self.rounds.values() if r.live <= tick <= r.last), None)

    def enemies(self, r, a, b):
        return None not in (a, b) and self.side(r, a) != self.side(r, b)

    def kills(self, r, who, first=None, last=None):
        """Enemies killed before the round was decided."""
        first, last = first or r.live, min(r.end, last if last is not None else r.end)
        return [d for d in r.deaths if d["killer"] == who and first <= d["tick"] <= last and self.enemies(r, who, d["victim"])]

    def fight_began(self, r, shooter, victim, tick):
        """The first and last tick at which the chance before a fight may be asked: right before the first hit, with
        no more than three quarters of a second between two, or else right after what last changed the round."""
        first = tick
        for h in sorted((h for h in self.hurts if h["by"] == shooter and h["who"] == victim and r.live <= h["tick"] <= tick), key=lambda h: -h["tick"]):
            if first - h["tick"] > 0.75 * self.rate:
                break
            first = h["tick"]
        others = [d["tick"] for d in r.deaths if d["tick"] < tick] + ([r.plant[0]] if r.plant and r.plant[0] < tick else [])
        last = max(others, default=0)
        return (last, min(last + 8, tick - 1)) if last >= first - 2 else (max(first - 8, last), first - 1)

    def death_of(self, r, who):
        return next((d for d in r.deaths if d["victim"] == who), None)

    def left_alone(self, r, who):
        """The tick at which a player's last teammate fell, if they were left alone in a round."""
        mates = [d["tick"] for d in r.deaths if d["victim"] != who and self.side(r, d["victim"]) == self.side(r, who)]
        return next((t for t in mates if self.counts(t, who)[0] == 1 and self.lives(t, who)), None)

    def distance(self, tick, a, b):
        a, b = self.feet(tick, a), self.feet(tick, b)
        return None if a is None or b is None else float(np.linalg.norm(a - b))

    def nearest_mate(self, tick, who):
        side = self.side(self.round_at(tick), who)
        away = [(self.distance(tick, who, mate), mate) for mate in self.living(tick, side) if mate != who]
        away = [a for a in away if a[0] is not None]
        return min(away) if away else None

    def came(self, who, tick, death):
        """Metres they came at most, from anywhere in the second before `tick` to a quarter second after it, if they lived."""
        fell = min([d["tick"] for d in self.deaths if d["victim"] == who and d["tick"] > tick] + [death])
        there = self.feet(max(tick, min(tick + 16, fell - 1)), who)
        back = [self.feet(t, who) for t in range(tick - 64, tick + 1)]
        return max((float(np.hypot(*(there - b)[:2])) for b in back if b is not None and there is not None), default=0.0) / METRE

    def went(self, who, other, tick, around=False):
        """Metres from where they were 2 s before, and how much of it towards `other`: as they met, or `around` a corner."""
        before, here, them = self.feet(tick - 128, who), self.feet(tick, who), self.feet(tick, other)
        if before is None or here is None or them is None:
            return 0.0, 0.0
        way = (here - before)[:2]
        along = lambda line: float(np.dot(way, line)) / max(float(np.hypot(*line)), 1.0) / METRE
        return float(np.hypot(*way)) / METRE, max(along((them - here)[:2]), along((them - before)[:2]) if around else -99.0)

    def velocity(self, tick, who):
        """Over the ground, from where they were a tick before and a tick after."""
        a, b, here = self.feet(tick - 1, who), self.feet(tick + 1, who), self.feet(tick, who)
        if here is None:
            return None
        # Dead by the next tick, or not there yet: from the side that is known.
        if b is None or not self.get("alive", tick + 1, who):
            return (here - a)[:2] * self.rate
        return (b - a)[:2] * self.rate / 2 if a is not None else (b - here)[:2] * self.rate

    def speed(self, tick, who):
        v = self.velocity(tick, who)
        return None if v is None else float(np.hypot(*v))

    def score(self, r, who):
        """Rounds won before this one by the player's team and the other."""
        team = [i for i in self.ids if self.side(r, i) == self.side(r, who)]
        own = other = 0
        for n in range(1, r.number):
            earlier = self.rounds.get(n)
            if earlier is None:
                return None
            sides = [self.side(earlier, i) for i in team]
            side = max((T, CT), key=sides.count)
            won = (earlier.winner == "CT") == (side == CT)
            own, other = own + won, other + (not won)
        return own, other

    def clock(self, tick):
        """What the clock shows: ("bomb" or "round", seconds)."""
        r = self.round_at(tick)
        if r.plant and r.plant[0] <= tick:
            return "bomb", 40.0 - (tick - r.plant[0]) / self.rate
        row = self.row(tick)
        length = np.nanmax(self.grid["round_time"][row])
        return "round", float(length - (tick - r.live) / self.rate)

    def shots(self, who, first, last):
        guns = ("knife", "flashbang", "smokegrenade", "hegrenade", "molotov", "incgrenade", "decoy", "c4")
        fired = ((int(e["tick"]), short(e["weapon"])) for e in self.events["weapon_fire"] if number(e["user_steamid"]) == who)
        return [s for s in fired if first <= s[0] <= last and s[1] not in guns]

    def thrown(self, who, first, last):
        fired = ((int(e["tick"]), short(e["weapon"])) for e in self.events["weapon_fire"] if number(e["user_steamid"]) == who)
        return [s for s in fired if first <= s[0] <= last and s[1] in ("flashbang", "smokegrenade", "hegrenade", "molotov", "incgrenade")]

    def grenades(self, tick, who):
        """Flashes, smokes, grenades and fires carried; only known a little before a death. None elsewhere."""
        bag = self.bags.get((tick, who))
        if bag is None:
            return None
        fires = sum(bag.count(f) for f in ("molotov", "incgrenade"))
        return bag.count("flashbang"), bag.count("smokegrenade"), bag.count("hegrenade"), fires

    def blind(self, tick, who):
        """The flash that still works on someone at a tick: when, by whom, how long."""
        on = [e for e in self.events["player_blind"] if number(e["user_steamid"]) == who and int(e["tick"]) <= tick < int(e["tick"]) + e["blind_duration"] * self.rate]
        e = max(on, key=lambda e: e["tick"] + e["blind_duration"] * self.rate, default=None)
        return e and (int(e["tick"]), number(e["attacker_steamid"]), float(e["blind_duration"]))

    def smokes(self, tick):
        """Middles of the smokes standing at a tick."""
        out = []
        for e in self.events["smokegrenade_detonate"]:
            start = int(e["tick"])
            gone = [int(g["tick"]) for g in self.events["smokegrenade_expired"] if g["entityid"] == e["entityid"] and int(g["tick"]) > start]
            if start <= tick <= min(gone + [start + int(22 * self.rate)]):
                out.append(np.array([e["x"], e["y"], e["z"] + 60.0]))
        return out
