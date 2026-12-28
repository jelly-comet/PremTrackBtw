# What the sceptic found (28 December 2026)

Development demos only (101 matches, checked against `seal.status()`: all "dev"). Code tested: the working tree as it was at 12:03, before commit 10aeeb6 (players, fires, doors and glass in the flight); that commit is not tested here. Search list: `found/mirage-smoke.bin` finished 12:22 (32,528,715 throws, 6,794 places), not `found/v1`, which was still running. Own programs in `scratch/sceptic` (`aim`, `touchy`, `smokes`, `robust`; `a1`-`a9`, `page.py`). Ranges are 95%, drawing whole matches again 4,000 times, unless "Wilson" is written.

## 1. Discovery: 93% is mostly density, and the user doesn't get those throws
206 known Mirage smokes (same technique and strength, feet at release within 48, landing within 48, two rounds or more). Wilson ranges.

| | share |
| --- | --- |
| whole list, exam's rule | 96.1% [92.5, 98.0] (145 throws by the last place stood still: 94.5%) |
| ... jump throws | 90.9% [81.6, 95.8] |
| ... and aimed within 3 / 1.5 degrees of the real aim | 85.0% / 69.4% |
| chance: same place and technique, landing of ANOTHER known throw | 44% (at a like distance 49%) |
| chance: random standing place at a like distance, same landing | 45% |
| best 20 / 50 / 1,000 for the landing place by search.rs's cost | 0% / 0% / 3.9% |
| the same, one per 128 units and technique, 20 / 50 | 0% / 0.5% |
| only throws from 800+ units away, best 50, one per 128 units | 21% |
| the page's file of 11:56 (65,018 throws) | 2.4% [1.0, 5.6] |
| pick.py's rules on this list (without its ground check), 12 / 20 / 50 a place | 3.4% / 4.9% / 15.0% |

- 12,481 entries (median) land within 40 units of a known landing. The rule is met by almost any pair of places that a smoke can connect.
- The best known throw stands at rank 4,679 (median) of its place. The cost rewards short flights, so the top is tosses from next to the place.
- None of the 36 known throws thrown 6+ times is in the page's file.
- The search was changed after looking at the misses among these same throws, so this is not a clean test either.

## 2. "From the aim" is not "from what a player can do"
`from_aim` uses, all from the server's record in the demo: throw time, strength, time of the jump note, and at the tick of release the feet, speed, eye height and view. No projectile field gets into the start or its timing (`start` is only used for the column `late`, which is 0 in every calculated throw). But:
- the throw time is the last letting go of a button + 6.4 ticks in 88% of 687 checked throws: known from the inputs;
- feet, speed and eye height at the release are the server's result, not an input. Eye height on uneven ground can't be had from a recipe.

From the recipe alone (place stood still, technique, aim at the release), for the 3,049 of 7,120 throws that are a recognisable line-up:

| | throws | full state, 20 | recipe, 20 | recipe, 40 |
| --- | --- | --- | --- | --- |
| stand | 1,253 | 98.5 | 96.0 | 97.5 |
| crouch | 62 | 98.4 | 96.8 | 96.8 |
| jump | 1,074 | 96.6 | 95.2 | 96.0 |
| run | 461 | 96.1 | 74.8 | 82.2 |
| walk | 67 | 98.5 | 76.1 | 83.6 |
| run and jump | 132 | 93.2 | 64.4 | 66.7 |
| all | 3,049 | | 90.7 [89.4, 92.0] | 93.0 [91.9, 94.1] |

By map, recipe within 20: Ancient 88.0, Anubis 92.0, Dust2 92.3, Inferno 89.5, Mirage 89.3, Nuke 94.0. Some of the running misses are players who turned while they ran, which a careful user wouldn't; I didn't separate them.
Taking place and aim 7 ticks earlier, at the click: standing throws 75% within 20, running 21%. The page has to say "keep the aim until it is out".

## 3. Landing: the 96.4-98.5% can be repeated, the headline needs its small print
Bare map, within 20 units:

| | Ancient | Anubis | Dust2 | Inferno | Mirage | Nuke |
| --- | --- | --- | --- | --- | --- | --- |
| claim (at rest, calculable) | 96.9 [95.5, 98.2] | 98.5 [97.9, 99.4] | 98.1 [97.5, 98.6] | 96.4 [95.3, 97.5] | 97.2 [96.3, 97.9] | 97.9 [96.9, 98.7] |
| all that went off, fires too | 94.9 [93.4, 96.5] | 95.1 [93.6, 97.3] | 93.7 [92.7, 94.6] | 92.6 [90.8, 94.2] | 94.0 [92.5, 95.4] | 92.9 [91.1, 95.3] |
| jump throws | 94.1 [91.0, 96.7] | 97.5 | 97.0 [95.7, 98.2] | 96.4 [92.3, 100] | 94.7 [92.5, 96.6] | 98.3 |
| 3+ s, running or jumping | 95.1 [92.6, 97.2] | 97.0 | 97.2 | 95.3 [92.5, 100] | 95.0 [93.0, 96.8] | 98.2 |
| since the update of 17 December | 97.7 (2 matches) | none | 99.1 (2) | 98.9 (1, 94 smokes) | 98.3 (4, 292) | 100 (1, 28) |

Left out of 7,494 smokes: 322 set off by a fire (4.3%), 38 cut off, 3 that never went off, 11 at rest without a usable throw time (6 none, 5 never came: dropped). None of it hides failures except the fires.
- Repeats do not flatter: 7,120 throws are 5,243 different line-ups; each counted once gives 96.5 to 98.6%. Throws repeated 5+ times are worse on Ancient (92.1%) and Mirage (95.8%).
- Every smoke has 3+ bounces (median 5-6), so that cut says nothing. By walls hit: 0 to 3+ all 97.3-97.7%; 4+ walls 86.8% of 38.
- Touchy throws, where 0.1 degree moves the landing 40+ units (16% of all): 94.6% [93.4, 95.9], Inferno 90.5, Ancient 93.1.
- Close to walls (under 16 units at the release): no loss.
- Old demos don't lift the result, they lower it a little. The current map version rests on 1 match on Inferno and 4 on Mirage: too few for a claim there.
- All rules were found on these demos. No number here is a held-out one.

## 4. The best throws are robust: true for the page, not for the list
2,000 throws each, flown tick by tick, 24 tries each, landing within 40 units of the promised place. "Person": place off by up to 1 unit each way and aim by 0.1-0.3 degrees; "+": also up to 2-3 ticks off in a run-up, and up to 4 units off where nothing holds the player.

| | exact | person | person + |
| --- | --- | --- | --- |
| random from the list | 99.5 | 84.6 | 80.0 |
| best 20 of a landing place (search's cost) | 99.8 | 95.7 | 92.4 |
| the page's file | 100 | 98.6 | 98.1 |

Random from the list, person / person +: stand left 88.7 / 87.6, both 95.9 / 94.7, right 96.6 / 95.7 (23 throws), crouch 88.3 / 86.8, jump 84.1 / 82.9, run at once 82.0 / 68.0, run 40 ticks 78.8 / 72.5, the same right 88.1 / 82.2, run and jump at once 81.9 / 75.7, after 40 ticks 79.8 / 75.0.
`loose` works (person, random from the list): under 20 units 98.6 to 99.3%, 40 to 100 68%, over 100 54%.

This is our flight against itself. In real matches a still line-up lands within 40 of its recipe in 96.8% (loose under 20: 97.9 [97.1, 98.6]), a moving one in 79.2% (loose under 20: 86.7). Multiplied, which assumes that the two errors are independent:
- the page's file: about 95%; 45 of the owner's 50 then come with a chance of about 0.95. Players and fires in the way come on top;
- moving throws stay under 90% whatever the filter.

**Filter for 90%+:** stand, crouch and jump only, `loose` under 20 (person + 98.6%, times 97.9% = 96%). It keeps half of the tested throws. Better still: 24 tries like these for each candidate, keep those with 90%. 69.5% pass, but that share was measured on the same tries, so it needs fresh ones.
Doors and props: with every door, breakable and dynamic prop solid, 98.7% (random) and 97.8% (page) still land on Mirage. Nuke with doors shut and breakables and physics clips solid: real smokes fall from 97.9 to 83.3%.

## 5. Smoke shape: real gain, but smaller than it sounds
2,150 smokes of the 33 held-out demos, 3.7 million sight lines within 400 units:

| | agree | balanced | blocked right | open right |
| --- | --- | --- | --- | --- |
| nothing is blocked | 74.8 | 50.0 | 0 | 100 |
| ball of 140, 60 up (the app's) | 94.6 | 95.1 | 96.1 | 94.1 |
| best ball for agreement: 135, 20 up | 95.6 | 94.0 | 90.8 | 97.3 |
| best ball for balance: 150, 20 up | 95.0 | 95.5 | 96.7 | 94.4 |
| model | 96.4 | 94.1 | 89.6 | 98.7 |

- Model minus best ball: agreement +0.8 [0.6, 1.0]; balanced -1.4 [-1.8, -1.0]. It misses 10% of the lines a real smoke blocks, the ball of 140 misses 4%.
- Three quarters of the lines are easy. Within 250 units (47% blocked): model 93.3 / 93.1 balanced, best ball 91.8 / 91.8, "nothing" 52.8. Within 160 units the balanced gap is 86.2 to 83.9.
- The "real" smoke is itself a model: the demo's sources and walls, spread by our own rule. It is not what a player sees. Against the server's own sight (PHYSICS.md's table, not run again): model 91.5%, ball 86.6, "always seen" 84.5; balanced 75.8 to 76.0, so no gain.

## What has to change, most serious first
1. Discovery: judge the list that a user is shown, not 32 million throws. Report the chance level beside it (44-49% now) and ask for the aim within 3 degrees. Rank so that the throws people use are near the top, or say that the page finds other ones.
2. Say "from the player's recorded state at the release" instead of "from the aim", and give the recipe's number beside it (90.7% within 20). Leave out or mark running line-ups until they hold.
3. Filter as in 4 before anything is shown.
4. Give the landing with fires counted (92.6-95.1% on the bare map), and no claim for the current Inferno and Mirage before there are more matches.
5. Smoke: quote balanced accuracy and the best ball. Lower the limit if hiding matters more than leaving open.

## Not checked
Flashes, HE and fires; other maps' search lists (only Mirage was there); `found/v1`; the flight past players, fires and doors (10aeeb6); Cache and all sealed demos; whether the page's ten test throws land in the game; human error itself (the sizes were given, not measured); why running recipes miss; single throws in discovery; kills through smoke and the server's sight were not run again.
