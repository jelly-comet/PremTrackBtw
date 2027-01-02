#!/usr/bin/env python3
"""Looks for false sentences in a match film, against the raw demo and by another parser.

    python -I check.py DEMO SCRIPTS.json --maps ~/film/maps [--read] [--spoil]
    python -I check.py --all ~/film/demos ~/film/scripts --maps ~/film/maps [-j2]

SCRIPTS.json comes from the `moments` example with `--json` (one film or a list), or it is the `film.json`
the `film` example writes: then the pictures are held against the demo too.
Needs demoparser2, numpy, pandas, pyarrow and numba. Players are printed as
numbers, in the order of the demo's Steam IDs; nothing printed names anyone.

Four questions, each apart from the others:
1. `claims`: is each attached claim true? (definitions: crates/film/src/claim.rs)
2. `facts`: what does the sentence itself say, whatever is attached: is that true, and does a claim cover it?
   Words that sound like a fact and that nothing here can read are reported too.
3. `fair`: is the blame fair, are causes knowable, are chances said as estimates?
4. `story`: does it fit what is shown and what happens next, whatever the claims say (story.py)?
`--spoil` corrupts the scripts on purpose and counts how many corruptions are caught.
"""
import argparse
import collections
import json
import math
import re
import sys
import time
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
from demo_facts import CT, T, Facts, short  # noqa: E402
from said import N, NUMBERS, plain, value  # noqa: E402
from sight import Sight  # noqa: E402
from story import ENCORE, pictures, stories  # noqa: E402

METRE = 52.5
TRUE, FALSE, UNKNOWN = "true", "false", "cannot check"

# ---------------------------------------------------------------- words

PERCENT = rf"(about |under |over |)(?:{N})"


WEAPONS = {
    "ak": ["ak47"], "m4": ["m4a1", "m4a1_silencer"], "galil": ["galilar"], "famas": ["famas"], "aug": ["aug"], "krieg": ["sg556"], "awp": ["awp"],
    "scout": ["ssg08"], "auto-sniper": ["g3sg1", "scar20"], "mp9": ["mp9"], "mac-10": ["mac10"], "mp7": ["mp7"], "mp5": ["mp5sd"], "ump": ["ump45"],
    "p90": ["p90"], "bizon": ["bizon"], "negev": ["negev"], "nova": ["nova"], "auto-shotgun": ["xm1014"], "mag-7": ["mag7"], "sawed-off": ["sawedoff"],
    "glock": ["glock"], "p2000": ["hkp2000"], "usp": ["usp_silencer"], "p250": ["p250"], "dualies": ["elite"], "five-seven": ["fiveseven"],
    "tec-9": ["tec9"], "cz": ["cz75a"], "deagle": ["deagle"], "revolver": ["revolver"], "grenade": ["hegrenade"], "fire": ["inferno", "molotov", "incgrenade"],
    "knife": ["knife"],
}
WEAPON = r"\b(" + "|".join(sorted(map(re.escape, WEAPONS), key=len, reverse=True)) + r")\b"
# How the voice is given a weapon, back to how the caption has it.
SAID = {
    "a k": "ak", "m four": "m4", "awg": "aug", "auto sniper": "auto-sniper", "m p nine": "mp9", "mack ten": "mac-10", "m p seven": "mp7",
    "m p five": "mp5", "p ninety": "p90", "auto shotgun": "auto-shotgun", "mag seven": "mag-7", "sawed off": "sawed-off", "p two thousand": "p2000",
    "u s p": "usp", "p two fifty": "p250", "five seven": "five-seven", "teck nine": "tec-9", "c z": "cz",
}
SAID_WORDS = re.compile(r"\b(?:" + "|".join(sorted(SAID, key=len, reverse=True)) + r")\b")

# What players call a place, and the map's own names that can be meant.
PLACES = {
    "in window": ["SnipersNest"], "on a ramp": ["TRamp", "ARamp"], "in market": ["Shop"], "in the house": ["House"], "on catwalk": ["Catwalk"],
    "by the truck": ["Truck"], "on long": ["LongA", "Long"], "on short": ["ShortStairs"], "at b doors": ["BDoors"], "at mid doors": ["MidDoors"],
    "at long doors": ["LongDoors"], "outside long": ["OutsideLong"], "in the pit": ["Pit"], "in pit": ["Pit"], "on ramp": ["Ramp"], "outside tunnels": ["OutsideTunnel"],
    "on a site": ["BombsiteA"], "on b site": ["BombsiteB"], "in mid": ["Middle"], "at top mid": ["TopofMid"], "in second mid": ["SecondMid"],
    "in lower mid": ["LowerMid"], "in connector": ["Connector"], "in jungle": ["Jungle"], "on stairs": ["Stairs"], "in palace": ["PalaceInterior"],
    "in underpass": ["Underpass"], "in apartments": ["Apartments"], "in banana": ["Banana"], "in arch": ["Arch"], "in library": ["Library"],
    "on balcony": ["Balcony"], "in upper tunnels": ["UpperTunnel"], "in lower tunnels": ["LowerTunnel"], "in heaven": ["Heaven"], "in hell": ["Hell"],
    "in lobby": ["Lobby"], "in garage": ["Garage"], "in hut": ["Hut"], "at squeaky": ["Squeaky"], "in secret": ["Secret"], "in trophy": ["Trophy"],
    "in rafters": ["Rafters"], "in decon": ["Decon"], "in canal": ["Canal"], "in water": ["Water"], "in cave": ["Cave"], "in donut": ["Donut"],
    "in elbow": ["Elbow"], "outside": ["Outside"],
}
PLACE = r"\b(" + "|".join(sorted(map(re.escape, PLACES), key=len, reverse=True)) + r")\b"

# Whole sentences that say nothing about the match, each read by hand.
SAYINGS = """
good news first. then we need to talk.|first the one you'll want to show people. then the one you won't.|sit down. one of these is going to feel great.
compliment first. enjoy it while it lasts.|i watched it twice. for work.|then i kept watching, unfortunately.|let's enjoy that before i ruin it.
you never read my numbers.|no fireworks today. good. fireworks teach you nothing.|quiet game. those are the ones worth watching back.
i had to dig for this one. it was worth the shovel.|nobody would blame you for hiding.|i had to look twice.|that's what it was worth.
nobody claps for this. i do, quietly.|it's not much. it's honest work.|boring, useful, good. i like boring.
that's a brick. houses are made of those.|my coffee went cold watching that. worth it.|that's the round your friends hear about. repeatedly.
i'd stopped breathing. i'm told that's bad.|you make panic look like a plan.|calm hands. i'd bottle that and sell it.
somebody on your team is already taking credit for this.|that's nerve. i can't coach nerve.|i wrote one word in my notes. it's yes.
do that every week and i'll run out of jokes.|that's how it looks when you trust yourself.|clean. not much left for me to do here.
remember how that felt. then do it again.|good round. i said it. it's on record.|print that one. put it on the fridge.
that's worth an early night and no more queueing. you won't listen.|somebody taught you well. or nobody did. either way.|i've paid money to watch worse.
that's a round with your name on it.|if it's always like that, i'm overpaid.|nice. i'll deny i said so.|you can stop smiling now. no? fair enough.
that gets a nod. i don't nod much.|i've got nothing. honestly, nothing. next.|two for your scrapbook. this is the first.|put the popcorn down.|now for the bill.|enough sunshine.|right, the other one.
whoever just hit you knows exactly where you'll be. don't be there.
the second round of a fight goes to the one who's ready. that's rarely the one who's hurt.|when time works for you, every peek is a present.
the clock wins more rounds than any rifle. let it work.|with more players, a quiet round is a won round.
when you're up, an even trade is fine. a free kill isn't.|die next to a friend and it's a trade. die alone and it's a donation.
a teammate that far off can only watch. watching doesn't help.|you can win one duel. two at once is a lottery.
you've only got one crosshair. give it one job.|a grenade in your pocket has never helped anyone.
one flash turns a fair fight into an unfair one. i like unfair.|on that little health, any hit ends it. so let somebody else find out who's there.
low health is still a gun. it's just not a shield.|a rifle on the run shoots wherever it likes. that's rarely where you're looking.
half a second of standing still beats ten bullets of hoping.|drawing a gun takes about a second. you rarely get one.
you run faster without the gun. you also lose faster.|a flash passes in a moment. being dead takes longer.|if you can't see them, assume they can see you.
every degree you have to turn is time they spend shooting.|the best aim is the one that doesn't have to move.|some rounds just go wrong. that's allowed.
yes, i'm being fussy. you'll thank me later.|it's a detail. good players are made of details.|i haven't forgotten.|credit where it's due.
so it wasn't for nothing.|that softens it.|thank them.|i'll be gentle.|most people lose this one.|i'm only picking at how.|so, gently.
i had my red pen ready. didn't need it.|no lecture today. i looked, believe me.|to be fair,
i'd send flowers.|normally there's a second half, where i complain. i went looking. there's nothing in there worth your time.
this is the bit where i pull you apart. i looked for a reason, and i'm annoyed to say i've none.|i like independence. just not there.|it's warmer.
one round i'd frame. one i'd rather discuss.|not a highlight reel. but i'd build on it.|you won't frame it. i'd still keep it.
there are worse ways to spend a minute of your life.|i've seen people clip less.|that's a good habit pretending to be a good day.|you can put that one on a t-shirt.
and there's another round after it.|i've got a second one, too.|now, a second helping.|i'd have saved. i'd have been wrong.
""".replace("\n", "|").strip("|").split("|")
# How a film ends: advice and goodbyes, each read by hand. Anything else there is looked at like the rest.
ENDINGS = {
    'so, next time: hit once, move once. never the same fight from the same spot.',
    'one thing for next time. somebody hurts you, change your angle before you go again.',
    "homework. after you're hit, the next peek comes from somewhere else. or from someone else.",
    'write this down. hurt means move. revenge can wait.',
    "homework. when the clock's on your side, pick a corner, and stay in it.",
    "so, next time the clock's yours, do nothing. do it really well.",
    "next time you're up on players, hold your angle and make them take the risk.",
    'one thing for next time. ahead on players? then stay with one of them.',
    'one thing for next time. before you step out, find your nearest teammate. too far? wait.',
    'so, next time, count to three and let a teammate catch up. then go together.',
    'homework. stay close enough to a teammate that they could finish your fight.',
    "next time, say it out loud: who's coming with me? if it's nobody, neither are you.",
    'one thing for next time. look at the map before you look at the enemy.',
    "so, next time you're that far out, turn around. boring, i know. works, too.",
    "write this down. two together, always. you're allowed to be second.",
    'next time, step out so only one of them can see you. then do the next one.',
    'one thing for next time. one corner, one enemy, one fight.',
    'homework. before you step out, ask who else can see that spot.',
    'so, next time, take it in slices. the wall is your friend, lean on it.',
    'homework. before you take the fight, throw something at it.',
    'so, next time: grenade first, fight second.',
    'write this down. if the round gets loud, your grenades should be gone already.',
    'one thing for next time. pick one grenade at the start, and decide where it goes.',
    "next time, don't save it for later. later is where grenades go to die.",
    "so, next time you hear yourself think, i'll keep this one: throw it.",
    "next time you're that low, be the second one out. let the healthy one go first.",
    'one thing for next time. low on health? hold a corner, and let them come.',
    'write this down. stop, then shoot. in that order.',
    'so, next time: tap the opposite key, feel the stop, then fire.',
    'homework. ten minutes of stopping before shooting. dull. worth it.',
    'one thing for next time. feet first, trigger second.',
    "so, next time: if nobody could finish that fight for you, don't start it.",
    "next time, stand still for one bullet. just one. it's usually enough.",
    'write this down. gun out before the corner, not after it.',
    "so, next time: if someone could be there, the gun's already in your hands.",
    "next time you're blind, step back behind something and count to two.",
    'one thing for next time. blind means back, not forward.',
    'one thing for next time. put your crosshair where a head will be, then step out.',
    'so, next time: aim at the corner first, then go round it.',
    'so nothing dramatic for next time. after every kill, move a step before you look again.',
    "one small thing for next time. when a fight's done, reload behind something, then look.",
    "and keep a note of what you did well. it's easier to repeat that way.",
    'if you want homework: watch this one back, and count how often you stood still.',
    'go on. queue up.',
    "that's it. see you after the next one.",
    "do that, and i'll have to find a new complaint.",
    "that's all. good game.",
    "one habit. i'll be watching.",
    'simple. annoying, but simple.',
    'off you go. make me proud, or at least less busy.',
    'now drink some water. then queue.',
    'try it once. then try it when it matters.',
    "i'll be here. i'm always here.",
    'class dismissed.',
    "you've got this. i've got my notes.",
    'until next time. bring a good round.',
    "that's one thing. i had a list, i was being kind.",
    'go and win something.',
    'come back with a worse mistake. no, wait. a smaller one.',
    'same time next match?',
    'good talk. mostly me, but good.',
    "send this to a teammate. they've got habits too.",
    "fix that, and we'll argue about something smaller.",
    'right. back to work, both of us.',
    "and smile. it's a game.",
    "i believe in you. it's in my contract.",
    'end of lecture. go play.',
    "i'm not here to shout about this one. it's just the one that hurt.",
    'no lecture on this one. it stung, so watch it anyway.',
    "normally there's a second half, where i complain. today you get one round, and an early finish.",
    "this is the bit where i usually pull you apart. not today. i'll save my voice.",
    "and there's another one i'd keep.",
    "one more, because it's worth it.",
    'next one.',
    "that wasn't the only one.",
    'the complaining can wait.',
    'i marked that one as well.',
    'stay there.',
    'worth a look too.',
    'no shouting today. two good ones, and this is the first.',
    "i've picked two. you come out of both quite well.",
    'two rounds, one minute. try not to look smug.',
    'you get two compliments today. here comes the first.',
    'bring this up next time somebody blames you. there are two of them.',
    "two rounds i'd show the others. this is the first.",
    'you could sit down with a coffee.',
    'look at your feet.',
    'one match at a time. see you soon.',
    'if it works, it was my idea.',
    "one thing for next time. before a round starts, say out loud what you'll do first.",
    "so, next time you're winning a fight, ask who heard it. then move.",
    'homework anyway. pick one of those fights, and find a safer way to win it.',
    'one small thing. tell your team what you see, before you shoot at it.',
    "for next time: after a good round, play the next one a little slower. that's where people give it back.",
    'next time you win the first fight, stop. breathe. then pick the second one.',
    "one thing to try. learn a single new grenade this week. just one. use it until it's boring.",
    'homework, if you must. play five minutes of aim practice before you queue, not after you lose.',
    'so, keep doing that. and keep your crosshair at head height on the way there.',
    "one thing for next time. when you've found a spot that works, use it once, then find another.",
    'next time, look at the clock before each fight. it often tells you whether you need it.',
    'a small one for next time. listen for one second before you turn a corner.',
    'two rounds, no complaints. i hardly know what to do with myself.',
    "so that's twice. once is luck. twice, i start taking notes.",
    "two good ones. i had a whole speech ready, and now i can't use it.",
    "two for the collection. i'd still like a third.",
    "that's two i'd keep. don't let it go to your head. a little is fine.",
    "good twice in one match. your secret's out.",
    'two rounds worth watching. most people would settle for one.',
    "i'm meant to balance praise with criticism. today the scales are broken.",
    'so. one to keep, one to fix.',
    'we start with the one that hurts. it gets better.',
    "bad news first. i've saved something nice for the end.",
    "medicine first. there's sugar after it.",
    'this one stings. stay for the round after it.',
    'you asked for honest. we start with this one.',
    "first the one you'd rather forget. then the one you wouldn't.",
    "two rounds you'd rather i didn't show. so here they are.",
    'no compliments today. two rounds, both fixable.',
    "i've picked two. you won't enjoy either. you might enjoy the next match.",
    'two rounds, two lessons, one minute. sit up straight.',
    "this isn't the film you send to your friends. it's the useful one.",
    "you asked for honest. i've brought two.",
    "so that's two. both fixable. i only bring up the fixable ones.",
    "two to learn from. here's the one i'd start with.",
    "that's two. i've seen worse. i've seen much worse.",
    'two rounds, same player. the next one can look different.',
    'one to fix, one to keep. back to the first one.',
    "that's the nice part over. now, about that first round.",
    "same hands in both. that's the encouraging part. so, the first one.",
    'keep the second one. learn from the first.',
    'one to forget, one to keep.',
    "one that hurt, one that didn't. most matches are like that.",
    'forget the first one. keep the second.',
    "now the one i'd keep.",
    "and here's the good one.",
    'better now.',
    'as promised, something nicer.',
    'i liked this one.',
    "good round, bad round, same hands. that's the encouraging part.",
    'keep the first one. learn from the second.',
    "the good one's no accident. the other one's no disaster.",
}
# Sentences that say nothing a demo could contradict.
OPINIONS = [re.compile(re.escape(s)) for s in sorted(SAYINGS, key=len, reverse=True)] + [re.compile(p) for p in (
    r"\bi'd [^.?!]*[.?!]", r"\bi (?:may|tried|came|won't|looked|admire)\b[^.?!]*[.?!]", r"you've made that difficult\.", r"\. nothing\.$", r"don't get used to it\.",
    r"two rounds i liked\.", r"two rounds\. one made me smile\. one didn't\.", r"one round i'd frame\. one i'd rather discuss\.",
    r"i've got one round to praise, and one to talk about\.", r"most people would save\.", r"\bthe good one first\.", r"now the expensive one\.",
    r"this one's short on glory\. it's long on useful\.", r"not one for the trophy cabinet\.", r"tough one to film\. easy one to learn from\.",
    r"this is the good you\. the other one's coming up\.", r"if you show your friends one round, show them this one\.", r"that's the player i want every round\.",
    r"no notes\. enjoy that, it won't last\.", r"one habit\. i'll be watching\.", r"buy them something\.", r"you can't take it with you\.", r"we'll get to the bad part\.",
    r"and i still have a complaint\.", r"then there's the other round\.", r"it was never going to win this one\.", r"brave\.", r"very sporting\.", r"it doesn't shoot\.",
    r"now, i went looking for an expensive mistake, and found none worth your time\.", r"i've nothing good enough\.", r"same player,", r"my numbers were wrong\.",
    r"i'm picking on this one, and gently\.", r"this is the death i'd pick on, and i can't be too hard on you for it\.", r"it's just the one that stung\.",
    r"that's a long way to run for a trade\.", r"remember that in a second\.", r"you did your part\.", r"what you did in it still counts\.", r"they need something to happen\.", r"they had to come to you\.", r"they had to hurry, not you\.",
    r"one small thing\b[^.]*\.", r"(?<=[.] )now it's (?=[a-z]+ percent\?)", r"watch what you do here\.", r"have another one instead", r"that makes it", r"i'll allow it\.", r"you'd (?:already )?made (?:it expensive|them pay)(?: first)?\.", r"for long\.", r"worth it\.", r"still sign for that trade\.", r"you weren't done, either\.",
)]
# Words that state something: left over, they were not understood.
FACTUAL = re.compile("|".join([
    r"\b(?:" + "|".join(sorted((w for w in NUMBERS if w not in ("one", "nothing")), key=len, reverse=True)) + r")\b", r"\d", WEAPON, PLACE,
    r"\b(?:headshot|alone|teammates?|trades?|traded|percent|metres?|seconds?|rounds?|won|lost|wins?|bomb|defuse|plants?|planted|blind|flash(?:es)?|smokes?|"
    r"molotovs?|health|damage|running|run|crosshair|degrees|step(?:ping)? out|see|kills?|killed|against|ahead|enem(?:y|ies)|first|last|clock|died?|dead|standing|shot)\b",
]))
BANNED = re.compile(r"\b(?:cheat\w*|hack\w*|aim ?bot|wall ?hack\w*|walls|sus|suspicious\w*|lock(?:ed)? on|scripts?|smurf\w*|boost\w*|report(?:ed)?)\b")
# Nobody can know these from a demo.
MINDS = re.compile(r"\b(?:you (?:panicked|thought|wanted|forgot|got scared|got greedy|tilted|heard|didn't hear|saw|knew where|expected|were nervous)|because you|on purpose|you didn't look)\b")


def percent(chance):
    """As the sentence should have it: (word before, number)."""
    five = math.floor(chance * 20 + 0.5) * 5
    return ("", 0) if chance <= 0 else ("under ", 5) if five == 0 else ("over ", 95) if five == 100 else ("about ", five)


# ---------------------------------------------------------------- claims

class Claims:
    """Is a claim true, by its definition? `(verdict, what the demo has)`."""

    def __init__(self, facts, sight):
        self.f, self.sight = facts, sight
        # The T side's chance by the app's engine, asked a second time: (round, tick) to 0..1.
        self.chances = {}

    def check(self, claim):
        try:
            verdict = getattr(self, claim["says"])(claim)
        except (TypeError, KeyError, AttributeError) as why:
            return FALSE, f"the demo has nothing of the kind ({type(why).__name__})"
        if isinstance(verdict[0], (bool, np.bool_)):
            return (TRUE if verdict[0] else FALSE), verdict[1]
        return verdict

    def of_round(self, c):
        r = self.f.rounds.get(c["round"])
        if r is None:
            raise KeyError(c["round"])
        return r

    def killed(self, c):
        there = [d for d in self.of_round(c).deaths if d["tick"] == c["tick"]]
        same = lambda d: (d["killer"] or 0, d["victim"], d["weapon"], d["headshot"]) == (c["killer"], c["victim"], short(c["weapon"]), c["headshot"])
        return any(map(same, there)), f"kills then: {[(d['weapon'], d['headshot']) for d in there]}"

    def kills_between(self, c):
        r = self.f.round_at(c["from"])
        n = len([d for d in self.f.kills(r, c["player"], c["from"], c["to"])])
        ends = {d["tick"] for d in self.f.kills(r, c["player"])}
        if r.plant and r.plant[1] == c["player"]:
            ends.add(r.plant[0])
        # From a kill or their plant to a kill, or all that came after one until the round was decided.
        fits = {c["from"], c["to"]} <= ends or c["from"] - 1 in ends and c["to"] == r.end
        return n == c["count"] and fits, f"{n} kills"

    def kills_in_round(self, c):
        n = len(self.f.kills(self.of_round(c), c["player"]))
        return n == c["count"], f"{n} kills"

    def first_kill(self, c):
        first = min(d["tick"] for d in self.of_round(c).deaths)
        return first == c["tick"], f"first death at {first}"

    def seconds(self, c):
        s = (c["to"] - c["from"]) / self.f.rate
        return abs(s - c["seconds"]) < 0.02, f"{s:.2f}"

    def alive(self, c):
        there = self.f.counts(c["tick"], c["player"])
        return there == (c["own"], c["enemies"]), f"{there[0]} against {there[1]}"

    def at(self, c):
        place = self.f.get("place", c["tick"], c["player"])
        right = place == c["place"].replace(" ", "") and self.f.lives(c["tick"], c["player"])
        return right and place in PLACES.get(c["called"].lower(), []), f"{place}"

    def planted(self, c):
        return self.of_round(c).plant == (c["tick"], c["player"]), "plant at another moment or by another"

    def defused(self, c):
        return self.of_round(c).defused == (c["tick"], c["player"]), "defuse at another moment or by another"

    def bomb_down(self, c):
        r = self.f.round_at(c["tick"])
        over = r.exploded or r.defused
        planted = r.plant[0] if r.plant and r.plant[0] <= c["tick"] and not (over and over[0] <= c["tick"]) else None
        return planted == c["planted_at"], f"planted at {planted}"

    def time_left(self, c):
        on, left = self.f.clock(c["tick"])
        left = max(left, 0.0)
        return on == ("bomb" if c["on_bomb"] else "round") and abs(left - c["seconds"]) < 0.35, f"{left:.1f} on the {on}"

    def health(self, c):
        health = self.f.get("health", c["tick"], c["player"])
        return health == c["health"], f"{health}"

    def damage(self, c):
        total = sum(h["damage"] for h in self.f.hurts if h["by"] == c["by"] and h["who"] == c["who"] and c["from"] <= h["tick"] <= c["to"])
        return total == c["damage"], f"{total}"

    def distance(self, c):
        units = self.f.distance(c["tick"], c["a"], c["b"])
        return abs(units - c["units"]) <= 6, f"{units:.0f} units"

    def nearest_teammate(self, c):
        units, mate = self.f.nearest_mate(c["tick"], c["player"])
        return mate == c["teammate"] and abs(units - c["units"]) <= 6, f"{units:.0f} units{'' if mate == c['teammate'] else ', another teammate'}"

    def speed(self, c):
        # The recording has its own number, which may be a tick ahead of where they are.
        near = [s for t in (-1, 0, 1) if (s := self.f.speed(c["tick"] + t, c["player"])) is not None]
        return min(abs(s - c["speed"]) for s in near) <= 12, " ".join(f"{s:.0f}" for s in near)

    def holding(self, c):
        held = {short(self.f.get("weapon", c["tick"] - back, c["player"])) for back in (0, 1)}
        return short(c["weapon"]) in held, f"{held}"

    def has_bomb(self, c):
        items = self.f.bags.get((c["tick"], c["player"]))
        return (UNKNOWN, "the bag was not read at that tick") if items is None else ("c4" in items, f"{'c4' in items}")

    def grenades(self, c):
        bag = self.f.grenades(c["tick"], c["player"])
        if bag is None:
            return UNKNOWN, "the bag was not read at that tick"
        return bag == (c["flashes"], c["smokes"], c["hes"], c["fires"]), f"{bag}"

    def first_shot(self, c):
        shots = self.f.shots(c["player"], c["since"], c["tick"] + 640)
        if not shots:
            return False, "no shot"
        held = short(shots[0][1])
        same = held == short(c["weapon"]) or {held, short(c["weapon"])} in ({"m4a1", "m4a1_silencer"}, {"usp_silencer", "hkp2000"}, {"deagle", "revolver"})
        return abs(shots[0][0] - c["tick"]) <= 1 and same, f"first shot at {shots[0]}"

    def blind(self, c):
        on = [e for e in self.f.events["player_blind"] if int(e["user_steamid"]) == c["player"] and abs(int(e["tick"]) - c["from"]) <= 1]
        fits = lambda e: abs(e["blind_duration"] - c["seconds"]) < 0.05 and int(e["attacker_steamid"] or 0) == (c["by"] or 0)
        return any(map(fits, on)) and (c["tick"] - c["from"]) / self.f.rate < c["seconds"], f"{[round(e['blind_duration'], 1) for e in on]}"

    def line_opened(self, c):
        if self.sight is None:
            return UNKNOWN, "no map"
        tick, a, b = c["tick"], c["player"], c["enemy"]
        # Clear at the tick give or take a step, and shut in the second before.
        if not any(self.sight.line(tick + d, a, b) for d in range(-2, 5)):
            return False, "no clear line then"
        clear = [t for t in range(tick - 62, tick - 4, 2) if self.sight.line(t, a, b)]
        mine, theirs = self.sight.across(tick, a, b), self.sight.across(tick, b, a)
        moved = self.f.came(a, tick, tick + 640)
        stepped = mine >= 60 and mine > theirs and moved >= 0.9
        if clear:
            return False, f"the line was clear already {(tick - clear[0]) / 64:.1f} s before"
        close = abs(mine - theirs) < 15 or abs(mine - 60) < 8
        # Not claimed is not denied: whose steps it was can be open.
        return stepped or close and moved >= 0.9 or not c["stepped_out"], f"across: {mine:.0f} against {theirs:.0f}, came {moved:.1f} m"

    def seen_by(self, c):
        if self.sight is None:
            return UNKNOWN, "no map"
        seen = [self.sight.seen_by(c["tick"] + d, c["player"]) for d in (0, -1, 1, -2, 2)]
        able = [{e for e in s if not self.f.blind(c["tick"] + d, e)} for s, d in zip(seen, (0, -1, 1, -2, 2))]
        return set(c["enemies"]) in able, f"seen by {len(able[0])}, and {len(seen[0]) - len(able[0])} blind"

    def crosshair_off(self, c):
        degrees, _ = self.sight.aim(c["tick"], c["player"], c["enemy"])
        return abs(degrees - c["degrees"]) <= 2.0, f"{degrees:.0f}"

    def not_traded(self, c):
        r = self.f.round_at(c["tick"])
        own = self.f.death_of(r, c["victim"])
        right = own and own["tick"] == c["tick"] and own["killer"] == c["killer"]
        until = c["tick"] + c["seconds"] * self.f.rate
        fell = next((d for d in r.deaths if d["victim"] == c["killer"] and c["tick"] - 8 <= d["tick"] <= until), None)
        by_mate = fell and self.f.side(r, fell["killer"]) == self.f.side(r, c["victim"])
        return bool(right) and not by_mate and c["seconds"] >= 3, "traded" if by_mate else "another death"

    def round_won(self, c):
        r = self.of_round(c)
        won = (r.winner == "CT") == (self.f.side(r, c["player"]) == CT)
        return r.winner == c["winner"] and won == c["won"], f"{r.winner} won"

    def score(self, c):
        there = self.f.score(self.of_round(c), c["player"])
        return there == (c["own"], c["other"]), f"{there}"

    def win_chance(self, c):
        r = self.of_round(c)
        if not r.live <= c["tick"] <= r.last or not 0 <= c["chance"] <= 1 or self.f.side(r, c["player"]) is None:
            return False, "outside the round"
        if c["tick"] >= r.end:
            won = (r.winner == "CT") == (self.f.side(r, c["player"]) == CT)
            return c["chance"] == float(won), f"decided: {float(won)}"
        asked = self.chances.get((c["round"], c["tick"]))
        if asked is not None:
            asked = asked if self.f.side(r, c["player"]) == T else 1 - asked
            return abs(asked - c["chance"]) < 0.002, f"the engine says {asked:.2f}"
        own, enemies = self.f.counts(c["tick"], c["player"])
        if not r.plant and ((own >= enemies + 2 and c["chance"] < 0.4) or (enemies >= own + 2 and c["chance"] > 0.6)):
            return False, f"{c['chance']:.2f} with {own} against {enemies}"
        return UNKNOWN, "only the app's engine knows"


# ---------------------------------------------------------------- the sentence itself

class Fact:
    """Something a sentence says: whether the demo agrees, and whether a claim says it too."""

    def __init__(self, kind, words, true, demo, covered):
        self.kind, self.words, self.true, self.demo, self.covered = kind, words.strip(), true, demo, covered


class Sentence:
    """Reads one line. Everything is judged at the tick the picture shows, from the demo alone."""

    def __init__(self, checker, film, line, before):
        self.f, self.sight, self.hero = checker.f, checker.sight, film["hero"]
        self.line, self.before = line, before
        self.t = line["about"]
        self.r = self.f.round_at(self.t)
        self.text = plain(line["text"])
        self.left = self.text
        self.facts, self.notes = [], []
        self.part = line["part"]
        # The hero's kill or death this line is about.
        self.kills = self.f.kills(self.r, self.hero) if self.r else []
        self.kill = next((k for k in self.kills if k["tick"] == self.t), None)
        death = self.f.death_of(self.r, self.hero) if self.r else None
        self.death = death if death and self.part == "Mistake" else None
        self.last = self.t  # Where the sentence's "that makes it" is counted.

    # Reading.
    def find(self, pattern):
        """Every match in what is left, each taken out."""
        out = []
        while m := re.search(pattern, self.left):
            out.append(m)
            self.left = self.left[: m.start()] + " ~ " + self.left[m.end():]
        return out

    def say(self, kind, m, true, demo, covers=None):
        words = m if isinstance(m, str) else m.group(0)
        # Asked at once: `covers` looks at the loop it was made in.
        covered = covers is None or any(self.covered(covers, c) for c in self.line["claims"])
        self.facts.append(Fact(kind, words, None if true is None else bool(true), str(demo), covered))

    @staticmethod
    def covered(covers, claim):
        try:
            return bool(covers(claim))
        except (KeyError, TypeError):
            return False

    def read(self):
        if self.r is None or self.r.number != self.line["round"]:
            self.say("round", self.text, False, f"the line is about a moment in round {self.r and self.r.number}")
        if self.r is None:
            return self
        for step in (self.opinions, self.afterwards, self.round_and_score, self.around_it, self.death_and_blame, self.kill_groups, self.single_kills, self.objectives, self.endings,
                     self.numbers, self.chances, self.wounds, self.weapons_places_metres):
            step()
        for m in re.finditer(FACTUAL, self.left):
            self.say("unread", m.group(0), None, "nothing here understands this")
        return self

    def opinions(self):
        if self.text in ENDINGS:
            self.left = ""
        # "Now the expensive one" and the like claim that there is a mistake to come.
        for pattern in OPINIONS:
            self.left = pattern.sub(" ", self.left)

    def afterwards(self):
        """The rest of a round after the player's best moment: their own death, more kills, an end some time later."""
        f, h, r = self.f, self.hero, self.r
        death = f.death_of(r, h)
        theirs = death and f.enemies(r, death["killer"], h)
        fell = lambda c: death and c["says"] == "killed" and c["victim"] == h and c["tick"] == death["tick"]
        last = max((k["tick"] for k in self.kills if k["tick"] <= self.t), default=self.t)
        for m in self.find(r"(?:then )?(?:somebody|someone) gets you back|they get you (?:straight|right) after|(?:and )?then it's your turn to go down|they get you, too|you don't walk away from it(?: yourself)?"):
            by = theirs or "walk away" in m[0]
            # Only the walking away says nothing about a kill: it may follow the player's own plant or defuse.
            bomb = [(x[0], what) for x, what in ((r.plant, "plant"), (r.defused, "defuse")) if x and x[1] == h and last < x[0] <= self.t]
            own, what = max(bomb) if bomb and "walk away" in m[0] else (last, "kill")
            self.say("fell after", m, by and own <= death["tick"] <= own + 256, death and f"dies {(death['tick'] - own) / 64:.1f} s after their last {what}", fell)
        for m in self.find(r"it's all over by the time you go down\. doesn't count|you go down as well, after it's over\. i'm not counting that"):
            self.say("fell after it was over", m, death and death["tick"] >= r.end and not theirs, death and f"dies {(death['tick'] - r.end) / 64:.1f} s after the end", fell)
        for m in self.find(r"they do get you before the end|you don't see the end of it"):
            self.say("fell later", m, theirs and self.t <= death["tick"] < r.end, death and f"dies {(r.end - death['tick']) / 64:.1f} s before the end", fell)
        for m in self.find(rf"\b{N} more from you|\byou add {N} more"):
            n, more = value(m[1] or m[2]), [k for k in self.kills if k["tick"] > self.t]
            self.say("kills", m, n == len(more), f"{len(more)} after this", lambda c: c["says"] in ("kills_between", "kills_in_round") and c["player"] == h and c["count"] == n)
        side = r"(?:your (?:side|team)|you)"
        wins = rf"{side} (?:closes?|finish(?:es)?|wraps?) it(?: out| off| up)?|{side} (?:does it, and wins|does, and it's a win|wins it)|(?:then )?the round's won|it still ends up won"
        loses = r"they (?:close|finish|wrap) it(?: out| off| up)?|(?:then )?the round's (?:lost|theirs)"
        for won, said in ((True, wins), (False, loses)):
            for m in self.find(rf"(?:it takes another {N} seconds?\. )?(?:{said})(?: {N} seconds? later)?|{N} seconds? later,? (?:{said})"):
                self.result(m, won)
                if words := next((g for g in m.groups() if g), None):
                    n, took = value(words), (r.end - self.t) / 64
                    self.say("decided later", m, abs(took - n) <= 1, f"decided {took:.1f} s later", lambda c: c["says"] == "seconds" and c["to"] == r.end and math.floor(c["seconds"] + 0.5) == n)
        for m in self.find(r"there's still work to do(?: after that)?|the rest takes a while"):
            self.say("decided later", m, r.end - self.t > 6 * 64, f"decided {(r.end - self.t) / 64:.1f} s later")

    def round_and_score(self):
        for m in self.find(rf"\bround {N}\b"):
            n = value(m[1])
            self.say("round", m, n == self.r.number, self.r.number, lambda c, n=n: c["says"] == "score" and c["round"] == n)
        score = self.f.score(self.r, self.hero)
        won = lambda own, other: lambda c: c["says"] == "score" and (c["own"], c["other"]) == (own, other)
        for m in self.find(rf"\b(up|down) {N} to {N}\b"):
            high, low = value(m[2]), value(m[3])
            said = (high, low) if m[1] == "up" else (low, high)
            self.say("score", m, said == score and high > low, score, won(*said))
        for m in self.find(rf"\b{N} all\b"):
            self.say("score", m, (value(m[1]),) * 2 == score, score, won(value(m[1]), value(m[1])))

    def around_it(self):
        """What speaks for or against the player, beside the fight itself."""
        f, h, d, r = self.f, self.hero, self.death, self.r
        at = d["tick"] if d else self.t
        for m in self.find(rf"you're on {N} health, too|^with {N} health\b"):
            n, health = value(m[1] or m[2]), f.get("health", self.t, h)
            self.say("health", m, health == n, health, lambda c: c["says"] == "health" and c["player"] == h and c["health"] == n)
        for m in self.find(r"there's a flash still in your eyes, and you get one anyway|half blind, and you still find one"):
            blind = f.blind(self.t, h)
            left = blind and blind[2] - (self.t - blind[0]) / 64
            self.say("blind", m, blind and left >= 0.75, f"{left:.1f} s left" if blind else "not blind", lambda c: c["says"] == "blind" and c["player"] == h)
            self.say("kill", m, self.kill is not None, "no kill of the player's here", self.kill_claim(self.kill) if self.kill else lambda c: False)
        if d is None:
            return
        side = f.side(r, h)
        for m in self.find(r"they flash you first, and i can't blame you for a white screen|you're blind here, and it's their flash"):
            blind = f.blind(at - 1, h)
            left = blind and blind[2] - (at - blind[0]) / 64
            self.say("blind", m, blind and left >= 0.75 and f.enemies(r, blind[1], h), f"{left:.1f} s left" if blind else "not blind", lambda c: c["says"] == "blind" and c["player"] == h)
        bomb = lambda down: lambda c: c["says"] == "bomb_down" and (c["planted_at"] is not None) == down
        plant = r.plant and r.plant[0] <= self.t
        for m in self.find(r"the bomb was ticking, somebody had to go|the bomb's down, and it isn't yours\. you have to go"):
            self.say("bomb down", m, plant and side == CT, "planted" if plant else "not planted", bomb(True))
        for m in self.find(rf"there's {N} seconds? on the clock\. somebody had to go"):
            self.say("no bomb down", m, not plant and side == T, "planted" if plant else "not planted", bomb(False))
            self.clock(m, "round", value(m[1]))
        for m in self.find(rf"you're the last one left, {N} against {N}|on your own, {N} against {N}"):
            own, other = (value(g) for g in m.groups() if g)
            there = f.counts(self.t, h)
            self.say("alone", m, own == 1 and (own, other) == there, there, self.alive_claim(own, other, self.t))
        for m in self.find(r"and the bomb drops with you|you had the bomb, too\. now it's on the floor"):
            items = f.bags.get((at - 1, h))
            self.say("bomb lost", m, items and "c4" in items and self.t == at, items and "c4" in items, lambda c: c["says"] == "has_bomb" and c["player"] == h)
        mates = [x for x in r.deaths if x["victim"] == d["killer"] and x["killer"] != h and at - 8 <= x["tick"] <= at + 384 and f.side(r, x["killer"]) == side]
        for m in self.find(rf"(?:a teammate gets them back|your team trades it) inside {N} seconds?|inside {N} seconds? a teammate evens it up"):
            n = value(m[1] or m[2])
            took = (mates[0]["tick"] - at) / 64 if mates else None
            self.say("traded", m, took is not None and max(math.ceil(took), 1) == n, took, lambda c: mates and c["says"] == "killed" and c["tick"] == mates[0]["tick"] and c["victim"] == d["killer"])
            self.say("within", m, took is not None and took <= n, took, self.within_claim(n))
        mine = [k for k in f.kills(r, h) if at - 5.1 * 64 <= k["tick"] <= at]
        for m in self.find(r"you'd just taken one of them down|you did get one first|one of theirs went just before you"):
            self.say("got one", m, mine, f"{len(mine)} in the 5 s before", lambda c: c["says"] == "killed" and c["killer"] == h and any(k["tick"] == c["tick"] for k in mine))

    # What went wrong.
    def fight(self):
        """My own reading of when the line to the killer opened."""
        if not hasattr(self, "_fight"):
            d = self.death
            self._fight = self.sight.opened(self.hero, d["killer"], d["tick"]) if self.sight and d and d["killer"] else None
        return self._fight

    def near(self, there, ok):
        """The value at the picture's moment, or up to 4 s before it, while it was still the same scene."""
        now = there(self.t)
        if ok(now):
            return True, now
        return any(ok(there(t)) for t in range(self.t - 256, self.t, 8)), now

    def death_and_blame(self):
        d, h, f = self.death, self.hero, self.f
        if d is None:
            return
        at, killer = d["tick"], d["killer"]
        foe = lambda c: killer in (c.get("enemy"), c.get("killer"), c.get("by"))
        hurts = [x for x in f.hurts if x["who"] == h and x["by"] == killer and self.r.live <= x["tick"] < at]

        def took(m, n):
            opened = self.fight() or at
            earlier = [x for x in hurts if x["tick"] < opened]
            sums = {sum(x["damage"] for x in earlier[i:]) for i in range(len(earlier))}
            self.say("damage", m, n in sums, sums, lambda c: c["says"] == "damage" and c["by"] == killer and c["who"] == h and c["damage"] == n)
            if earlier and {x["weapon"] for x in earlier} <= {"hegrenade", "inferno", "molotov", "incgrenade"} and re.search("again|same", self.text):
                self.say("again", m, False, "only their grenade or fire had hurt the player: there was no first fight to go back to")
            if "seconds ago" in self.text and earlier and at - earlier[-1]["tick"] > 15 * 64:
                self.say("seconds ago", m, False, f"{(at - earlier[-1]['tick']) / 64:.0f} s before")

        for pattern in (rf"already took {N} health off you", rf"{N} damage from this very enemy, seconds ago", rf"already hit you for {N}"):
            for m in self.find(pattern):
                took(m, value(m[1]))
        for m in self.find(rf"on {N} health because of this player"):
            n = value(m[1])
            # What this enemy had taken by then: a later hit is not why they are on this much now.
            theirs = lambda t: (f.get("health", t, h), sum(x["damage"] for x in hurts if x["tick"] <= t))
            ok, (health, total) = self.near(theirs, lambda v: v == (n, 100 - n))
            self.say("health", m, ok, f"{health}, {total} taken by this enemy until then", lambda c: c["says"] == "health" and c["health"] == n)
            self.say("damage", m, ok, total, lambda c: c["says"] == "damage" and c["by"] == killer and c["damage"] == 100 - n)
        self.left = re.sub(r"this enemy|the same enemy who'd|to the same (?:one|player)|to them again", " ", self.left)

        for m in self.find(rf"(?:you're |^|\. )on {N}(?: health)?\b|(?:^|\. ){N} health\b"):
            n = value(m[1] or m[2])
            ok, health = self.near(lambda t: f.get("health", t, h), lambda v: v == n)
            self.say("health", m, ok, health, lambda c: c["says"] == "health" and c["player"] == h and c["health"] == n)
        for m in self.find(rf"{N} teammates? still (?:alive|up)"):
            n = value(m[1])
            mates = f.counts(self.t, h)[0] - 1
            self.say("teammates", m, n == mates, mates, lambda c: c["says"] == "alive" and c["player"] == h and c["own"] == n + 1)

        for m in self.find(rf"(?:that was a round with )?{N} players? more\b(?: than they did| on your side| than them)?"):
            own, enemies = f.counts(at - 1, h)
            self.say("lead", m, own - enemies == value(m[1]), f"{own} against {enemies}", lambda c: c["says"] == "alive" and c["player"] == h and c["own"] - c["enemies"] == value(m[1]))
        for m in self.find(rf"nearest teammate(?: is|:) {N} metres?(?: away| off)?|{N} metres? to your nearest teammate"):
            n = value(m[1] or m[2])
            away = lambda t: (lambda near: near and near[0] / METRE)(f.nearest_mate(t, h))
            ok, now = self.near(away, lambda v: v is not None and abs(v - n) <= 0.6)
            self.say("nearest teammate", m, ok, now and round(now, 1), lambda c: c["says"] == "nearest_teammate" and c["player"] == h and round(c["units"] / METRE) == n)
        for m in self.find(r"(?:and )?no teammate's anywhere near"):
            near = f.nearest_mate(self.t, h)
            self.say("nobody near", m, near is None or near[0] / METRE >= 17, near and round(near[0] / METRE, 1), lambda c: c["says"] == "nearest_teammate" and c["player"] == h)
        self.left = re.sub(r"before you step out, check who's with you|(?:look at the gap|look around you)", " ", self.left)

        for m in self.find(rf"count who has a line to you\. {N} of them|{N} enemies can see you at once|in view of {N} enemies(?: together| at once)?|and {N} of them can see you"):
            n = value(next(g for g in m.groups() if g))
            if not self.sight:
                self.say("seen by", m, None, "no map")
                continue
            sets = [self.sight.seen_by(t, h) for t in range(self.t - 2, self.t + 3)]
            # Whoever is still blinded, however little is left of it, sees nobody.
            able = [{e for e in s if not f.blind(t, e)} for t, s in zip(range(self.t - 2, self.t + 3), sets)]
            self.say("seen by", m, any(len(s) == n for s in able), f"{len(able[2])}, and {len(sets[2]) - len(able[2])} blind",
                     lambda c: c["says"] == "seen_by" and c["player"] == h and len(c["enemies"]) == n)

        for m in self.find(r"(?:and )?(?:you're the one |you )?(?:step(?:ping)? out(?: first| anyway| on your own)?|go looking for them)(?: and offer it)?|one step out|than your team steps out|you take it for them"):
            opened = self.fight()
            if self.sight is None:
                self.say("stepped out", m, None, "no map")
            elif opened is None:
                self.say("stepped out", m, False, "never had a clear line to the killer")
            elif "looking for them" in m[0]:
                (far, nearer), (_, theirs) = f.went(h, killer, opened, around=True), f.went(killer, h, opened)
                self.say("went looking", m, far >= 2.8 and nearer >= 0.45 * far and theirs <= max(1.35 * nearer, 1.8),
                         f"{far:.1f} m in the 2 s before, {nearer:.1f} of it towards them, who came {theirs:.1f} m",
                         lambda c: c["says"] == "line_opened" and c["enemy"] == killer and abs(c["tick"] - opened) <= 8)
            else:
                mine, theirs = self.sight.across(opened, h, killer), self.sight.across(opened, killer, h)
                # Over the last quarter of a second, and over the last second.
                whose = [self.sight.who_opened(h, killer, opened, back) for back in (16, 64)]
                theirs_alone = any(by_them and not by_me for by_me, by_them in whose)
                came = f.came(h, opened, at)
                self.say("stepped out", m, mine >= 50 and came >= 0.9 and not theirs_alone,
                         f"across {mine:.0f}, the enemy {theirs:.0f}; came {came:.1f} m; " + ("the enemy's own steps opened the line" if theirs_alone else "the player's steps open it" if whose[0][0] else "both moved"),
                         lambda c: c["says"] == "line_opened" and c["stepped_out"] and c["enemy"] == killer and abs(c["tick"] - opened) <= 8)
            if opened is not None and re.search(r"\bagain\b|same (?:one|player)", self.text):
                last = max((x["tick"] for x in hurts if x["tick"] < opened), default=None)
                self.say("another fight", m, last is not None and opened - last >= 120, "never hit before" if last is None else f"last hit {(opened - last) / 64:.1f} s before: one fight")

        self.hands_and_feet(d)
        self.carried(d)

        bomb = lambda down: lambda c: c["says"] == "bomb_down" and (c["planted_at"] is not None) == down
        plant = self.r.plant and self.r.plant[0] <= self.t
        for m in self.find(rf"the bomb's (?:planted and ticking|down)(?:, {N} seconds? left on it)?"):
            self.say("bomb down", m, plant and f.side(self.r, h) == T, "planted" if plant else "not planted", bomb(True))
            if m[1]:
                self.clock(m, "bomb", value(m[1]))
        for m in self.find(rf"{N} seconds? on the clock, no bomb down|no bomb down, {N} seconds? left"):
            self.say("no bomb down", m, not plant and f.side(self.r, h) == CT, "planted" if plant else "not planted", bomb(False))
            self.clock(m, "round", value(m[1] or m[2]))
        self.left = re.sub(r"(?:the clock is|time's) on your side", " ", self.left)

        self.left = re.sub(r"\b(?:you're|you were|while) ahead,(?= [a-z-]+ against [a-z-]+)", " up,", self.left)
        for m in self.find(r"you've got more players than they have|more of you than of them"):
            own, enemies = f.counts(self.t, h)
            self.say("ahead", m, own > enemies, f"{own} against {enemies}", lambda c: c["says"] == "alive" and c["player"] == h and c["own"] > c["enemies"])
        for m in self.find(rf"(?: up, |you're |^){N} against {N}(?=\. you're up| up\b)|(?: up, ){N} against {N}"):
            own, other = (value(g) for g in m.groups() if g)
            there = f.counts(self.t, h)
            self.say("numbers", m, (own, other) == there and own > other, there, self.alive_claim(own, other))
        self.left = re.sub(r"next time you're up on players|you're up\b", " ", self.left)
        for m in self.find(r"they have to come to you, and you're running at them|and you're running at them\. it isn't a race|you run at them instead|no hurry at all, and you're running(?: at them)?"
                           r"|you're the one in a hurry|you're running at them while|you're running, with more players than they have"):
            speed, own = f.speed(self.t, h), f.counts(self.t, h)
            way = (f.feet(self.t, d["killer"]) - f.feet(self.t, h))[:2]
            planted = bool(self.r.plant and self.r.plant[0] <= self.t)
            time = planted == (f.side(self.r, h) == T) or "have to come" not in m[0] and f.clock(self.t)[1] >= 39
            right = speed > 130 and np.dot(f.velocity(self.t, h), way) > 0 and own[0] > own[1] and time
            self.say("running at them", m, right, f"{speed:.0f} units a second, {own[0]} against {own[1]}", lambda c: c["says"] == "speed" and c["player"] == h)

        for m in self.find(rf"{N} health, with {N} teammates? still alive\. that's for hiding, and you're out for a walk|look at your health\. {N}\. you've got {N} teammates? for this, and you keep moving"):
            n, mates = (value(g) for g in m.groups() if g)
            health, speed, own = f.get("health", self.t, h), f.speed(self.t, h), f.counts(self.t, h)[0]
            self.say("low", m, health == n and own - 1 == mates and speed > 90, f"{health}, {own - 1} teammates, {speed:.0f} units a second", lambda c: c["says"] == "health" and c["health"] == n)

        if self.t == at:
            self.dying(d)

    def dying(self, d):
        at, killer = d["tick"], d["killer"]
        death = lambda c: c["says"] == "killed" and c["tick"] == at and c["victim"] == self.hero and c["killer"] == killer
        for m in self.find(r"down you go|that's you done|and that's that|that's you, dead|you go down|takes you|gets you"):
            self.say("death", m, True, "dies here", death)
        for m in self.find(r"and nobody trades it back|nobody trades it"):
            fell = next((x for x in self.r.deaths if x["victim"] == killer and at - 8 <= x["tick"] <= at + 6 * 64), None)
            traded = fell and self.f.side(self.r, fell["killer"]) == self.f.side(self.r, self.hero)
            self.say("not traded", m, not traded, f"{(fell['tick'] - at) / 64:.1f} s later" if fell else "the killer lives on",
                     lambda c: c["says"] == "not_traded" and c["victim"] == self.hero and c["killer"] == killer and c["tick"] == at)

    def carried(self, d):
        """What the player had on them, and that none of it was used."""
        item = rf"(?:an?|{N}) (?:flash|smoke|grenade|molotov|incendiary grenade|incendiary|incendiarie|fire grenade)(?:e?s)?"
        lists = self.find(rf"{item}(?:, {item})*(?: and {item})?")
        for m in lists:
            said = dict.fromkeys(("flash", "smoke", "grenade", "molotov"), 0)
            # Which of the two fires it is, story.py asks.
            for x in re.finditer(rf"(an?|{N}) (flash|smoke|grenade|molotov|incendiar|fire)", m[0]):
                said["molotov" if x[3] in ("incendiar", "fire") else x[3]] = 1 if x[1] in ("a", "an") else value(x[1])
            said = tuple(said.values())
            bag = self.f.grenades(d["tick"] - 1, self.hero)
            # "Look at what you're carrying" is about all they had at that moment.
            thrown = [] if re.search("never got thrown|all unused|still on you", self.text) else self.f.thrown(self.hero, self.t, d["tick"])
            self.say("grenades", m, None if bag is None else bag == said and not thrown, f"{bag}, {len(thrown)} thrown after this",
                     lambda c, said=said: c["says"] == "grenades" and c["player"] == self.hero and (c["flashes"], c["smokes"], c["hes"], c["fires"]) == said)

    def hands_and_feet(self, d):
        f, h, at = self.f, self.hero, d["tick"]
        for m in self.find(r"that's your first shot, and you're still running|you fire on the run|first shot of the fight\. your legs haven't stopped yet"
                           r"|your first shot goes off while you're still running"):
            began = max(self.fight() or 0, at - 192)
            shots = f.shots(h, began, at)
            before = f.shots(h, began - 192, began - 1)
            speed = shots and f.speed(shots[0][0], h)
            self.say("running", m, shots and speed >= 120, f"{speed and round(speed)} units a second",
                     lambda c: c["says"] == "speed" and c["player"] == h and shots and abs(c["tick"] - shots[0][0]) <= 1)
            if "first shot" in m[0]:
                self.say("first shot", m, shots and not before, f"{len(before)} shots in the 3 s before",
                         lambda c: c["says"] == "first_shot" and c["player"] == h and shots and abs(c["tick"] - shots[0][0]) <= 1)
        held = short(f.get("weapon", at - 1, h))
        for kind, pattern in (("c4", r"the bomb's still in your hands|it's the bomb in your hands, not a gun|that's the bomb"), ("knife", r"the knife's still out|a knife\.|knife out|you meet this one knife in hand"),
                              ("grenade", r"you're still holding a grenade|you're holding a grenade, not a gun|that's a grenade")):
            for m in self.find(pattern):
                right = held in ("flashbang", "smokegrenade", "hegrenade", "molotov", "incgrenade", "decoy") if kind == "grenade" else held == kind
                self.say("in hand", m, right, held, lambda c: c["says"] == "holding" and c["player"] == h and short(c["weapon"]) == held and 0 <= at - c["tick"] <= 4)
        own = self.find(r", and that's your own flash")
        for m in self.find(r"you walk on while you're blind|you're blind(?:, and you keep moving anyway)?|white screen\. you can't see a thing, and you're still walking"):
            blind = f.blind(at - 1, h)
            covers = lambda c: c["says"] == "blind" and c["player"] == h
            left = blind and blind[2] - (at - blind[0]) / 64
            self.say("blind", m, blind and left > 0.5, f"{left:.1f} of {blind[2]:.1f} s of the flash left at the death" if blind else "not blind", covers)
            if own:
                self.say("own flash", own[0], blind and blind[1] == h, "thrown by another", lambda c: covers(c) and c["by"] == h)
            speed = f.speed(at - 1, h)
            self.say("moving", m, speed > 60, f"{speed:.0f} units a second", lambda c: c["says"] == "speed" and c["player"] == h)
            self.left = self.left.replace("you keep moving", " ")
        for m in self.find(rf"(?:(?:they're in view, and )?your crosshair(?:'s| is)|look where your crosshair(?:'s| is) when they show\.) about {N} degrees (?:away|off, too|off)"):
            n, opened = value(m[1]), self.fight()
            if opened is None:
                self.say("crosshair", m, None if self.sight is None else False, "the enemy never was in view")
                continue
            there = [self.sight.aim(t, h, d["killer"])[0] for t in range(opened - 2, opened + 3)]
            self.say("crosshair", m, min(there) - 1.5 <= n <= max(there) + 1.5, f"{there[2]:.0f}",
                     lambda c: c["says"] == "crosshair_off" and c["player"] == h and c["enemy"] == d["killer"] and round(c["degrees"]) == n)
        self.left = re.sub(r"watch your feet, not your crosshair", " ", self.left)

    def clock(self, m, on, n):
        there = self.f.clock(self.t)
        self.say("time left", m, there[0] == on and n - 0.35 <= there[1] < n + 1.35, f"{there[1]:.1f} on the {there[0]}",
                 lambda c: c["says"] == "time_left" and c["on_bomb"] == (on == "bomb") and int(c["seconds"]) == n)

    # What went well.
    def kill_claim(self, d):
        return lambda c: c["says"] == "killed" and c["killer"] == self.hero and c["tick"] == d["tick"] and c["victim"] == d["victim"]

    def kill_groups(self):
        """Several kills in one sentence: from this one on, or all of the round."""
        for m in self.find(rf"\b{N} kills? inside {N} seconds?|\b{N} fall inside {N} seconds?|\b{N} of them, inside {N} seconds?|\b{N} kills?, inside {N} seconds?"
                           rf"|the last {N}, inside {N} seconds?|{N} left, and you take them both inside {N} seconds?"):
            n, seconds = (value(g) for g in m.groups() if g)
            if self.part == "Hook":
                runs = [self.kills[i: i + n] for i in range(len(self.kills) - n + 1)]
                spans = [(k[-1]["tick"] - k[0]["tick"]) / 64 for k in runs]
                self.say("kills", m, len(self.kills) == n, f"{len(self.kills)} in the round", self.count_claim(n))
                self.say("within", m, any(s <= seconds for s in spans), [round(s, 1) for s in spans], self.within_claim(seconds))
                continue
            last = self.group(m, n)
            if last:
                span = (last["tick"] - self.t) / 64
                self.say("within", m, span <= seconds and (seconds == 1 or span > seconds - 1.05), f"{span:.1f} s", self.within_claim(seconds))
                if "last" in m[0] or "left" in m[0]:
                    before, after = self.f.counts(self.t - 1, self.hero)[1], self.f.counts(self.last, self.hero)[1]
                    self.say("last", m, (before, after) == (n, 0), f"{before} enemies before, {after} after", lambda c: c["says"] == "alive" and c["enemies"] == 0)
        for m in self.find(rf"(?!one\b)\b{N} down\b(?=, and it's|, before they|\.)|\b{N} in a row\b"):
            self.group(m, value(m[1] or m[2]))
        for m in self.find(rf"(?!one\b)\b{N} left\. and then none"):
            n = value(m[1])
            last = self.group(m, n)
            if last:
                before, after = self.f.counts(self.t - 1, self.hero)[1], self.f.counts(self.last, self.hero)[1]
                self.say("last", m, (before, after) == (n, 0), f"{before} enemies before, {after} after", lambda c: c["says"] == "alive" and c["enemies"] == 0)
        for m in self.find(rf"\b{N} kills?(?:, one round| in one round|, and the round| from you)"):
            n = value(m[1])
            self.say("kills", m, len(self.kills) == n, f"{len(self.kills)} in the round", self.count_claim(n))
            if "and the round" in m[0]:
                self.result(m, True)

    def count_claim(self, n):
        return lambda c: c["says"] in ("kills_between", "kills_in_round") and c["player"] == self.hero and c["count"] == n

    def within_claim(self, seconds):
        return lambda c: c["says"] == "seconds" and max(math.ceil(c["seconds"]), 1) == seconds

    def group(self, m, n):
        """The n kills from this one on; the sentence then counts from the last."""
        mine = [k for k in self.kills if k["tick"] >= self.t]
        ok = self.kill is not None and len(mine) >= n and mine[n - 1]["tick"] - self.t <= 11 * 64 * max(n - 1, 1)
        self.say("kills", m, ok, f"{len(mine)} kills from here on", lambda c: c["says"] == "kills_between" and c["player"] == self.hero and c["from"] == self.t and c["count"] == n)
        if not ok:
            return None
        self.last, self.grouped = mine[n - 1]["tick"], mine[:n]
        return mine[n - 1]

    def single_kills(self):
        if self.part not in ("Best", "Mistake") or self.death and self.t == self.death["tick"]:
            return
        k, r, h, f = self.kill, self.r, self.hero, self.f
        kill = self.kill_claim(k) if k else (lambda c: False)
        alive = lambda t: f.counts(t, h)[1]
        for m in self.find(rf"(?:they'd just dropped your teammate\. you answer|your teammate falls\.) inside {N} seconds?(?:, so does the one who did it)?"):
            fell = [d for d in r.deaths if k and d["killer"] == k["victim"] and f.side(r, d["victim"]) == f.side(r, h) and d["tick"] < self.t]
            took = fell and (self.t - fell[-1]["tick"]) / 64
            n = value(m[1])
            self.say("avenged", m, fell and n - 1.05 < took <= n, f"{took and round(took, 1)} s after a teammate fell",
                     lambda c: c["says"] == "killed" and fell and c["tick"] == fell[-1]["tick"] and c["victim"] == fell[-1]["victim"])
            self.say("within", m, fell and took <= n, took, self.within_claim(n))
            self.say("kill", m, k is not None, "no kill of the player's here", kill)
        for m in self.find(rf"\b{N} seconds? later,?(?: another one| one more)?"):
            n = value(m[1])
            earlier = [d["tick"] for d in self.kills if d["tick"] < self.t]
            gaps = [(self.t - t) / 64 for t in earlier]
            told = next((b["about"] for b in reversed(self.before) if b["round"] == self.line["round"] and b["part"] == self.part and b["about"] < self.t), None)
            self.say("later", m, k and any(abs(g - n) <= 0.52 for g in gaps[-1:]), f"last kill {[round(g, 1) for g in gaps[-1:]]} s before",
                     lambda c: c["says"] == "seconds" and c["to"] == self.t and math.floor(c["seconds"] + 0.5) == n)
            if earlier and told is not None and earlier[-1] < told:
                self.say("later", m, False, "the sentence before is about something after that kill")
            self.say("kill", m, k is not None, "no kill of the player's here", kill)
        for m in self.find(r"first kill of the round is yours|you open the round|first blood, and it's yours"):
            first = min((d["tick"] for d in r.deaths), default=None)
            self.say("first kill", m, k and first == self.t, f"the round's first death is at {first}", lambda c: c["says"] == "first_kill" and c["tick"] == self.t)
            self.say("kill", m, k is not None, "no kill of the player's here", kill)
        for m in self.find(r"one left\. and then none|the last one's|last one standing|and the last one|you get the last one too|which leaves one\b|which leaves none"):
            before, after = alive(self.t - 1), alive(self.t)
            self.say("last", m, k and (before, after) == (1, 0), f"{before} enemies before, {after} after", lambda c: c["says"] == "alive" and c["enemies"] == 0 and c["tick"] == self.t)
            self.say("kill", m, k is not None, "no kill of the player's here", kill)
        for m in self.find(r"before they get you"):
            fell = f.death_of(r, h)
            self.say("fell soon", m, fell and self.t <= fell["tick"] <= self.t + 64 * 12, "the player does not die here", lambda c: c["says"] == "killed" and c["victim"] == h)
        for m in self.find(r"\bone down\b|you take one down|you find one|gets one|one with the|headshot with the|down they go|they lose one\b|that's your(?= )|one less of them"):
            self.say("kill", m, k is not None, "no kill of the player's here", kill)
            if "headshot" in m[0]:
                self.left += " headshot"
        for m in self.find(r"\bheadshot\b"):
            self.say("headshot", m, k and k["headshot"], "not a headshot", lambda c: kill(c) and c["headshot"])

    def objectives(self):
        r, h = self.r, self.hero
        for m in self.find(r"you get the bomb down|you're the one who plants|bomb's down, and you did it yourself"):
            self.say("plant", m, r.plant == (self.t, h), "no plant of the player's here", lambda c: c["says"] == "planted" and c["player"] == h and c["tick"] == self.t)
        for m in self.find(rf"(?:you stick the defuse|then the defuse|you sit on the bomb and finish it)[.,] {N} seconds? (?:left on the bomb|to spare|left)"):
            self.say("defuse", m, r.defused == (self.t, h), "no defuse of the player's here", lambda c: c["says"] == "defused" and c["player"] == h and c["tick"] == self.t)
            self.clock(m, "bomb", value(m[1]))
        for m in self.find(rf"you take {N} health off one of them|one of them (?:walks away|is) {N} health lighter(?: now)?\. that's you"):
            n = value(m[1] or m[2])
            mine = [x for x in self.f.hurts if x["by"] == h and r.live <= x["tick"] <= r.end and x["who"] != h]
            by = collections.Counter()
            for x in mine:
                by[x["who"]] += x["damage"]
            who = next((w for w, total in by.items() if total == n), None)
            self.say("damage", m, who, dict(enumerate(by.values())), lambda c: c["says"] == "damage" and c["by"] == h and c["damage"] == n)
            if "walks away" in m[0] and who:
                fell = self.f.death_of(r, who)
                self.say("walks away", m, not (fell and fell["tick"] - self.t < 5 * 64), "that enemy died within five seconds")

    def result(self, m, won):
        there = (self.r.winner == "CT") == (self.f.side(self.r, self.hero) == CT)
        self.say("result", m, there == won, "won" if there else "lost", lambda c: c["says"] == "round_won" and c["won"] == won and c["round"] == self.r.number)

    def endings(self):
        r, h, f = self.r, self.hero, self.f
        enemies = f.counts(r.end, h)[1]
        for m in self.find(r"the bomb does the rest|(?:then )?the bomb goes off(?: anyway)?|nobody gets to the bomb in time"):
            self.say("exploded", m, r.exploded and (enemies or f.side(r, h) == CT), f"{r.reason}", lambda c: c["says"] == "time_left" and c["on_bomb"] and c["seconds"] < 0.5)
        for m in self.find(r"the clock does the rest|they run out of time"):
            self.say("ran out", m, r.reason in ("time_ran_out", "target_saved"), r.reason, lambda c: c["says"] == "time_left" and not c["on_bomb"] and c["seconds"] < 0.5)
        for m in self.find(rf"(?:with )?{N} health left"):
            health = f.get("health", r.end, h) if f.lives(r.end, h) else None
            self.say("health", m, health == value(m[1]), health, lambda c: c["says"] == "health" and c["health"] == value(m[1]))
        lost = r"round lost|they still took the round|and they take it|the round got away|the round's theirs|they won it anyway"
        won = (r"your team (?:still won it|drags it back without you)|somebody else had to fix that|round won|(?:and )?the round's yours|round yours|round to you|"
               r"(?:and )?that's the round|and you win it|your side wins it|it still ends up yours|to a round won|then there was you|to win\. you didn't seem to mind")
        for m in self.find(lost):
            self.result(m, False)
        for m in self.find(won):
            self.result(m, True)
            if m[0] == "and you win it":
                self.say("won it themselves", m, f.lives(r.end, h), "the player was dead by then")
            if re.search("without you|somebody else", m[0]):
                fell = f.death_of(r, h)
                self.say("without them", m, fell is not None, "the player lived")
                if fell:
                    left = f.counts(fell["tick"], h)[0]
                    self.say("somebody else", m, left > 0, f"{left} teammates left after the death")

    def alive_claim(self, own, other, tick=None):
        return lambda c: c["says"] == "alive" and c["player"] == self.hero and (c["own"], c["enemies"]) == (own, other) and (tick is None or abs(c["tick"] - tick) <= 1)

    def numbers(self):
        alone = self.f.left_alone(self.r, self.hero)
        # The hook tells the numbers they were left with, or those the film starts with.
        starts = [c["tick"] for c in self.line["claims"] if c["says"] == "alive" and c["own"] == 1]
        alone = max([alone] + starts) if alone else alone
        for m in self.find(rf"one of you, {N} of them|\b{N} against {N}\b"):
            own, other = (1, value(m[1])) if m[1] else (value(m[2]), value(m[3]))
            tick = alone if self.part == "Hook" else self.last
            there = self.f.counts(tick, self.hero) if tick else "never alone"
            self.say("numbers", m, (own, other) == there, there, self.alive_claim(own, other, tick))
        for m in self.find(r"now it's just you|your last teammate's gone|everyone else on your side is gone|and then you're alone|everything on you"):
            tick = alone if self.part == "Hook" else self.t
            own = tick and self.f.counts(tick, self.hero)[0]
            self.say("alone", m, own == 1 and self.f.lives(tick, self.hero), f"{own} on their side", lambda c: c["says"] == "alive" and c["own"] == 1)

    def chances(self):
        said = []
        two = self.find(rf"(?:from )?{PERCENT} percent(?: (?:to|down to|turning into|before (?:it|that)[.,]|becomes)|\.? now it's) {PERCENT}(?: after)?(?! percent)")
        for m in two:
            (self.fell if self.part == "Mistake" and self.death and self.t == self.death["tick"] else self.rose)(m, (m[1], value(m[2])), (m[3], value(m[4])))
        for m in self.find(rf"{PERCENT} percent"):
            said.append((m, m[1], value(m[2])))
        for m, word, n in said:
            top = self.t if self.part != "Hook" else self.r.end
            # "Your side's at" is about the moment shown.
            low = self.t - 8 if re.search("give your side|your side's at|side is gone", self.text) else self.r.live - 4
            covers = lambda c, w=word, n=n: c["says"] == "win_chance" and c["player"] == self.hero and c["round"] == self.r.number and percent(c["chance"]) == (w, n) and low <= c["tick"] <= top + 8
            self.say("chance", m, self.estimate(word, n), "not said as an estimate", covers)
        self.left = re.sub(r"\bmy numbers go(?=\s+~)|(?:this|the) round was at(?=\s+~)|(?:that takes )?your side(?: goes)?(?=\s+~)|(?<=~ )percent\b", " ", self.left)

    def rose(self, m, was, now):
        """What a kill, or a few in a row told in one breath, did for the round."""
        mine = [k["tick"] for k in self.kills if k["tick"] <= self.t]
        done = [t for t in (self.r.plant and self.r.plant[1] == self.hero and self.r.plant[0],) if t]
        if self.t not in mine + done:
            self.say("chance", m, False, "the player did nothing here")
            return
        run = [t for t in mine + done if self.t - 12 * 64 <= t]
        chance = lambda said, ticks: lambda c: c["says"] == "win_chance" and c["player"] == self.hero and percent(c["chance"]) == said and any(a <= c["tick"] <= b for a, b in ticks)
        size = lambda said: said[1] + {"under ": -1, "over ": 1}.get(said[0], 0)
        began = lambda t: next((self.f.fight_began(self.r, self.hero, k["victim"], t) for k in self.kills if k["tick"] == t), (t - 8, t - 1))
        self.say("chance before", m, self.estimate(*was) and size(was) < size(now), "does not rise", chance(was, [began(t) for t in run]))
        self.say("chance after", m, self.estimate(*now), "not said as an estimate", chance(now, [(self.t, self.t + 8)]))

    def fell(self, m, was, now):
        at = self.death["tick"]
        began = self.f.fight_began(self.r, self.death["killer"], self.hero, at)
        mine = lambda c, said: c["says"] == "win_chance" and c["player"] == self.hero and percent(c["chance"]) == said
        size = lambda said: said[1] + {"under ": -1, "over ": 1}.get(said[0], 0)
        self.say("chance before", m, self.estimate(*was) and size(was) > size(now), "does not fall",
                 lambda c: mine(c, was) and began[0] <= c["tick"] <= began[1])
        self.say("chance after", m, self.estimate(*now) or now == ("", 0) and self.f.counts(at, self.hero)[0] == 0, "not said as an estimate",
                 lambda c: mine(c, now) and at <= c["tick"] <= at + 8)

    @staticmethod
    def estimate(word, n):
        return word == "about " and n % 5 == 0 and 5 <= n <= 95 or (word, n) in (("under ", 5), ("over ", 95))

    def wounds(self):
        """Only what the demo cannot tell."""
        if m := MINDS.search(self.text):
            self.notes.append(("cause", f"nobody can know this: {m[0]!r}"))
        if m := BANNED.search(self.text):
            self.notes.append(("cheating", m[0]))
        if any(len(n) > 3 and re.search(rf"(?<!\w){re.escape(n.lower())}(?!\w)", self.text) for n in self.f.names):
            self.notes.append(("name", "a player's name is said"))

    def weapons_places_metres(self):
        """Whose they are follows from what happens at this moment."""
        h, f, d = self.hero, self.f, self.death
        dying = d if d and self.t == d["tick"] else None
        event, whose = (dying, d["killer"]) if dying else (self.kill, self.kill and self.kill["victim"])
        same = getattr(self, "grouped", [event])
        for m in self.find(WEAPON):
            right = event and all(k["weapon"] in WEAPONS[m[1]] for k in same)
            self.say("weapon", m, right, event and event["weapon"],
                     lambda c: c["says"] == "killed" and event and c["tick"] == event["tick"] and c["victim"] == event["victim"] and short(c["weapon"]) in WEAPONS[m[1]])
        for m in self.find(rf"\b{N} metres?\b"):
            n = value(m[1])
            units = f.distance(self.t - 1, h, whose) if event else None
            self.say("metres", m, units is not None and abs(units / METRE - n) <= 0.6, units and round(units / METRE, 1),
                     lambda c: c["says"] == "distance" and {c["a"], c["b"]} == {h, whose} and abs(c["tick"] - self.t) <= 1 and round(c["units"] / METRE) == n)
        for m in self.find(PLACE):
            own = event is None or dying and re.search("you, dead|you go down", self.text)
            who, tick = (h, self.t - (1 if dying else 0)) if own else (whose, self.t - 1)
            there = f.get("place", tick, who)
            self.say("place", m, there in PLACES[m[1]], there,
                     lambda c: c["says"] == "at" and c["player"] == who and abs(c["tick"] - tick) <= 1 and c["called"].lower() == m[1])


def said_as_written(line):
    """The voice gets the words of the caption, weapons spelled out."""
    said = SAID_WORDS.sub(lambda m: SAID[m[0]], re.sub(r"\s+", " ", line["spoken"].lower()))
    norm = lambda s: re.sub(r"[^a-z0-9 ]", "", s.replace("-", " ")).split()
    text = line["text"].lower()
    return norm(said) == norm(text)


# ---------------------------------------------------------------- fairness

def fairness(checker, film):
    """What a player would call unfair about the mistake, each with what the demo shows."""
    f, h = checker.f, film["hero"]
    told = [l for l in film["lines"] if l["part"] == "Mistake"]
    return [x for number in dict.fromkeys(l["round"] for l in told) for x in unfair(checker, h, [l for l in told if l["round"] == number])]


def unfair(checker, h, lines):
    f = checker.f
    r = f.rounds[lines[0]["round"]]
    d = f.death_of(r, h)
    # Without a line about their death it is another good round, and there the death only follows what is praised.
    if d is None or not any(l["about"] == d["tick"] for l in lines) or any(ENCORE.search(plain(l["text"])) for l in lines):
        return []
    at, side, out = d["tick"], f.side(r, h), []
    text = " ".join(l["text"].lower() for l in lines)
    gentle = re.search(r"can't be too hard|gently|gentle|won't call this a blunder|not going to shout|hard to be cross|somebody had to go|only picking|can't blame you", text)
    blamed = re.search(r"step(?:ping)? out|looking for them", text)
    fell = next((x for x in r.deaths if x["victim"] == d["killer"] and at - 8 <= x["tick"] <= at + 320 and f.side(r, x["killer"]) == side), None)
    if fell and fell["killer"] != h and fell["tick"] > at and not re.search("trades it inside|teammate gets them back|teammate evens", text):
        out.append(("traded", f"a teammate killed the killer {(fell['tick'] - at) / 64:.1f} s later, and it is not said"))
    won = (r.winner == "CT") == (side == CT)
    after = f.counts(at, h)
    if won and not gentle and (after[0] > after[1] or not re.search("still won it|fix that|without you", text)):
        out.append(("round won", f"the player's side won the round, {after[0]} against {after[1]} after the death"))
    mine = [k for k in f.kills(r, h) if at - 5 * 64 <= k["tick"] <= at]
    if mine and not re.search("taken one of them down|did get one first|one of theirs went", text):
        out.append(("got a kill first", f"{len(mine)} kill(s) in the 5 s before the death, not said"))
    own, enemies = f.counts(at - 1, h)
    # With the bomb down they have to come, so waiting helps the last one too.
    if own == 1 and enemies > 1 and not gentle and not (side == T and r.plant and r.plant[0] < at):
        out.append(("last alive", f"one against {enemies}: nobody to wait for"))
    on, left = f.clock(at - 64)
    if blamed and not gentle:
        if side == CT and r.plant and r.plant[0] < at:
            out.append(("had to go", f"the bomb was ticking against them, {left:.0f} s left"))
        if side == T and not r.plant and left < 20:
            out.append(("had to go", f"{left:.0f} s left on the clock and no plant"))
    if re.search(r"you're (?:blind|still walking)", text):
        v = f.velocity(at - 1, h)
        way = (f.feet(at - 1, d["killer"]) - f.feet(at - 1, h))[:2]
        if np.dot(v, way) < 0:
            out.append(("backing off", "blind and moving away from the enemy, which is the advice given"))
    if re.search(r"knife|in your hands|holding a grenade|that's a grenade", text) and checker.sight:
        opened = checker.sight.opened(h, d["killer"], at)
        empty = lambda t: short(f.get("weapon", t, h)) in ("knife", "c4", "flashbang", "smokegrenade", "hegrenade", "molotov", "incgrenade", "decoy")
        if (opened is None or at - opened < 16) and not all(empty(t) for t in range(at - 76, at, 4)):
            out.append(("never seen", "the enemy was in view for less than a quarter of a second"))
    if re.search(r"carrying|got thrown|gets thrown|all unused|still on you|on you, and", text) and checker.sight:
        opened = checker.sight.opened(h, d["killer"], at)
        if opened is None and not gentle:
            out.append(("never seen", "never had a clear line to the killer, blamed for grenades"))
    return out


# ---------------------------------------------------------------- a film

class Checker:
    def __init__(self, demo, maps, cache):
        self.f = Facts(demo, cache)
        self.sight = Sight(self.f, maps) if maps and (Path(maps) / f"{self.f.map}.mesh").exists() else None
        self.claims, self.known = Claims(self.f, self.sight), {}

    def claim(self, claim):
        key = json.dumps(claim, sort_keys=True)
        if key not in self.known:
            self.known[key] = self.claims.check(claim)
        return self.known[key]

    def positions(self, film):
        """How far off the players a film shows are: units for each player and picture, and who is missing or too many."""
        f, off, wrong = self.f, [], []
        for shot in film.get("frames", ()):
            tick = shot["tick"]
            i = f.row(tick)
            a, b = int(f.ticks[i]), int(f.ticks[min(i + 1, len(f.ticks) - 1)])
            share = min(max((tick - a) / max(b - a, 1), 0.0), 1.0)
            shown = {p["player"]: np.array(p["at"]) for p in shot["players"]}
            # A row says how things are once its tick is over: whoever dies in it is no longer there.
            living = {p for p in f.ids if f.team(a, p) in (T, CT) and f.get("alive", a, p)}
            wrong.extend((tick, p) for p in living ^ set(shown))
            for p in living & set(shown):
                here, then = f.feet(a, p), f.feet(b, p) if f.get("alive", b, p) else None
                there = here if then is None else here + (then - here) * share
                off.append((float(np.linalg.norm(shown[p] - there)), tick, p))
        return off, wrong

    def check(self, film, only=None):
        """Every finding of a film, or of some of its lines: `(line, sort, kind, verdict, words, what the demo shows)`."""
        self.claims.chances.update({(r, t): chance for r, t, chance in film.get("t_chances", ())})
        out, before = [], []
        for i, line in enumerate(film["lines"]):
            if only is not None and i not in only:
                before.append(line)
                continue
            for c in line["claims"]:
                verdict, demo = self.claim(c)
                out.append((i, "claim", c["says"], verdict, json.dumps({k: v for k, v in c.items() if k != "says"}), demo))
            sentence = Sentence(self, film, line, before).read()
            for fact in sentence.facts:
                verdict = UNKNOWN if fact.true is None else TRUE if fact.true else FALSE
                out.append((i, "fact", fact.kind, verdict, fact.words, fact.demo))
                if not fact.covered:
                    out.append((i, "uncovered", fact.kind, FALSE, fact.words, "no claim says this"))
            out.extend((i, "note", kind, FALSE, line["text"], why) for kind, why in sentence.notes)
            if not said_as_written(line):
                out.append((i, "spoken", "words", FALSE, line["spoken"], "not the caption's words"))
            last = next((b for b in reversed(before) if (b["part"], b["round"]) == (line["part"], line["round"])), None)
            if last and line["about"] < last["about"]:
                out.append((i, "note", "order", FALSE, line["text"], "about something before the sentence before it"))
            before.append(line)
        for i, kind, true, words, why in stories(self.f, film):
            out.append((i, "story", kind, UNKNOWN if true is None else TRUE if true else FALSE, words, why))
        return out


def bad(findings):
    """What must not be in a film: something false, uncovered or not understood."""
    return {(i, sort, kind, words) for i, sort, kind, verdict, words, _ in findings if verdict == FALSE or kind == "unread"}


def films_of(path):
    films = json.loads(Path(path).read_text())
    return [as_told(f) for f in (films if isinstance(films, list) else [films])]


def as_told(film):
    """A `film.json` in the form the `moments` example has."""
    if "plan" not in film:
        return film
    plan, rounds, shown = film["plan"], {}, []
    for scene in plan["scenes"]:
        rounds[scene["take"]] = film["frames"][min(int((scene["start"] + scene["end"]) / 2 * film["fps"]), len(film["frames"]) - 1)]["round"]
        there = film["frames"][math.ceil(scene["start"] * film["fps"]): math.ceil(scene["end"] * film["fps"])]
        shown += [(scene["part"], shot["round"], shot["tick"]) for shot in there]
    lines = [{**l, "part": l["part_of"], "round": rounds[l["take"]]} for l in plan["lines"]]
    return {"hero": plan["hero"], "map": plan["map"], "lines": lines, "fps": film["fps"], "frames": film["frames"], "shown": shown}


def one(job):
    demo, scripts, maps, cache, read, spoil = job
    started = time.time()
    checker = Checker(demo, maps, cache)
    name, lines, tally = Path(demo).stem, [], collections.Counter()
    caught = collections.Counter()
    for film in films_of(scripts):
        player = checker.f.ids.index(film["hero"]) + 1
        findings = checker.check(film)
        tally["films"] += 1
        for i, sort, kind, verdict, words, demo_has in findings:
            tally[f"{sort} {verdict}"] += 1
            if verdict == FALSE or kind == "unread":
                tally[f"  {sort}: {kind}"] += 1
                hide = re.sub(r"\b7656\d{13}\b", lambda m: f"P{checker.f.column.get(int(m[0]), -2) + 1}", words)
                lines.append(f"{name} P{player} line {i + 1} [{sort} {kind}] {film['lines'][i]['text']!r}: {hide!r}; demo: {demo_has}")
        off, wrong = checker.positions(film)
        if off:
            far, tick, _ = max(off)
            lines.append(f"{name} P{player}: {len(off)} players in {len(film['frames'])} pictures, at most {far:.3f} units off (tick {tick:.2f}), {len(wrong)} missing or too many")
            tally["position false"] += sum(o[0] > 1 for o in off) + len(wrong)
            tally["position true"] += sum(o[0] <= 1 for o in off)
        for kind, n, why in pictures(checker.f, film):
            tally[f"  picture: {kind}"] += n
            tally["picture false"] += n
            lines.append(f"{name} P{player} [picture {kind}] {why}")
        for kind, why in fairness(checker, film):
            tally[f"  unfair: {kind}"] += 1
            lines.append(f"{name} P{player} [unfair {kind}] {why}")
        if read:
            lines.append(f"---- {name} P{player}")
            lines += [f"  {i + 1:>2} {l['part'][:4]} r{l['round']:<2} {l['about']} {l['text']}" for i, l in enumerate(film["lines"])]
        if spoil:
            import spoil as spoiler

            for kind, spoiled in spoiler.moved(film, checker.f) if off else ():
                if kind.startswith("picture: "):
                    caught[kind, any(kind == f"picture: {found}" for found, _, _ in pictures(checker.f, spoiled))] += 1
                    continue
                far, wrong = checker.positions(spoiled)
                caught[kind, bool(wrong) or max(far)[0] > 1] += 1
            for kind, spoiled in spoiler.spoiled(film, checker.f):
                if kind.startswith("no claims") and not any(f[1] == "fact" and f[0] == spoiler.where(film, spoiled) for f in findings):
                    continue  # An opinion needs none.
                i = spoiler.where(film, spoiled)
                now = bad(checker.check(spoiled, (i, i + 1)))
                found = bool(now - bad(findings))
                if kind.startswith("story: "):
                    # Each check of the story has to see for itself what it is for: others may notice too.
                    changed = {j for j, (a, b) in enumerate(zip(film["lines"], spoiled["lines"])) if a != b}
                    found = any(j in changed and kind == f"story: {what}" for j, _, what, _ in now)
                caught[kind, found] += 1
                if not found:
                    lines.append(f"MISSED {name} P{player} {kind}" + ("" if kind == "names" else f": {spoiler.difference(film, spoiled)}"))
    return name, time.time() - started, lines, tally, caught


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("demo")
    parser.add_argument("scripts")
    parser.add_argument("--all", action="store_true", help="DEMO and SCRIPTS are folders with the same names in them")
    parser.add_argument("--maps")
    parser.add_argument("--cache", default=str(Path.home() / "film/check/cache"))
    parser.add_argument("--read", action="store_true", help="print the scripts too")
    parser.add_argument("--spoil", action="store_true", help="corrupt the scripts and count what is caught")
    parser.add_argument("-j", type=int, default=1)
    args = parser.parse_args()
    pairs = [(args.demo, args.scripts)]
    if args.all:
        pairs = [(str(d), str(s)) for d in sorted(Path(args.demo).glob("*.dem")) if (s := Path(args.scripts) / f"{d.stem}.json").exists()]
    jobs = [(d, s, args.maps, args.cache, args.read, args.spoil) for d, s in pairs]
    total, caught = collections.Counter(), collections.Counter()
    with ProcessPoolExecutor(args.j) as pool:
        for name, took, lines, tally, spoiled in pool.map(one, jobs):
            print(*lines, sep="\n", flush=True)
            print(f"== {name}: {tally['films']} films in {took:.0f} s", flush=True)
            total += tally
            caught += spoiled
    for key, n in sorted(total.items()):
        print(f"{n:>6} {key}")
    if caught:
        kinds = sorted({k for k, _ in caught})
        print("\nspoiled on purpose, and caught:")
        for k in kinds:
            yes, no = caught[k, True], caught[k, False]
            print(f"{yes:>6} of {yes + no:<5} {100 * yes / (yes + no):.1f}%  {k}")
        print(f"{sum(n for (_, y), n in caught.items() if y)} of {sum(caught.values())} in all")
    return 1 if any(k.endswith(" false") for k in total) else 0


if __name__ == "__main__":
    sys.exit(main())
