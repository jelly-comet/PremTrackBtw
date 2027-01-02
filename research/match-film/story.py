"""What no single claim gives away: does a sentence fit what the film shows and what happens next?

Every sentence can be true by its own claims and the film still wrong: praise while the player is lying
dead on the screen, "round won" half a minute early, a knife that was out for a blink. All of it is judged
from the demo alone, whatever the claims say; only the size of a drop in the win chance has to come
from the app's engine, because the demo has none.
"""
import re

from demo_facts import CT, METRE, T, short
from said import N, plain, value

SECOND = 64
AFTER_KILL = 4 * SECOND  # A death this soon after the last kill told belongs to that moment.
JUST_NOW = SECOND  # "That's the round" is true for as long as this before it is.
JUST_FIRED = 3 * SECOND // 2
KNIFE_OUT = SECOND // 2
CHEAP = 0.10
STILL = 1.5  # Seconds of film.
SNAPSHOT = 2  # Ticks between two pictures of a demo: within one of them nothing new is seen.

ENCORE = re.compile(r"went looking for an expensive mistake|usually complain|red pen|no lecture today|deaths hurt\. none|wanted to blame you|painful deaths|deaths that hurt weren't|someone to blame|wanted a mistake to point at"
                    r"|another one i'd keep|one more, because|next one\. round|second helping|stay there\. round|\bon to round|and then there's round|wasn't the only one|complaining can wait|marked that one as well")
UNRESERVED = re.compile(
    r"\bno notes\b|to moan about\. nothing|(?:clean\. )?not much left for me to do|i've got nothing\b|i'd like to complain, but|one word in my notes"
    r"|nothing to (?:add|fix|complain about)|\bflawless\b|\bspotless\b")
# The player's own death, told in whatever words.
DIES = re.compile(
    r"\b(?:gets?|got|takes?|took|kills?|killed|drops?|dropped) you\b(?! (?:to|a|the))|\byou(?:'re| are| were)? (?:die[ds]?|dead|go down|went down|fall|fell|drop|got killed)\b"
    r"|\byou don't (?:walk away|get to enjoy|see the end|live|make it|survive)|\byou didn't (?:walk away|see the end|live|make it|survive)|your turn to go down"
    r"|down you go|that's you (?:done|dead)|\bwithout you\b|\byour (?:own )?death\b|\bdying\b|\bbefore they get you\b|cost you your life")
DECIDED = re.compile(r"that's the round\b(?! (?:you|your|that|they|i|people)\b)|\bround to you\b|\bround (?:won|yours|lost)\b|\bthe round's (?:yours|won)\b|\bkills?, and the round\b|\bthat's (?:it|that) for the round\b")
# These say themselves that the end came later, or what brought it.
LATER = re.compile(
    r"\blater\b(?!,? (?:another|one more|you get))|takes another|still work|before the end|end of it|more from you|you add|takes a while|in the end|eventually|the rest takes"
    r"|(?:bomb|clock) does the rest|bomb goes off|gets to the bomb in time|run out of time|round was at|still ends up")
SAVING = re.compile(r"\b(?:most (?:people|players)|anyone else|i)(?: would|'d)(?: have)? saved?\b")
KNIFE = re.compile(r"knife(?:'s)?(?: is)?(?: still)? (?:out|in (?:your )?hand)|\ba knife\.|very sporting|holding a knife|knife out")
FIRES = re.compile(r"\b(?:(molotov)s?|(incendiar)(?:y|ies))\b")
FAR_OFF = re.compile(
    r"nearest teammate|no teammate's anywhere near|turn around|that far out|the gap\b|catch up\b|waited for company|taken a friend|stayed near the others|who's coming with me|two together, always"
    r"|find your nearest|close enough to a teammate|like independence")
EXPENSIVE = re.compile(r"\bexpensive one\b|\bfor the bill\b|\bhere's the bill\b|\bcomes the bill\b|\bcostly one\b")


GENTLE = re.compile(r"death i'd pick on|looked for something worse|won't call this a blunder|not going to shout about|hard to be cross|somebody had to go|only picking at how|i'll be gentle|so, gently")
THROWN = re.compile(r"players? more")
FAULTS = {"nearest_teammate", "grenades", "seen_by", "speed", "first_shot", "holding", "crosshair_off", "damage", "health", "alive", "bomb_down", "blind"}


def stories(facts, film):
    """The findings of a film, once for each mistake it has: what is said at the end is about the last one."""
    rounds = list(dict.fromkeys(line["round"] for line in film["lines"] if line["part"] == "Mistake")) or [None]
    found = {}
    for number in rounds:
        found.update(dict.fromkeys(Story(facts, film, number, number == rounds[-1]).findings()))
    return list(found)


class Story:
    """One film, and one mistake of it, against its demo. `findings()` gives `(line, kind, true or None, words, what the demo has)`."""

    def __init__(self, facts, film, number, last=True):
        self.f, self.film, self.hero, self.number, self.last = facts, film, film["hero"], number, last
        self.lines = [(i, line, plain(line["text"])) for i, line in enumerate(film["lines"])]
        mistake = self.part("Mistake")
        self.encore = any(ENCORE.search(text) for _, _, text in mistake)
        self.death = None
        if mistake and not self.encore:
            r = facts.rounds.get(mistake[0][1]["round"])
            self.death = r and facts.death_of(r, self.hero)
        self.round = r if self.death else None

    def part(self, name):
        if name == "Outro" and not self.last:
            return []
        return [x for x in self.lines if x[1]["part"] == name and (name != "Mistake" or x[1]["round"] == self.number)]

    def findings(self):
        for lines in [self.part("Best")] + ([self.part("Mistake")] if self.encore else []):
            if lines and (r := self.f.rounds.get(lines[0][1]["round"])):
                yield from self.over_a_death(lines, r)
                yield from self.not_yet_decided(lines, r)
                yield from self.alive_again(lines)
                yield from self.paid_first(lines, r)
        yield from self.saving()
        yield from self.fires()
        if self.death:
            yield from self.knife()
            yield from self.on_their_site()
            yield from self.expensive()
            yield from self.names_the_fault()
            yield from self.advice_out_of_nowhere()

    # The good round.
    def last_told(self, lines, r):
        """The last kill of the player's that a sentence is about, several in one breath counted."""
        kills, last = [k["tick"] for k in self.f.kills(r, self.hero)], None
        for _, line, text in lines:
            on = [t for t in kills if t >= line["about"]]
            if not on or on[0] != line["about"]:
                continue
            group = re.search(rf"\b{N} (?:kills?|down|in a row|fall|of them|left, and you take)\b|\bthe last {N}\b", text)
            many = value(group[1] or group[2]) if group else 1
            last = max(last or 0, on[min(max(many, 1), len(on)) - 1])
        return last

    def over_a_death(self, lines, r):
        death = self.f.death_of(r, self.hero)
        if death is None:
            return
        at, part = death["tick"], lines[0][1]["part"]
        shown = [t for name, number, t in self.film.get("shown", ()) if name == part and number == r.number] or [line["about"] for _, line, _ in lines]
        until = max(shown)
        praise = lines[-1]
        if min(shown) <= at <= until and not any(DIES.search(text) for _, _, text in lines):
            yield praise[0], "praise over a death", False, praise[2], f"the player dies {(until - at) / SECOND:.1f} s before the end of what is shown, and nothing says so"
        last = self.last_told(lines, r)
        for i, _, text in lines:
            if (m := UNRESERVED.search(text)) and last is not None and at - last <= AFTER_KILL:
                yield i, "unreserved praise", False, m[0], f"the player dies {(at - last) / SECOND:.1f} s after the last kill told"

    def not_yet_decided(self, lines, r):
        for i, line, text in lines:
            left = (r.end - line["about"]) / SECOND
            if m := DECIDED.search(text):
                if not LATER.search(text) and left * SECOND > JUST_NOW:
                    yield i, "round not decided yet", False, m[0], f"it is decided {left:.1f} s later"

    def paid_first(self, lines, r):
        """That they were made to pay before the player's death takes a kill."""
        for i, line, text in lines:
            if m := re.search(r"made them pay first", text):
                kills = [k for k in self.f.kills(r, self.hero) if k["tick"] <= line["about"]]
                yield i, "made them pay", bool(kills), m[0], "the player had killed nobody"

    def alive_again(self, lines):
        """Health to spare, after a sentence that had the player die."""
        dead = False
        for i, _, text in lines:
            if dead and (m := re.search(r"\bhealth left\b", text)):
                yield i, "alive again", False, m[0], "an earlier sentence has the player die"
            dead |= bool(DIES.search(text))

    def saving(self):
        for i, line, text in self.lines:
            r = self.f.rounds.get(line["round"])
            if (m := SAVING.search(text)) and r and r.plant and self.f.side(r, self.hero) == T:
                # Saving was a choice when they were left alone.
                then = self.f.left_alone(r, self.hero) or line["about"]
                if r.plant[0] <= then:
                    yield i, "saving with the bomb down", False, m[0], f"their own bomb was planted {(then - r.plant[0]) / SECOND:.1f} s before"

    def fires(self):
        """What burns: attackers buy one, defenders the other, and both can be picked up."""
        for i, line, text in self.lines:
            r = self.f.rounds.get(line["round"])
            for m in FIRES.finditer(text) if r and line["part"] != "Outro" else ():
                if line["part"] == "Mistake" and line["round"] != self.number:
                    continue
                own = self.death and line["part"] == "Mistake"
                has = self.f.bags.get((self.death["tick"] - 1, self.hero), []) if own else [w for _, w in self.f.thrown(self.hero, r.live, line["about"])]
                has = {w for w in has if w in ("molotov", "incgrenade")}
                said = "molotov" if m[1] else "incgrenade"
                yield i, "molotov or incendiary", said in has if has else None, m[0], f"it is {' and '.join(sorted(has)) or 'not known'}"

    # The mistake.
    def knife(self):
        at = self.death["tick"]
        for i, _, text in self.part("Mistake"):
            if not (m := KNIFE.search(text)):
                continue
            shots = self.f.shots(self.hero, at - JUST_FIRED, at)
            if shots:
                yield i, "knife remark", False, m[0], f"a gun was fired {(at - shots[-1][0]) / SECOND:.1f} s before the death"
            since = at
            while since > at - KNIFE_OUT and short(self.f.get("weapon", since - 1, self.hero)) == "knife":
                since -= 1
            if at - since < KNIFE_OUT:
                yield i, "knife remark", False, m[0], f"the knife was out for {(at - since) / SECOND:.2f} s"

    def on_their_site(self):
        r, at = self.round, self.death["tick"]
        if self.f.side(r, self.hero) != CT or r.plant and r.plant[0] < at:
            return
        told = [x for x in self.part("Mistake") if FAR_OFF.search(x[2])]
        for i, line, text in told + [x for x in self.part("Outro") if FAR_OFF.search(x[2])]:
            # Advice at the end is about the moment that was told.
            tick = min((line if line["part"] == "Mistake" else told[0][1] if told else {"about": at})["about"], at - 1)
            place = self.f.get("place", tick, self.hero) or ""
            if place.startswith("Bombsite"):
                yield i, "alone on their own site", False, FAR_OFF.search(text)[0], f"a defender at {place}, no bomb down"

    def expensive(self):
        r, at = self.round, self.death["tick"]
        said = [(i, m[0]) for i, _, text in self.part("Mistake") if (m := EXPENSIVE.search(text))]
        if not said:
            return
        won = (r.winner == "CT") == (self.f.side(r, self.hero) == CT)
        fell = self.fell_by()
        for i, words in said:
            if won:
                yield i, "not expensive", False, words, "the round was won all the same"
            elif at >= r.end:
                yield i, "not expensive", False, words, "the round was over already"
            else:
                yield i, "not expensive", None if fell is None else fell >= CHEAP, words, "no win chance to go by" if fell is None else f"it moved the win chance by {fell:.2f}"

    def names_the_fault(self):
        """A death picked on, however gently, comes with what was wrong about it."""
        told = self.part("Mistake")
        first = next((n for n, x in enumerate(told) if GENTLE.search(x[2])), None)
        if first is None:
            return
        says = {c["says"] for _, line, text in told[first + 1:] if line["about"] <= self.death["tick"] for c in line["claims"] if not THROWN.search(text)}
        yield told[first][0], "gentle about what", True if says & FAULTS else False, told[first][2], "nothing said was wrong with it"

    def advice_out_of_nowhere(self):
        """To make use of being up on players, when nobody said that they were."""
        for i, _, text in self.part("Outro"):
            if m := re.search(r"up on players|ahead on players", text):
                said = any(re.search(r"\bahead\b|\byou're up\b|against [a-z]+ up\b|more players|more of you|against [a-z]+\. you could|running at them|no hurry at all", t) for _, _, t in self.part("Mistake"))
                yield i, "advice out of nowhere", said, m[0], "nothing said before that they were ahead"

    def fell_by(self):
        """How far the player's chance fell with the death, by the app's engine: asked for the checker, or else as the claims have it."""
        at, side = self.death["tick"], self.f.side(self.round, self.hero)
        asked = {t: c if side == T else 1 - c for n, t, c in self.film.get("t_chances", ()) if n == self.round.number}
        claimed = {c["tick"]: c["chance"] for line in self.film["lines"] for c in line["claims"] if c["says"] == "win_chance" and c["player"] == self.hero}
        low, high = self.f.fight_began(self.round, self.death["killer"], self.hero, at)
        for chances in (asked, claimed):
            before = [t for t in chances if low <= t <= high]
            after = [t for t in chances if at <= t <= at + 16]
            if before and after:
                return chances[max(before)] - chances[min(after)]
        return None


def standing_still(film, last_tick):
    """`(second, seconds, tick)` wherever the picture stops for too long. After the demo's last tick nothing moves either."""
    shots, fps, first, out = film.get("frames", ()), film["fps"] if film.get("frames") else 1, 0, []
    tick = lambda i: min(shots[i]["tick"], last_tick)
    longest = None
    for i in range(1, len(shots) + 1):
        # The longest stretch without news that ends here.
        while first < i - 1 and (abs(tick(i - 1) - tick(first)) >= SNAPSHOT or shots[i - 1]["round"] != shots[first]["round"]):
            first += 1
        stretch = (i - first) / fps
        if stretch > STILL:
            if longest and longest[0] + longest[1] >= first / fps:
                longest = longest[0], i / fps - longest[0], longest[2]
            else:
                out += [longest] if longest else []
                longest = first / fps, stretch, tick(first)
    return out + ([longest] if longest else [])


def dead_drawn_alive(facts, film):
    """`(picture, tick, player)` for everyone who still stands there after their own death."""
    out = []
    for i, shot in enumerate(film.get("frames", ())):
        r = facts.rounds.get(shot["round"]) if "round" in shot else facts.round_at(int(shot["tick"]))
        fell = {d["victim"] for d in r.deaths if d["tick"] <= shot["tick"]} if r else set()
        out += [(i, shot["tick"], p["player"]) for p in shot["players"] if p["player"] in fell and not p.get("dead")]
    return out


# Said to somebody who can still do something about it.
IN_TIME = re.compile(r"^(?:stop (?:there|it there)|pause|look (?:at|around|where)|watch your feet|check your pockets|before you step out|white screen|here\b|one step out|you step out)|'s still out\b|still in your hands")
SMALL = re.compile(r"a small thing|looked for something worse|won't call this a blunder|\bpicky\b|being fussy|it's a detail|can't be too hard on you|i'd forgive it")


def over_the_body(facts, film):
    """Sentences of the mistake that stop the player in time, said while they already lie there: `(second, words)`."""
    out, hero = [], film["plan"]["hero"]
    for line in film["plan"]["lines"]:
        if line["part_of"] != "Mistake" or not (m := IN_TIME.search(plain(line["text"]))):
            continue
        shot = film["frames"][min(int(line["start"] * film["fps"]), len(film["frames"]) - 1)]
        r = facts.rounds.get(shot["round"])
        if r and any(d["victim"] == hero and d["tick"] <= shot["tick"] for d in r.deaths):
            out.append((line["start"], line["text"]))
    return out


NUMBERS = re.compile(rf"\b{N} against {N}\b")
BOMB_DOWN = re.compile(r"\bbomb's (?:down|planted)\b|\bthe bomb down\b")
# Other words for how many are left, and when they are so: the player's side and the enemies.
COUNTED = [
    (r"everyone else on your side is gone|last teammate's gone|\bit's just you\b|\byou're alone\b|you're the last one left", lambda m, own, enemies: own == 1),
    (rf"\b{N} teammates? (?:still (?:alive|up)|for this)", lambda m, own, enemies: own - 1 == value(m[1])),
    (r"more of you than of them|you've got more players than they have|with more players than they have", lambda m, own, enemies: own > enemies),
]
MATE_AWAY = re.compile(rf"nearest teammate(?: is|:) {N} metres?|{N} metres? to your nearest teammate|\bteammate is {N} metres? off")
HEARD = 0.3  # Seconds of film: a word and what it is about are together when they are this close.


def when_said(line, start, end):
    """When letters `start` to `end` of a line are heard: `(from, to)` in film seconds, by the words' own times."""
    heard = [w for w in line["words"] if w[2].strip()]
    if not heard:
        return line["start"], line["end"]
    letters = lambda text: len(re.sub(r"[^a-z0-9]", "", text.lower()))
    # Written and heard words can be split differently, so go by the share of the letters.
    total, spoken = letters(line["text"]), sum(letters(w[2]) for w in heard)
    def at(upto, last):
        want, had = letters(line["text"][:upto]) / max(total, 1) * spoken, 0
        for w in heard:
            had += letters(w[2])
            if had >= want - 0.01 if last else had > want + 0.01:
                return w[1] if last else w[0]
        return heard[-1][1]
    return at(start, False), at(end, True)


def out_of_date(facts, film):
    """What a sentence says of the moment, when the picture isn't there yet or no longer: `(second, words, what is shown)`."""
    out, hero, fps, frames = [], film["plan"]["hero"], film["fps"], film["frames"]
    shown = lambda second: frames[min(max(int(second * fps), 0), len(frames) - 1)]
    for line in film["plan"]["lines"]:
        text = line["text"].replace("\u2019", "'")
        if line["part_of"] not in ("Best", "Mistake"):
            continue
        for m in NUMBERS.finditer(text.lower()):
            a, b = when_said(line, m.start(), m.end())
            said = value(m[1]), value(m[2])
            there = [facts.counts(int(shown(a + i / fps)["tick"]), hero) for i in range(int((b + HEARD - a) * fps) + 1)]
            if 0 in said:
                out.append((a, m[0], "nobody left to count against"))
            elif said not in [tuple(t) for t in there]:
                out.append((a, m[0], f"{there[0][0]} against {there[0][1]}"))
        for pattern, so in COUNTED:
            for m in re.finditer(pattern, text.lower()):
                a, b = when_said(line, m.start(), m.end())
                there = [facts.counts(int(shown(a + i / fps)["tick"]), hero) for i in range(int((b + HEARD - a) * fps) + 1)]
                if not any(so(m, *t) for t in there):
                    out.append((a, m[0], f"{there[0][0]} against {there[0][1]}"))
        if m := MATE_AWAY.search(text.lower()):
            metres = value(m[1] or m[2] or m[3])
            ticks = {int(shown(line["start"] + i / fps)["tick"]) for i in range(int((line["end"] + HEARD - line["start"]) * fps) + 1)}
            away = [near[0] / METRE for t in ticks if (near := facts.nearest_mate(t, hero))]
            # Half a metre of it is the rounding.
            if not any(abs(x - metres) <= 2.1 for x in away):
                out.append((line["start"], m[0], f"{min(away):.1f} to {max(away):.1f} metres" if away else "no teammate left"))
        if "no teammate's anywhere near" in text.lower():
            near = facts.nearest_mate(int(shown(line["start"])["tick"]), hero)
            if near and near[0] / METRE < 12 and (facts.nearest_mate(int(shown(line["end"])["tick"]), hero) or (99 * METRE,))[0] / METRE < 15:
                out.append((line["start"], "no teammate near", f"{near[0] / METRE:.1f} metres"))
        if m := BOMB_DOWN.search(text.lower()):
            a, _ = when_said(line, m.start(), m.end())
            shot = shown(a + HEARD)
            r = facts.rounds[shot["round"]]
            if not r.plant or r.plant[0] > shot["tick"]:
                out.append((a, m[0], "no bomb planted yet"))
        # The first sentence tells the kills: they have been seen when it is over.
        kills = [c["tick"] for c in line["claims"] if c["says"] == "killed" and c["killer"] == hero]
        if kills:
            stop = re.search(r"[.!?](?:\s|$)", text)
            _, b = when_said(line, 0, stop.start() if stop else len(text))
            # Seen once is seen, also when the picture has gone back since.
            upto = shown(b + HEARD)
            seen = any(f["tick"] >= max(kills) and f["round"] == upto["round"] for f in film["frames"][:round((b + HEARD) * film["fps"]) + 1])
            if not seen:
                out.append((b, text, "that kill is still to come"))
            here = shown(line["start"])
            fell = next((d["tick"] for d in facts.rounds[here["round"]].deaths if d["victim"] == hero), None) if here["round"] in facts.rounds else None
            if fell and "before they get you" not in text.lower() and line["about"] <= max(kills) < fell <= here["tick"]:
                out.append((line["start"], text, "the player already dead"))
    return out


def over_a_won_round(facts, film):
    """The panel with a change of the chance while the round is decided: seconds of film."""
    changes = film["written"] + [[len(film["frames"]), None]]
    n = 0
    for (first, page), (end, _) in zip(changes, changes[1:]):
        if page and page.get("swing"):
            n += sum(film["frames"][i]["tick"] >= facts.rounds[film["frames"][i]["round"]].end for i in range(first, end))
    return n / film["fps"]


CRAWL = 4.0  # Seconds of film in which less than a quarter of a second of the round goes by.


def crawling(film):
    """The slowest stretches that aren't quite a stand-still: `(second, seconds, part)`."""
    shots, fps, out, first = film["frames"], film["fps"], [], 0
    part = lambda second: next((s["part"] for s in film["plan"]["scenes"] if s["start"] <= second < s["end"]), "?")
    for i in range(1, len(shots)):
        while first < i and (shots[i]["round"] != shots[first]["round"] or not 0 <= shots[i]["tick"] - shots[first]["tick"] < SECOND / 4):
            first += 1
        if (i - first) / fps > CRAWL:
            if out and out[-1][0] + out[-1][1] >= first / fps:
                out[-1] = out[-1][0], i / fps - out[-1][0], out[-1][2]
            else:
                out.append((first / fps, (i - first) / fps, part(first / fps)))
    return out


def pictures(facts, film):
    """All of these in words: `(kind, how many pictures or places, about the first)`."""
    for second, seconds, tick in standing_still(film, int(facts.ticks[-1])):
        yield "stands still", 1, f"for {seconds:.1f} s from {second:.1f} s on, at tick {tick:.0f}"
    if dead := dead_drawn_alive(facts, film):
        yield "dead drawn alive", len(dead), f"{len(dead)} times in {len({d[0] for d in dead})} pictures, first at {dead[0][0] / film['fps']:.1f} s, tick {dead[0][1]:.1f}"
    for second, words in over_the_body(facts, film) if "plan" in film else ():
        yield "said over the body", 1, f"{words!r} at {second:.1f} s"
    for second, seconds, part in crawling(film) if "plan" in film else ():
        yield f"hardly moves ({part})", 1, f"for {seconds:.1f} s from {second:.1f} s on"
    for second, words, there in out_of_date(facts, film) if "plan" in film else ():
        yield "out of date", 1, f"{words!r} at {second:.1f} s, and the picture has {there}"
    if "written" in film and (over := over_a_won_round(facts, film)) > 0.1:
        yield "a chance over a decided round", 1, f"for {over:.1f} s"
    told = [line for line in film["plan"]["lines"] if line["part_of"] == "Mistake"] if "plan" in film else []
    for take in dict.fromkeys(line["take"] for line in told):
        said = [plain(line["text"]) for line in told if line["take"] == take]
        if any(EXPENSIVE.search(t) for t in said) and (small := next((t for t in said if SMALL.search(t)), None)):
            yield "expensive and small at once", 1, small
