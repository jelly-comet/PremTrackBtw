"""Corrupts scripts on purpose, the way a bug in the film would, to see whether the checker notices.

Each corruption comes twice where that makes sense: `words` changes only what is said, as a slip in a
template would; `words and claims` changes the attached claims with it, as a bug in reading the demo would,
so that only the demo itself can give it away. A kind called `story: ...` must be caught by the check of that name.
"""
import copy
import random
import re

import check
from check import METRE, N, NUMBERS, PLACE, PLACES, SAID, WEAPON, WEAPONS, value
from demo_facts import CT, T

WORDS = {}
for word, n in NUMBERS.items():
    WORDS.setdefault(n, word)
SPOKEN = {written: said for said, written in SAID.items()}

# Where a number stands and what sort of fact it is.
COUNTED = [
    ("count", rf"\b{N} against {N}\b", (-1, 1)),
    ("count", rf"\b{N} (?:kills?|teammates?|enemies|flashes|smokes|down\b|in a row|fall\b|of them)", (-1, 1, 2)),
    ("count", rf"the last {N}\b", (-1, 1)),
    ("time", rf"\b{N} seconds?\b", (-4, -2, 2, 3, 7)),
    ("score", rf"\b(?:up|down) {N} to {N}\b", (-2, -1, 1, 2)),
    ("score", rf"\b{N} all\b", (-1, 1)),
    ("round", rf"\bround {N}\b", (-3, -1, 1, 2)),
    ("distance", rf"\b{N} metres?\b", (-5, -2, 2, 6)),
    ("win chance", rf"\b(?:about|under|over) {N}\b(?! degrees)", (-15, -10, -5, 5, 10, 15)),
    ("health", rf"\b{N} (?:health|damage)\b|\bon {N}\b(?! (?:the|it))", (-9, -3, 3, 8)),
]


def number(n):
    return WORDS.get(n)


def put(line, start, end, new, spoken_old, spoken_new):
    """New words in the caption and the same in what the voice gets."""
    old = line["text"][start:end]
    if old[:1].isupper():
        new = new[:1].upper() + new[1:]
        spoken_new = spoken_new[:1].upper() + spoken_new[1:]
    count = len(re.findall(re.escape(spoken_old), line["text"][:start], re.I))
    line["text"] = line["text"][:start] + new + line["text"][end:]
    spots = list(re.finditer(re.escape(spoken_old), line["spoken"], re.I))
    if len(spots) > count:
        s = spots[count]
        line["spoken"] = line["spoken"][: s.start()] + spoken_new + line["spoken"][s.end():]


def told(kind, claims, old, new):
    """The claims of a program that believes the new number."""
    out = copy.deepcopy(claims)
    for c in out:
        says = c["says"]
        fields = {
            "count": {"kills_between": ["count"], "kills_in_round": ["count"], "alive": ["own", "enemies"], "grenades": ["flashes", "smokes", "hes", "fires"]},
            "score": {"score": ["own", "other"]}, "round": {"score": ["round"], "round_won": ["round"]},
            "health": {"health": ["health"], "damage": ["damage"]},
        }.get(kind, {}).get(says, [])
        for field in fields:
            if c[field] == old:
                c[field] = new
        if kind == "count" and says == "alive" and c["own"] == old + 1:
            c["own"] = new + 1
        if kind == "time" and says in ("seconds", "time_left"):
            c["seconds"] += new - old
        if kind == "distance" and says in ("distance", "nearest_teammate") and round(c["units"] / METRE) == old:
            c["units"] = new * METRE
        if kind == "win chance" and says == "win_chance" and check.percent(c["chance"])[1] == old:
            c["chance"] = new / 100
    return out


def with_line(film, i, line):
    return {**film, "lines": film["lines"][:i] + [line] + film["lines"][i + 1:]}


def numbers(film, i, rng):
    line = film["lines"][i]
    if line["part"] == "Outro":
        return
    for kind, pattern, steps in COUNTED:
        for m in re.finditer(pattern, line["text"].lower().replace("’", "'")):
            for g in range(1, len(m.groups()) + 1):
                if m[g] is None:
                    continue
                old = value(m[g])
                new = old + rng.choice(steps)
                if new < 1 or number(new) is None or new == old or kind == "win chance" and not 5 <= new <= 95:
                    continue
                for claims in (False, True):
                    bent = copy.deepcopy(line)
                    put(bent, *m.span(g), number(new), m[g], number(new))
                    if claims:
                        bent["claims"] = told(kind, line["claims"], old, new)
                    yield f"{kind}: words{' and claims' if claims else ''}", with_line(film, i, bent)


def names(film, i, rng, facts):
    """Weapons and places."""
    line = film["lines"][i]
    if line["part"] == "Outro":
        return
    low = line["text"].lower()
    for m in re.finditer(WEAPON, low):
        new = rng.choice([w for w in WEAPONS if w not in (m[1], "fire", "knife", "grenade")])
        for claims in (False, True):
            bent = copy.deepcopy(line)
            put(bent, *m.span(1), new, SPOKEN.get(m[1], m[1]), SPOKEN.get(new, new))
            if claims:
                for c in bent["claims"]:
                    if c["says"] == "killed":
                        c["weapon"] = WEAPONS[new][0]
            yield f"weapon: words{' and claims' if claims else ''}", with_line(film, i, bent)
    here = {p for p in facts.words["place"]}
    for m in re.finditer(PLACE, low):
        others = [p for p, names in PLACES.items() if set(names) & here and set(names) != set(PLACES[m[1]])]
        new = rng.choice(others)
        for claims in (False, True):
            bent = copy.deepcopy(line)
            put(bent, *m.span(1), new, m[1], new)
            if claims:
                for c in bent["claims"]:
                    if c["says"] == "at" and c["called"].lower() == m[1]:
                        c["called"], c["place"] = new, PLACES[new][0]
            yield f"place: words{' and claims' if claims else ''}", with_line(film, i, bent)


def people(film, i, rng, facts):
    line = film["lines"][i]
    r = facts.rounds[line["round"]]
    playing = [p for p in facts.ids if facts.side(r, p)]
    for j, c in enumerate(line["claims"]):
        for field in ("killer", "victim", "player", "by", "who", "a", "b", "teammate", "enemy"):
            if c.get(field) not in playing:
                continue
            bent = copy.deepcopy(line)
            mates = [p for p in playing if p != c[field] and facts.side(r, p) == facts.side(r, c[field])]
            # A teammate has the same score, result, numbers and chance.
            if c["says"] in ("score", "round_won", "win_chance", "alive") or not mates:
                continue
            bent["claims"][j][field] = rng.choice(mates)
            yield "player: claims", with_line(film, i, bent)
    # Someone else's kill told as the player's.
    mine = next((c for c in line["claims"] if c["says"] == "killed" and c["killer"] == film["hero"] and c["tick"] == line["about"]), None)
    theirs = [d for d in r.deaths if d["killer"] not in (None, film["hero"]) and d["tick"] < r.end]
    if mine and theirs and line["part"] != "Hook":
        d = rng.choice(theirs)
        bent = copy.deepcopy(line)
        shift = d["tick"] - line["about"]
        bent["about"] = d["tick"]
        for c in bent["claims"]:
            for field in ("tick", "from", "to"):
                if field in c:
                    c[field] += shift
            if c["says"] == "killed":
                c.update(victim=d["victim"], killer=film["hero"], weapon=d["weapon"], headshot=d["headshot"])
        yield "player: another's kill", with_line(film, i, bent)


def sentence(film, i, kind, text, about=None, claims=None):
    """A sentence put in place of another."""
    line = copy.deepcopy(film["lines"][i])
    line.update(text=text, spoken=text, claims=line["claims"] if claims is None else claims)
    if about:
        line["about"] = about
    return kind, with_line(film, i, line)


def stories(film, i, rng, facts):
    """Whole sentences that are not so."""
    line, hero = film["lines"][i], film["hero"]
    r = facts.rounds[line["round"]]
    says = {c["says"]: c for c in line["claims"]}
    kill = next((c for c in line["claims"] if c["says"] == "killed" and c["killer"] == hero and c["tick"] == line["about"]), None)
    if "round_won" in says and line["part"] != "Hook":
        won = says["round_won"]["won"]
        flipped = [{**c, "won": not won} if c["says"] == "round_won" else c for c in line["claims"]]
        text = "Round lost." if won else "And that's the round."
        yield sentence(film, i, "result: words", text)
        yield sentence(film, i, "result: words and claims", text, claims=flipped)
    if kill and line["part"] == "Best":
        first = min(d["tick"] for d in r.deaths)
        claims = line["claims"]
        if first != kill["tick"]:
            yield sentence(film, i, "order: not the first kill", "First blood, and it's yours.", claims=claims + [{"says": "first_kill", "round": r.number, "tick": kill["tick"]}])
        own, enemies = facts.counts(kill["tick"], hero)
        if enemies:
            yield sentence(film, i, "order: not the last kill", "One left. And then none.", claims=claims + [{"says": "alive", "tick": kill["tick"], "player": hero, "own": own, "enemies": 0}])
        if own > 1:
            alone = [{"says": "alive", "tick": kill["tick"], "player": hero, "own": 1, "enemies": enemies}]
            yield sentence(film, i, "alone: is not", "And then you're alone.", claims=claims + alone)
        if not kill["headshot"]:
            yield sentence(film, i, "headshot: was none", "You find one. Headshot.")
            yield sentence(film, i, "headshot: was none", "You find one. Headshot.", claims=[{**c, "headshot": True} if c["says"] == "killed" else c for c in claims])
    died = facts.death_of(r, hero)
    if line["part"] == "Mistake" and died and line["about"] == died["tick"] and "killed" in says:
        fell = next((d for d in r.deaths if d["victim"] == died["killer"] and died["tick"] - 8 <= d["tick"] <= died["tick"] + 256), None)
        claim = {"says": "not_traded", "tick": died["tick"], "victim": hero, "killer": died["killer"], "seconds": 5.0}
        if fell and facts.side(r, fell["killer"]) == facts.side(r, hero):
            yield sentence(film, i, "trade: there was one", "Down you go. Nobody trades it.", claims=line["claims"] + [claim])
    nth = film["lines"][i + 1] if i + 1 < len(film["lines"]) else None
    if nth and line["part"] == nth["part"] and line["about"] < nth["about"]:
        lines = list(film["lines"])
        lines[i], lines[i + 1] = nth, line
        yield "order: sentences swapped", {**film, "lines": lines}
    if line["claims"] and line["part"] != "Outro":
        yield "no claims: all taken off", with_line(film, i, {**line, "claims": []})
    if i % 4 == 0:
        name = max(facts.names, key=len)
        yield sentence(film, i, "names", line["text"] + f" That's {name}.")
        yield sentence(film, i, "cheating", line["text"] + " Sus.")
        yield sentence(film, i, "causes", line["text"] + " You panicked.")
        yield sentence(film, i, "unknown words", line["text"] + " Your fourth smoke broke a window.")


def untimely(film, facts):
    """Sentences that are fine by themselves, said where the demo makes them wrong."""
    hero = film["hero"]
    best = [i for i, line in enumerate(film["lines"]) if line["part"] == "Best"]
    mistake = [i for i, line in enumerate(film["lines"]) if line["part"] == "Mistake"]
    r = facts.rounds.get(film["lines"][best[0]]["round"]) if best else None
    if r:
        i, line = best[-1], film["lines"][best[-1]]
        kills, death = facts.kills(r, hero), facts.death_of(r, hero)
        won = (r.winner == "CT") == (facts.side(r, hero) == CT)
        early = next((k["tick"] for k in reversed(kills) if r.end - k["tick"] > 80), None)
        if won and early:
            result = [{"says": "round_won", "round": r.number, "winner": r.winner, "player": hero, "won": True}]
            for text in ("Round to you.", "And that's the round.", "Round won."):
                yield sentence(film, i, "story: round not decided yet", text, early, result)
            took = (r.end - early) / 64
            late = number(round(took) + 4)
            if late:
                claims = result + [{"says": "seconds", "from": early, "to": r.end, "seconds": took + 4}]
                yield sentence(film, i, "decided later: another time", f"Your side closes it out {late} seconds later.", early, claims)
        if death and kills and len(best) > 1 and 0 < death["tick"] - kills[-1]["tick"] < 250:
            # The last kill is told in a sentence of its own, and then this.
            lines = copy.deepcopy(film["lines"])
            lines[best[-1] - 1].update(text="You take one down.", spoken="You take one down.", about=kills[-1]["tick"], claims=[])
            lines[i].update(about=death["tick"] + 30, claims=[])
            for kind, text in (("praise over a death", "I'd watch that one twice."), ("unreserved praise", "No notes. Enjoy that, it won't last.")):
                bent = copy.deepcopy(lines)
                for j in best[:-2]:
                    bent[j].update(text="Watch closely.", spoken="Watch closely.")
                bent[i].update(text=text, spoken=text)
                yield f"story: {kind}", {**film, "lines": bent}
        alone = facts.left_alone(r, hero)
        if r.plant and facts.side(r, hero) == T and (alone or line["about"]) >= r.plant[0]:
            yield sentence(film, i, "story: saving with the bomb down", "Most people would save.", claims=[])
    r = facts.rounds.get(film["lines"][mistake[0]]["round"]) if mistake else None
    death = r and facts.death_of(r, hero)
    dying = next((i for i in mistake if death and film["lines"][i]["about"] == death["tick"]), None)
    if dying is None:
        return
    at, side = death["tick"], facts.side(r, hero)
    if facts.shots(hero, at - 90, at):
        yield sentence(film, dying, "story: knife remark", "Look at your hands. Knife out. Very sporting.")
    bag = facts.bags.get((at - 1, hero), [])
    for there, wrong in (("incgrenade", "a molotov"), ("molotov", "an incendiary")):
        if there in bag and {"incgrenade": "molotov", "molotov": "incgrenade"}[there] not in bag:
            yield sentence(film, dying, "story: molotov or incendiary", f"With {wrong} still on you.")
    if side == CT and not (r.plant and r.plant[0] < at) and (facts.get("place", at - 1, hero) or "").startswith("Bombsite"):
        near = facts.nearest_mate(at - 1, hero)
        metres = near and number(round(near[0] / METRE))
        if metres:
            yield sentence(film, dying, "story: alone on their own site", f"Nearest teammate: {metres} metres away.")
    if (r.winner == "CT") == (side == CT):
        yield sentence(film, mistake[0], "story: not expensive", f"Now the expensive one. Round {number(r.number)}.")


def spoiled(film, facts):
    """`(kind, film)` for every corruption of a film."""
    rng = random.Random(film["lines"][0]["about"])
    for i in range(len(film["lines"])):
        yield from numbers(film, i, rng)
        yield from names(film, i, rng, facts)
        yield from people(film, i, rng, facts)
        yield from stories(film, i, rng, facts)
    # Where the film says just that already, there is nothing to spoil.
    yield from ((kind, bent) for kind, bent in untimely(film, facts) if bent["lines"] != film["lines"])


def moved(film, facts):
    """`(kind, film)` for a few ways to show players where they weren't, or nothing new at all."""
    rng = random.Random(len(film["frames"]))
    busy = [i for i, shot in enumerate(film["frames"]) if len(shot["players"]) > 1]
    for i in rng.sample(busy, min(20, len(busy))):
        for kind in ("position: two units off", "position: two players swapped", "position: one left out", "position: a second too late"):
            shot = copy.deepcopy(film["frames"][i])
            players = shot["players"]
            if kind.endswith("off"):
                players[0]["at"][0] += 2
            elif kind.endswith("swapped"):
                players[0]["player"], players[1]["player"] = players[1]["player"], players[0]["player"]
            elif kind.endswith("out"):
                players.pop()
            else:
                shot["tick"] += 64
            yield kind, {**film, "frames": [shot]}
        # Two seconds of the same, as a clock that stops would, and as one that all but stops.
        for creep in (0.0, 0.02):
            still = [{**film["frames"][i], "tick": film["frames"][i]["tick"] + creep * n} for n in range(int(2 * film["fps"]))]
            yield "picture: stands still", {**film, "frames": still}
        shot = copy.deepcopy(film["frames"][i])
        r = facts.rounds[shot["round"]]
        fallen = next((d["victim"] for d in r.deaths if d["tick"] <= shot["tick"]), None)
        if fallen:
            shot["players"].append({**shot["players"][0], "player": fallen})
            yield "picture: dead drawn alive", {**film, "frames": [shot]}


def where(before, after):
    """The first line that differs."""
    return next(i for i, (a, b) in enumerate(zip(before["lines"], after["lines"])) if a != b)


def difference(before, after):
    a, b, i = before["lines"], after["lines"], where(before, after)
    if a[i]["text"] != b[i]["text"]:
        return f"{a[i]['text']!r} -> {b[i]['text']!r}"
    hide = lambda claims: re.sub(r"7656\d{13}", lambda m: "..." + m[0][-3:], str([c for c in claims]))
    return f"{a[i]['text']!r}: " + hide([c for c in b[i]["claims"] if c not in a[i]["claims"]])
