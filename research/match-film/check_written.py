"""Holds what is written on a film's pictures against its demo, read by another parser (demo_facts.py).

    python -I check_written.py DEMO FILM.json --cache FOLDER

FILM.json is what `Made::record` writes. "written" lists each change of the overlay's page
with the frame it comes at, "frames" the tick each picture shows. Checked for every picture:
who is alive, the score, the clock, every death, and that captions are the script's own words; that the
picture never stands still for long, and that nobody is drawn on their feet after their death.
Win chances are only our own engine's: here just that they are asked at most half a second before.
"""
import argparse
import collections
import json
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from demo_facts import CT, T, Facts  # noqa: E402
from story import pictures  # noqa: E402

SIDES = {"CT": CT, "T": T}


def clock_text(seconds):
    whole = int(max(seconds, 0.0) + 1e-4)
    return f"{whole // 60}:{whole % 60:02}"


def board(facts, r, hero, tick, said):
    side = facts.side(r, hero)
    own, enemies = facts.counts(tick, hero)
    # Unknown where the recording lacks a round before this one.
    score = facts.score(r, hero)
    score = list(score) if score else [None, None]
    over = tick >= r.end
    won = SIDES[r.winner] == side if over else None
    if over and None not in score:
        score[0 if won else 1] += 1
    kind, seconds = facts.clock(min(tick, r.end))
    bomb = kind == "bomb" and not (r.defused and r.defused[0] <= tick)
    true = {"own": own, "enemies": enemies, "score": score, "on_bomb": bomb, "won": won}
    for name, value in true.items():
        if said[name] != value and value != [None, None]:
            yield f"{name}: {said[name]!r}, but {value!r}"
    # The parsers put the start of a round up to twelve ticks apart.
    if said["clock"] not in (clock_text(seconds - 0.25), clock_text(seconds + 0.25)):
        yield f"clock: {said['clock']}, but {seconds:.2f} s"
    if (said["chance"] is None) != over:
        yield f"chance {said['chance']} when the round is {'over' if over else 'on'}"
    if not over and not 0 <= tick - said["chance_tick"] <= facts.rate / 2:
        yield f"the chance is of tick {said['chance_tick']}"


def notice(facts, r, hero, tick, said):
    death = next((d for d in r.deaths if d["tick"] == said["tick"] and d["victim"] == said["victim_id"]), None)
    if death is None or said["tick"] > tick:
        yield f"no such death: {said}"
        return
    killer = death["killer"] if death["killer"] != death["victim"] else None
    if (killer, death["headshot"]) != (said["killer_id"], said["headshot"]):
        yield f"{said}, but {death}"
    for who, name in ((said["killer_id"], said["killer"]), (said["victim_id"], said["victim"])):
        if who is None:
            continue
        kind = "YOU" if who == hero else "TEAMMATE" if facts.side(r, who) == facts.side(r, hero) else "ENEMY"
        if name.split(" ")[0] != kind:
            yield f"{name} is a {kind}"


# Ways to tell a kill that sound like the same sentence when a film has two of a kind.
ALIKE = {
    "one with the gun": r"gets one\b|\bone with the|headshot with the|in a row with the",
    "one down": r"\bone down\b",
    "you find one": r"you find one\b",
    "seconds later": r"seconds? later, (?:another|one more)|seconds? later you get",
    "kills inside seconds": r"(?:kills|of them|fall|last \w+|both),? inside \w+(?:-\w+)? seconds?",
}


def twice(film):
    plan = film["plan"]
    lines = [l["text"] for l in plan["lines"] if any(c["says"] in ("killed", "kills_between") and plan["hero"] in (c.get("killer"), c.get("player")) for c in l["claims"])]
    for name, way in ALIKE.items():
        same = [text for text in lines if re.search(way, text.lower())]
        if len(same) > 1:
            yield "says a kill alike", 1, f"({name}) " + " / ".join(same)


def check(facts, film):
    hero, script = film["plan"]["hero"], " ".join(line["text"] for line in film["plan"]["lines"])
    plain = lambda text: re.sub(r"[^a-z0-9 ]", "", text.lower())
    changes = film["written"] + [[len(film["frames"]), None]]
    for (first, page), (end, _) in zip(changes, changes[1:]):
        if page is None:
            continue
        for frame in range(first, end):
            shot = film["frames"][frame]
            tick, r = int(shot["tick"]), facts.rounds[shot["round"]]
            if page["board"]:
                yield from ((frame, tick, wrong) for wrong in board(facts, r, hero, tick, page["board"]))
            for said in page["notices"]:
                yield from ((frame, tick, wrong) for wrong in notice(facts, r, hero, tick, said))
        if page["caption"] and plain(page["caption"]) not in plain(script):
            yield first, 0, f"nobody says {page['caption']!r}"


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("demo")
    parser.add_argument("film", nargs="+")
    parser.add_argument("--cache", required=True)
    args = parser.parse_args()
    facts = Facts(args.demo, args.cache)
    for path in args.film:
        with open(path) as file:
            film = json.load(file)
        wrong = list(check(facts, film))
        print(f"{path}: {len(film['frames'])} pictures, {len({w[0] for w in wrong})} with something wrong")
        kinds = collections.OrderedDict()
        for frame, tick, what in wrong:
            kinds.setdefault(what, (frame, tick))
        for what, (frame, tick) in list(kinds.items())[:12]:
            print(f"  from {frame / film['fps']:.1f} s, tick {tick}: {what}")
        for kind, _, what in [*pictures(facts, film), *twice(film)]:
            print(f"  {kind}: {what}")


if __name__ == "__main__":
    main()
